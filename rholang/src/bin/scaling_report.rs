use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::BufRead;

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Series {
    layer: String,
    label: String,
    commit: String,
    workload: String,
    form: String,
    searches: String,
    width: u64,
    depth: u64,
    meter: String,
    mode: String,
    probes: bool,
}

#[derive(Default)]
struct Point {
    throughput: Vec<f64>,
    cpu_use: Vec<f64>,
    lock_share: Vec<f64>,
    lock_wait: BTreeMap<String, f64>,
    invalid: usize,
    reasons: Vec<String>,
    unit: &'static str,
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let position = q * (sorted.len() - 1) as f64;
    let low = position.floor() as usize;
    let high = position.ceil() as usize;
    sorted[low] + (sorted[high] - sorted[low]) * (position - low as f64)
}

fn sorted(values: &[f64]) -> Vec<f64> {
    let mut values = values.to_vec();
    values.sort_by(|a, b| a.total_cmp(b));
    values
}

fn median(values: &[f64]) -> f64 { quantile(&sorted(values), 0.5) }

fn usl(points: &[(f64, f64)]) -> Option<(f64, f64, f64)> {
    let (_, lambda) = *points.iter().find(|(p, _)| *p == 1.0)?;
    if points.len() < 3 {
        return None;
    }
    let error = |sigma: f64, kappa: f64| -> f64 {
        points
            .iter()
            .map(|(p, x)| {
                let model = lambda * p / (1.0 + sigma * (p - 1.0) + kappa * p * (p - 1.0));
                ((model - x) / x).powi(2)
            })
            .sum()
    };
    let (mut sigma, mut kappa) = (0.5, 0.05);
    let (mut sigma_span, mut kappa_span) = (0.5, 0.05);
    for _ in 0..12 {
        let mut best = (f64::INFINITY, sigma, kappa);
        for i in 0..=40 {
            for j in 0..=40 {
                let s = (sigma - sigma_span + 2.0 * sigma_span * i as f64 / 40.0).max(0.0);
                let k = (kappa - kappa_span + 2.0 * kappa_span * j as f64 / 40.0).max(0.0);
                let e = error(s, k);
                if e < best.0 {
                    best = (e, s, k);
                }
            }
        }
        sigma = best.1;
        kappa = best.2;
        sigma_span /= 4.0;
        kappa_span /= 4.0;
    }
    Some((lambda, sigma, kappa))
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = String::from(".");
    if let Some(at) = args.iter().position(|a| a == "--out") {
        out = args.get(at + 1).cloned().unwrap_or_else(|| {
            eprintln!("usage: scaling_report [--out DIR] FILE.jsonl...");
            std::process::exit(2)
        });
        args.drain(at..=at + 1);
    }
    if args.is_empty() {
        eprintln!("usage: scaling_report [--out DIR] FILE.jsonl...");
        std::process::exit(2);
    }

    let mut series: BTreeMap<Series, BTreeMap<u64, Point>> = BTreeMap::new();
    let mut commits: Vec<String> = Vec::new();
    for path in &args {
        let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        for line in std::io::BufReader::new(file).lines() {
            let line = line.expect("a line");
            let Ok(row) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let commit = text(&row, "commit");
            if !commit.is_empty() && !commits.contains(&commit) {
                commits.push(commit.clone());
            }
            let key = Series {
                layer: text(&row, "layer"),
                label: text(&row, "label"),
                commit: commit.clone(),
                workload: text(&row, "workload"),
                form: text(&row, "form"),
                searches: text(&row, "searches"),
                width: row["width"].as_u64().unwrap_or(0),
                depth: row["depth"].as_u64().unwrap_or(0),
                meter: text(&row, "meter"),
                mode: text(&row, "mode"),
                probes: row["probes"].as_bool().unwrap_or(false),
            };
            let processors = row["processors"].as_u64().unwrap_or(0);
            let point = series
                .entry(key)
                .or_default()
                .entry(processors)
                .or_default();
            if row["valid"].as_bool() != Some(true) {
                point.invalid += 1;
                let reason = text(&row, "invalid");
                if !point.reasons.contains(&reason) {
                    point.reasons.push(reason);
                }
                continue;
            }
            let comms = row["comms"].as_u64().unwrap_or(0);
            let (unit, throughput) = if comms > 0 {
                ("COMMs/s", row["comms_per_second"].as_f64().unwrap_or(0.0))
            } else {
                ("events/s", row["events_per_second"].as_f64().unwrap_or(0.0))
            };
            point.unit = unit;
            point.throughput.push(throughput);
            point
                .cpu_use
                .push(row["cpu_use"].as_f64().unwrap_or(f64::NAN));
            let wall = row["wall_ns"].as_f64().unwrap_or(0.0);
            let mut waited = 0.0;
            if let Some(locks) = row["locks"].as_object() {
                for (site, counts) in locks {
                    let ns = counts["wait_ns"].as_f64().unwrap_or(0.0);
                    waited += ns;
                    *point.lock_wait.entry(site.clone()).or_default() += ns;
                }
            }
            if wall > 0.0 && processors > 0 {
                point.lock_share.push(waited / (wall * processors as f64));
            }
        }
    }

    let mut report = String::new();
    let mut csv = String::from(
        "layer,label,commit,workload,form,searches,depth,meter,mode,probes,processors,width,unit,repetitions,invalid,median,\
         q1,q3,speedup,efficiency,serial_fraction,per_processor,cpu_use,lock_wait_share,\
         top_lock\n",
    );
    writeln!(report, "# Throughput scaling report\n").unwrap();
    if !commits.is_empty() {
        writeln!(report, "Commit: {}\n", commits.join(", ")).unwrap();
    }
    writeln!(
        report,
        "Throughput is the median over repetitions, with the interquartile range. Speedup `S` and \
         efficiency `η` are against the 1-processor point of the same series. `e` is the \
         Karp–Flatt serial fraction. Lock wait is the summed wait on the probed locks as a share \
         of wall time × processors, and is present only for a binary built with \
         `scaling-probes`.\n"
    )
    .unwrap();

    for (key, points) in &series {
        writeln!(
            report,
            "## {} {} form={} searches={} width={} depth={} meter={} mode={} probes={} commit={} {}\n",
            key.layer,
            key.workload,
            key.form,
            key.searches,
            key.width,
            key.depth,
            key.meter,
            key.mode,
            key.probes,
            key.commit,
            key.label
        )
        .unwrap();
        writeln!(
            report,
            "| P | width | n | invalid | median | IQR | S | η | e | per processor | CPU use | \
             lock wait | top lock |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        )
        .unwrap();
        let base = points
            .get(&1)
            .filter(|p| !p.throughput.is_empty())
            .map(|p| median(&p.throughput));
        let mut medians = Vec::new();
        let mut notes = Vec::new();
        for (processors, point) in points {
            let p = *processors as f64;
            if point.throughput.is_empty() {
                writeln!(
                    report,
                    "| {processors} | | 0 | {} | | | | | | | | | |",
                    point.invalid
                )
                .unwrap();
                notes.extend(point.reasons.iter().cloned());
                continue;
            }
            let values = sorted(&point.throughput);
            let (q1, mid, q3) = (
                quantile(&values, 0.25),
                quantile(&values, 0.5),
                quantile(&values, 0.75),
            );
            medians.push((p, mid));
            let speedup = base.map(|b| mid / b);
            let efficiency = speedup.map(|s| s / p);
            let serial = speedup
                .filter(|_| *processors > 1)
                .map(|s| (1.0 / s - 1.0 / p) / (1.0 - 1.0 / p));
            let cpu = median(&point.cpu_use);
            let lock = if key.probes {
                Some(median(&point.lock_share))
            } else {
                None
            };
            let top = point
                .lock_wait
                .iter()
                .filter(|(_, ns)| **ns > 0.0)
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(site, _)| site.clone())
                .unwrap_or_default();
            let width = key.width;
            let show = |v: Option<f64>, digits: usize| {
                v.map(|v| format!("{v:.digits$}")).unwrap_or_default()
            };
            writeln!(
                report,
                "| {processors} | {width} | {} | {} | {mid:.0} {} | {q1:.0}–{q3:.0} | {} | {} | \
                 {} | {:.0} | {cpu:.2} | {} | {top} |",
                values.len(),
                point.invalid,
                point.unit,
                show(speedup, 2),
                show(efficiency, 2),
                show(serial, 3),
                mid / p,
                lock.map(|l| format!("{:.1} %", 100.0 * l))
                    .unwrap_or_default(),
            )
            .unwrap();
            writeln!(
                csv,
                "{},{:?},{},{},{},{},{},{},{},{},{processors},{width},{},{},{},{mid},{q1},{q3},{},\
                 {},{},{},{cpu},{},{top}",
                key.layer,
                key.label,
                key.commit,
                key.workload,
                key.form,
                key.searches,
                key.depth,
                key.meter,
                key.mode,
                key.probes,
                point.unit,
                values.len(),
                point.invalid,
                show(speedup, 4),
                show(efficiency, 4),
                show(serial, 4),
                mid / p,
                show(lock, 4),
            )
            .unwrap();
            notes.extend(point.reasons.iter().cloned());
        }
        writeln!(report).unwrap();
        match usl(&medians) {
            Some((lambda, sigma, kappa)) => {
                let peak = if kappa > 0.0 {
                    format!("{:.0}", ((1.0 - sigma) / kappa).max(0.0).sqrt())
                } else {
                    "none".to_string()
                };
                writeln!(
                    report,
                    "USL fit: λ = {lambda:.0}, σ = {sigma:.4}, κ = {kappa:.5}; predicted peak at \
                     P = {peak}.\n"
                )
                .unwrap();
            }
            None => writeln!(
                report,
                "USL fit: not made (needs the 1-processor point and at least three processor \
                 counts).\n"
            )
            .unwrap(),
        }
        for note in notes {
            writeln!(report, "- Invalid repetition: {note}").unwrap();
        }
    }

    std::fs::create_dir_all(&out).expect("the output directory");
    std::fs::write(format!("{out}/scaling-report.md"), report).expect("the report");
    std::fs::write(format!("{out}/scaling-points.csv"), csv).expect("the table");
    println!("{out}/scaling-report.md");
}
