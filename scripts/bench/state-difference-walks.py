"""Measurement driver for the two state-difference walks (task 14599).

Collection launches the ignored ``walk_child`` of the release rspace++ lib test binary once per
child: one ``build`` child per cell, then pairs of ``time`` children, one per walk, in alternating
order.  Every child is pinned with taskset and starts only after the idle-cores gate has admitted its
CPU.  A cell's rows are appended to the tables when the whole cell has completed, so a cell that
failed leaves no rows and can be collected again.

Analysis evaluates the predictions of pgmcp experiment ``state-difference-walks-time-memory-14599``
from the tables alone, so ``--analyze-only`` reproduces it.  A contradicted prediction is a result
and not an error: the exit status is nonzero only when the collection or the tables are unusable.
"""

import argparse
import csv
import datetime
import hashlib
import json
import math
import os
from pathlib import Path
import shlex
import statistics
import subprocess
import sys
import time

SCRIPT_DIRECTORY = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIRECTORY))

from benchmark_host import cpu_snapshot
from paired_benchmark_statistics import paired_bootstrap_median_of_ratios, stratified_loglog_slope

SEED = 14599
REPLICATES = 10_000
IDLE_SNAPSHOTS = 30
CHILD_TEST = "rspace::persistence::tests::state_difference::walk_measurement::walk_child"
CHILD_ARGUMENTS = ("--exact", CHILD_TEST, "--ignored", "--nocapture", "--quiet", "--test-threads=1")
PLAN_ENVIRONMENT = "RSPACE_WALK_PLAN"
RECORD_VERSION = "v1"
ARMS = ("frame", "worklist")
SHAPES = {
    "wide": (32, 64, 127),
    "deep-high": (256, 1024, 4096),
    "deep-low": (256, 1024, 4096),
    "balanced": (2, 3, 4),
    "sparse": (2, 3, 4),
    "whole": (2, 3, 4),
    "long-key": (1024, 32768, 1048576),
    "memory": (65536,),
}
FRAME_BYTES = 88
ITEM_BYTES = 104
RSS_BOUND = 4 << 20

FIXTURE_FIELDS = (
    "cell", "from", "to", "longest_key", "longest_base_key", "worklist", "path", "unshared",
    "unshared_bytes", "largest_object", "chain_from", "chain_to", "frame_reads", "frame_read_bytes",
    "frame_differences", "frame_peak", "frame_peak_path", "worklist_reads", "worklist_read_bytes",
    "worklist_differences", "frame_bytes", "item_bytes",
)
PROCESS_FIELDS = (
    "cell", "arm", "reads", "read_bytes", "differences", "peak_items", "peak_path", "reserved_items",
    "reserved_path", "allocations", "allocated_bytes", "largest_allocation", "peak_live_bytes",
    "live_at_end", "rss_before", "hwm_after", "rss_after",
)
SAMPLE_FIELDS = ("cell", "arm", "round", "ns")
DETERMINISTIC_FIELDS = PROCESS_FIELDS[2:14]
TEXT_FIELDS = ("cell", "arm", "from", "to", "fixture")
FIXTURE_COLUMNS = FIXTURE_FIELDS + ("fixture",)
PROCESS_COLUMNS = PROCESS_FIELDS + ("pair", "position", "median_ns", "minimum_ns", "maximum_ns")
SAMPLE_COLUMNS = SAMPLE_FIELDS + ("pair",)
IDLE_COLUMNS = ("time", "label", "attempt", "admitted", "all_idle", "idle_by_cpu")
CHECK_COLUMNS = ("check", "cell", "arm", "rule", "observed", "measured", "contradicted")
FIT_COLUMNS = ("shape", "arm", "quantity", "exponent", "lower95", "upper95")
SUMMARY_COLUMNS = (
    "cell", "size_parameter", "longest_key", "unshared", "unshared_bytes", "largest_object",
    "chain_from", "chain_to", "frame_peak", "worklist_peak", "path_peak", "frame_heap",
    "worklist_heap", "heap_ratio", "frame_allocations", "worklist_allocations", "frame_ns",
    "worklist_ns", "time_ratio", "time_ratio_low", "time_ratio_high", "frame_rss_increment",
    "worklist_rss_increment",
)


class CollectionError(RuntimeError):
    pass


class ChildFailure(RuntimeError):
    pass


def all_cells():
    return [f"{shape}:{size}" for shape, sizes in SHAPES.items() for size in sizes]


def cell_parts(cell):
    shape, size = cell.split(":")
    return shape, int(size)


def file_name(label):
    return label.replace(":", "-").replace("/", "-")


def utc_now():
    return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")


def read_optional(path):
    try:
        return path.read_text().strip()
    except OSError:
        return None


def host_facts(binary, fixtures, cpu, source):
    cpufreq = Path(f"/sys/devices/system/cpu/cpu{cpu}/cpufreq")
    with binary.open("rb") as content:
        digest = hashlib.file_digest(content, "sha256").hexdigest()
    return {
        "source": source,
        "binary_sha256": digest,
        "cpu": cpu,
        "governor": read_optional(cpufreq / "scaling_governor"),
        "energy_performance_preference": read_optional(cpufreq / "energy_performance_preference"),
        "scaling_driver": read_optional(cpufreq / "scaling_driver"),
        "boost": read_optional(Path("/sys/devices/system/cpu/cpufreq/boost")),
        "smt": read_optional(Path("/sys/devices/system/cpu/smt/active")),
        "overcommit_memory": read_optional(Path("/proc/sys/vm/overcommit_memory")),
        "fixture_filesystem": subprocess.check_output(
            ["stat", "-f", "-c", "%T", str(fixtures)], text=True
        ).strip(),
        "arguments": sys.argv[1:],
        "uname": subprocess.check_output(["uname", "-srm"], text=True).strip(),
        "lscpu": subprocess.check_output(["lscpu"], text=True),
        "started": utc_now(),
    }


def parse_records(output, tag, fields):
    records = []
    for line in output.splitlines():
        parts = line.split("\t")
        if parts[0] != tag:
            continue
        if parts[1] != RECORD_VERSION:
            raise ChildFailure(f"{tag} record of version {parts[1]!r}")
        record = dict(part.split("=", 1) for part in parts[2:])
        if tuple(record) != fields:
            raise ChildFailure(f"{tag} record with the fields {tuple(record)!r}")
        records.append({
            key: value if key in TEXT_FIELDS else int(value) for key, value in record.items()
        })
    return records


def single_record(output, tag, fields, label):
    records = parse_records(output, tag, fields)
    if len(records) != 1:
        raise ChildFailure(f"{label} printed {len(records)} {tag} records")
    return records[0]


def append_rows(path, columns, rows):
    is_new = not path.exists()
    with path.open("a", newline="", encoding="utf-8") as output:
        writer = csv.DictWriter(output, fieldnames=columns, lineterminator="\n")
        if is_new:
            writer.writeheader()
        writer.writerows(rows)


def read_rows(path, columns):
    if not path.exists():
        return []
    with path.open(newline="", encoding="utf-8") as source:
        reader = csv.DictReader(source)
        if tuple(reader.fieldnames or ()) != columns:
            raise CollectionError(f"{path.name} has the columns {reader.fieldnames!r}")
        return [
            {key: value if key in TEXT_FIELDS else int(value) for key, value in row.items()}
            for row in reader
        ]


class Collector:
    def __init__(self, binary, directory, fixtures, cpu, timeout):
        self.binary = binary
        self.directory = directory
        self.fixtures = fixtures
        self.cpu = cpu
        self.timeout = timeout

    def log(self, text):
        with (self.directory / "children.tsv").open("a", encoding="utf-8") as output:
            output.write(text + "\n")

    def await_idle(self, label):
        for attempt in range(IDLE_SNAPSHOTS):
            raw, admitted = cpu_snapshot(self.cpu)
            load = json.loads(raw)["sysstat"]["hosts"][0]["statistics"][0]["cpu-load"]
            idle = {str(item["cpu"]): item["idle"] for item in load}
            cpus = sorted((name for name in idle if name != "all"), key=int)
            append_rows(self.directory / "idle-decisions.csv", IDLE_COLUMNS, [{
                "time": utc_now(), "label": label, "attempt": attempt, "admitted": int(admitted),
                "all_idle": idle["all"], "idle_by_cpu": " ".join(f"{idle[name]:.0f}" for name in cpus),
            }])
            if admitted:
                return
        raise CollectionError(f"CPU {self.cpu} was not admitted in {IDLE_SNAPSHOTS} snapshots")

    def child(self, label, plan):
        self.await_idle(label)
        plan_text = "\t".join(f"{key}={value}" for key, value in plan.items())
        command = ["taskset", "-c", str(self.cpu), str(self.binary), *CHILD_ARGUMENTS]
        started = time.monotonic()
        try:
            completed = subprocess.run(
                command, env={**os.environ, PLAN_ENVIRONMENT: plan_text}, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=self.timeout, check=False,
            )
            status, output = completed.returncode, completed.stdout.decode("utf-8", "replace")
        except subprocess.TimeoutExpired as error:
            status, output = "timeout", (error.output or b"").decode("utf-8", "replace")
        self.log(
            f"{utc_now()}\t{label}\tstatus={status}\tseconds={time.monotonic() - started:.3f}\t"
            f"{PLAN_ENVIRONMENT}={shlex.quote(plan_text)} {shlex.join(command)}"
        )
        if status != 0:
            (self.directory / f"failure-{file_name(label)}.out").write_text(output)
            raise ChildFailure(f"{label} ended with status {status}")
        return output

    def fixture_directory(self, cell):
        shape, _ = cell_parts(cell)
        if shape == "memory":
            return None
        for attempt in range(100):
            candidate = self.fixtures / f"{file_name(cell)}.{attempt}"
            if not candidate.exists():
                return candidate
        raise CollectionError(f"{cell} has 100 fixture directories")

    def collect(self, cell, pairs, rounds, warmup):
        fixture = self.fixture_directory(cell)
        located = {} if fixture is None else {"fixture": str(fixture)}
        output = self.child(f"{cell}/build", {"mode": "build", "cell": cell, **located})
        record = single_record(output, "WALK_FIXTURE", FIXTURE_FIELDS, f"{cell}/build")
        fixtures = [{**record, "fixture": "" if fixture is None else fixture.name}]
        processes, samples = [], []
        for pair in range(pairs):
            for position, arm in enumerate(ARMS if pair % 2 == 0 else ARMS[::-1]):
                label = f"{cell}/{arm}/{pair}"
                output = self.child(label, {
                    "mode": "time", "cell": cell, "arm": arm, **located,
                    **{key: record[key] for key in ("from", "to", "longest_key", "worklist", "path")},
                    "warmup": warmup, "rounds": rounds,
                })
                process = single_record(output, "WALK_PROCESS", PROCESS_FIELDS, label)
                timed = parse_records(output, "WALK_SAMPLE", SAMPLE_FIELDS)
                if [sample["round"] for sample in timed] != list(range(rounds)):
                    raise ChildFailure(f"{label} printed {len(timed)} samples")
                durations = [sample["ns"] for sample in timed]
                processes.append({
                    **process, "pair": pair, "position": position,
                    "median_ns": int(statistics.median(durations)),
                    "minimum_ns": min(durations), "maximum_ns": max(durations),
                })
                samples.extend({**sample, "pair": pair} for sample in timed)
        append_rows(self.directory / "fixtures.csv", FIXTURE_COLUMNS, fixtures)
        append_rows(self.directory / "processes.csv", PROCESS_COLUMNS, processes)
        append_rows(self.directory / "samples" / f"{file_name(cell)}.csv", SAMPLE_COLUMNS, samples)


def collect(arguments):
    directory = arguments.output
    fixtures = arguments.fixtures or directory / "fixtures"
    (directory / "samples").mkdir(parents=True, exist_ok=True)
    fixtures.mkdir(parents=True, mode=0o700, exist_ok=True)
    done = {str(row["cell"]) for row in read_rows(directory / "fixtures.csv", FIXTURE_COLUMNS)}
    cells = arguments.cells or all_cells()
    repeated = sorted(done.intersection(cells))
    if repeated:
        raise CollectionError(f"the tables already hold {', '.join(repeated)}")
    facts = host_facts(arguments.binary, fixtures, arguments.cpu, arguments.source)
    if facts["governor"] != "performance":
        raise CollectionError(f"CPU {arguments.cpu} runs the governor {facts['governor']!r}")
    with (directory / "host.jsonl").open("a", encoding="utf-8") as output:
        output.write(json.dumps(facts, sort_keys=True) + "\n")
    collector = Collector(
        arguments.binary, directory, fixtures, arguments.cpu, arguments.child_timeout
    )
    failed = []
    for cell in cells:
        print(f"{utc_now()} {cell}", flush=True)
        try:
            collector.collect(cell, arguments.pairs, arguments.rounds, arguments.warmup)
        except ChildFailure as failure:
            failed.append(cell)
            collector.log(f"{utc_now()}\t{cell}\tnot measured: {failure}")
            print(f"{utc_now()} {cell} not measured: {failure}", flush=True)
    return failed


def loglog_slope(sizes, values):
    logs = [math.log(size) for size in sizes]
    center = statistics.fmean(logs)
    spread = sum((log - center) ** 2 for log in logs)
    return sum((log - center) * math.log(value) for log, value in zip(logs, values)) / spread


def size_parameter(cell, fixture):
    shape, size = cell_parts(cell)
    return {
        "wide": size * size,
        "deep-high": size,
        "deep-low": size,
        "balanced": 16**size,
        "sparse": 16**size,
        "whole": 16**size,
        "long-key": fixture["longest_key"],
        "memory": size,
    }[shape]


def expected_peaks(cell):
    shape, size = cell_parts(cell)
    return {
        "wide": (4, 2 * size - 1),
        "deep-high": (size + 1, size),
        "deep-low": (size + 1, 2),
        "balanced": (size + 2, 15 * size + 1),
        "memory": (3, 511),
    }.get(shape)


def time_ratio_range(cell):
    shape, _ = cell_parts(cell)
    if shape in ("deep-high", "deep-low"):
        return 0.90, 1.15
    if cell == "long-key:1048576":
        return 0.95, 1.50
    if shape == "memory":
        return 1.00, 1.15
    return 0.90, 1.10


def heap_ratio_range(cell):
    shape, _ = cell_parts(cell)
    return {
        "deep-high": (2.3, 3.8),
        "deep-low": (50.0, math.inf),
        "balanced": (1.7, 4.0),
        "sparse": (3.0, 7.0),
        "whole": (1.7, 4.0),
    }.get(shape)


class Analysis:
    def __init__(self, fixtures, processes):
        self.fixtures = {row["cell"]: row for row in fixtures}
        self.processes = {}
        for row in processes:
            self.processes.setdefault((row["cell"], row["arm"]), []).append(row)
        self.checks = []
        self.fits = []
        self.ratios = {}
        self.cells = [cell for cell in all_cells() if self.measured(cell)]
        for (cell, arm), rows in self.processes.items():
            for field in DETERMINISTIC_FIELDS:
                if len({row[field] for row in rows}) != 1:
                    raise CollectionError(f"{field} of {cell}/{arm} differs between processes")

    def measured(self, cell):
        return cell in self.fixtures and all(
            len({row["pair"] for row in self.processes.get((cell, arm), ())}) >= 3 for arm in ARMS
        )

    def process(self, cell, arm):
        return self.processes[cell, arm][0]

    def medians(self, cell, arm):
        rows = sorted(self.processes[cell, arm], key=lambda row: row["pair"])
        return [float(row["median_ns"]) for row in rows]

    def heap(self, cell, arm):
        return self.process(cell, arm)["peak_live_bytes"]

    def heap_ratio(self, cell):
        return self.heap(cell, "frame") / self.heap(cell, "worklist")

    def rss_increment(self, cell, arm):
        return max(row["hwm_after"] - row["rss_before"] for row in self.processes[cell, arm])

    def time_ratio(self, cell):
        if cell not in self.ratios:
            frame, worklist = self.medians(cell, "frame"), self.medians(cell, "worklist")
            interval = paired_bootstrap_median_of_ratios(worklist, frame, REPLICATES, SEED)
            point = statistics.median(a / b for a, b in zip(frame, worklist))
            self.ratios[cell] = (point, interval["lower_0_5_percent"], interval["upper_99_5_percent"])
        return self.ratios[cell]

    def check(self, identifier, cell, arm, rule, observed, holds):
        self.checks.append({
            "check": identifier, "cell": cell, "arm": arm, "rule": rule, "observed": observed,
            "measured": int(holds is not None),
            "contradicted": "" if holds is None else int(not holds),
        })

    def per_cell(self, identifier, cells, arm, rule, observe):
        for cell in cells:
            if cell not in self.cells:
                self.check(identifier, cell, arm, rule, "not measured", None)
                continue
            observed, holds = observe(cell)
            self.check(identifier, cell, arm, rule, observed, holds)

    def shape_cells(self, shape):
        cells = [f"{shape}:{size}" for size in SHAPES[shape]]
        return cells if all(cell in self.cells for cell in cells) else None

    def fit(self, cells, arm, quantity, values):
        shape = cell_parts(cells[0])[0]
        sizes = [size_parameter(cell, self.fixtures[cell]) for cell in cells]
        if quantity == "time":
            slope = stratified_loglog_slope(sizes, values, REPLICATES, SEED)
            row = (slope["estimate"], slope["lower95"], slope["upper95"])
        else:
            row = (loglog_slope(sizes, values), "", "")
        self.fits.append(dict(zip(FIT_COLUMNS, (shape, arm, quantity, *row))))
        return row[0]

    def over_shape(self, identifier, shape, arm, rule, observe):
        cells = self.shape_cells(shape)
        if cells is None:
            self.check(identifier, f"{shape}:*", arm, rule, "not measured", None)
            return
        observed, holds = observe(cells)
        self.check(identifier, f"{shape}:*", arm, rule, observed, holds)

    def run(self):
        every = all_cells()
        durable = [cell for cell in every if cell_parts(cell)[0] != "memory"]
        for identifier, field, size in (("S1", "frame_bytes", FRAME_BYTES), ("S2", "item_bytes", ITEM_BYTES)):
            sizes = sorted({self.fixtures[cell][field] for cell in self.cells})
            self.check(identifier, "*", "", f"{field} = {size}", f"{sizes}",
                       sizes == [size] if sizes else None)
        self.per_cell("E1", every, "", "equal reads, read bytes and differences; reads = R; read bytes = B",
                      self.equal_reads)
        self.per_cell("E2", every, "frame", "reserved frames = L + 1; reserved path = L; peak frames <= L + 1",
                      self.reservation)
        peaks = {cell: peak for cell in every if (peak := expected_peaks(cell)) is not None}
        self.per_cell("E3", peaks, "frame", "peak frames as predicted for the shape",
                      lambda cell: self.peak(cell, "frame", peaks[cell][0]))
        self.per_cell("E4", peaks, "worklist", "peak pending items as predicted for the shape",
                      lambda cell: self.peak(cell, "worklist", peaks[cell][1]))
        self.per_cell("E5", every, "", "frames <= min(h_F + h_T, P + 1); items <= 1 + 255 (h_F + h_T)",
                      self.structural_bounds)
        self.per_cell("M1", every, "frame", "88 (L + 1) + L <= m <= 88 (L + 1) + L + (h_F + h_T + 2) n",
                      self.frame_heap_bounds)
        self.per_cell("M2", every, "worklist", "104 W + P <= m <= 104 W + P + 3 n", self.worklist_heap_bounds)
        for arm, heap in (("frame", 266), ("worklist", 53_146)):
            self.per_cell("M3", ["memory:65536"], arm, f"m = {heap} in 2 allocations",
                          lambda cell, arm=arm, heap=heap: self.exact_heap(cell, arm, heap))
        for arm in ARMS:
            self.per_cell("M4", durable, arm, "allocations = R + 2",
                          lambda cell, arm=arm: self.allocations(cell, arm))
        for shape in SHAPES:
            if len(SHAPES[shape]) == 3:
                self.exponents(shape)
        self.per_cell("G3", [f"deep-low:{size}" for size in SHAPES["deep-low"]], "worklist", "m <= 4 k + 1024",
                      lambda cell: (f"{self.heap(cell, 'worklist')}",
                                    self.heap(cell, "worklist") <= 4 * cell_parts(cell)[1] + 1024))
        self.over_shape("G3", "long-key", "worklist", "m differs by at most 64 bytes between the sizes",
                        lambda cells: self.spread(cells, 64))
        self.per_cell("R1", every, "", "time ratio frame/worklist in the predicted range", self.time_range)
        self.per_cell("R2", ["wide:32"], "", "heap ratio above 1.3",
                      lambda cell: (f"{self.heap_ratio(cell):.4f}", self.heap_ratio(cell) > 1.3))
        self.per_cell("R2", ["wide:127"], "", "heap ratio below 0.9",
                      lambda cell: (f"{self.heap_ratio(cell):.4f}", self.heap_ratio(cell) < 0.9))
        self.over_shape("R2", "wide", "", "heap ratio decreasing in b", lambda cells: self.monotone(cells, -1))
        ranges = {cell: bounds for cell in every if (bounds := heap_ratio_range(cell)) is not None}
        self.per_cell("R2", ranges, "", "heap ratio in the predicted range",
                      lambda cell: self.heap_range(cell, *ranges[cell]))
        self.per_cell("R2", ["long-key:1024"], "", "heap ratio at least 40",
                      lambda cell: (f"{self.heap_ratio(cell):.4f}", self.heap_ratio(cell) >= 40))
        self.over_shape("R2", "long-key", "", "heap ratio increasing in V", lambda cells: self.monotone(cells, 1))
        self.per_cell("R2", ["memory:65536"], "", "heap ratio = 266/53146",
                      lambda cell: (f"{self.heap(cell, 'frame')}/{self.heap(cell, 'worklist')}",
                                    self.heap(cell, "frame") * 53_146 == self.heap(cell, "worklist") * 266))
        self.per_cell("R3", durable, "", "heap ratio above 0.5",
                      lambda cell: (f"{self.heap_ratio(cell):.4f}", self.heap_ratio(cell) > 0.5))
        for arm in ARMS:
            self.per_cell("V1", every, arm, "VmHWM after the first walk - VmRSS before it < 4 MiB",
                          lambda cell, arm=arm: (f"{self.rss_increment(cell, arm)}",
                                                 self.rss_increment(cell, arm) < RSS_BOUND))

    def equal_reads(self, cell):
        fixture = self.fixtures[cell]
        counts = [tuple(self.process(cell, arm)[field] for field in ("reads", "read_bytes", "differences"))
                  for arm in ARMS]
        expected = (fixture["unshared"], fixture["unshared_bytes"])
        return f"{counts[0]} {counts[1]} R, B = {expected}", (
            counts[0] == counts[1] and counts[0][:2] == expected)

    def reservation(self, cell):
        longest, process = self.fixtures[cell]["longest_key"], self.process(cell, "frame")
        observed = (process["reserved_items"], process["reserved_path"], process["peak_items"])
        return f"{observed} L = {longest}", (
            observed[:2] == (longest + 1, longest) and observed[2] <= longest + 1)

    def peak(self, cell, arm, expected):
        peak = self.process(cell, arm)["peak_items"]
        return f"{peak} predicted {expected}", peak == expected

    def structural_bounds(self, cell):
        fixture = self.fixtures[cell]
        chains = fixture["chain_from"] + fixture["chain_to"]
        frames, items = (self.process(cell, arm)["peak_items"] for arm in ARMS)
        bounds = (min(chains, fixture["path"] + 1), 1 + 255 * chains)
        return f"{(frames, items)} bounds {bounds}", frames <= bounds[0] and items <= bounds[1]

    def frame_heap_bounds(self, cell):
        fixture = self.fixtures[cell]
        low = FRAME_BYTES * (fixture["longest_key"] + 1) + fixture["longest_key"]
        high = low + (fixture["chain_from"] + fixture["chain_to"] + 2) * fixture["largest_object"]
        heap = self.heap(cell, "frame")
        return f"{heap} in [{low}, {high}]", low <= heap <= high

    def worklist_heap_bounds(self, cell):
        fixture = self.fixtures[cell]
        low = ITEM_BYTES * fixture["worklist"] + fixture["path"]
        high = low + 3 * fixture["largest_object"]
        heap = self.heap(cell, "worklist")
        return f"{heap} in [{low}, {high}]", low <= heap <= high

    def exact_heap(self, cell, arm, heap):
        observed = (self.heap(cell, arm), self.process(cell, arm)["allocations"])
        return f"{observed}", observed == (heap, 2)

    def allocations(self, cell, arm):
        observed, unshared = self.process(cell, arm)["allocations"], self.fixtures[cell]["unshared"]
        return f"{observed} R = {unshared}", observed == unshared + 2

    def exponents(self, shape):
        cells = self.shape_cells(shape)
        heap_rules = {
            ("deep-high", "frame"): (0.95, 1.05), ("deep-low", "frame"): (0.95, 1.05),
            ("long-key", "frame"): (0.98, 1.02), ("deep-high", "worklist"): (0.95, 1.05),
        }
        if cells is None:
            for arm in ARMS:
                self.check("G1", f"{shape}:*", arm, "time exponent within the reads and bytes exponents",
                           "not measured", None)
                if (shape, arm) in heap_rules:
                    self.check("G2" if arm == "frame" else "G3", f"{shape}:*", arm, "heap exponent",
                               "not measured", None)
            return
        reads = self.fit(cells, "", "reads", [self.fixtures[cell]["unshared"] for cell in cells])
        read_bytes = self.fit(cells, "", "read_bytes", [self.fixtures[cell]["unshared_bytes"] for cell in cells])
        low, high = min(reads, read_bytes) - 0.10, max(reads, read_bytes) + 0.15
        for arm in ARMS:
            exponent = self.fit(cells, arm, "time", [self.medians(cell, arm) for cell in cells])
            self.check("G1", f"{shape}:*", arm, "time exponent in [min(e_R, e_B) - 0.10, max(e_R, e_B) + 0.15]",
                       f"{exponent:.4f} in [{low:.4f}, {high:.4f}]", low <= exponent <= high)
            heap = self.fit(cells, arm, "heap", [self.heap(cell, arm) for cell in cells])
            if (shape, arm) in heap_rules:
                low_heap, high_heap = heap_rules[shape, arm]
                self.check("G2" if arm == "frame" else "G3", f"{shape}:*", arm,
                           f"heap exponent in [{low_heap}, {high_heap}]", f"{heap:.4f}",
                           low_heap <= heap <= high_heap)

    def spread(self, cells, bound):
        heaps = [self.heap(cell, "worklist") for cell in cells]
        return f"{heaps}", max(heaps) - min(heaps) <= bound

    def time_range(self, cell):
        low, high = time_ratio_range(cell)
        point, lower, upper = self.time_ratio(cell)
        return f"{point:.4f} (99 % interval {lower:.4f} to {upper:.4f}) in [{low}, {high}]", low <= point <= high

    def heap_range(self, cell, low, high):
        ratio = self.heap_ratio(cell)
        return f"{ratio:.4f} in [{low}, {high}]", low <= ratio <= high

    def monotone(self, cells, direction):
        ratios = [self.heap_ratio(cell) for cell in cells]
        return f"{[round(ratio, 4) for ratio in ratios]}", all(
            (after - before) * direction > 0 for before, after in zip(ratios, ratios[1:]))

    def summary(self):
        rows = []
        for cell in self.cells:
            fixture = self.fixtures[cell]
            frame, worklist = (self.process(cell, arm) for arm in ARMS)
            point, lower, upper = self.time_ratio(cell)
            rows.append(dict(zip(SUMMARY_COLUMNS, (
                cell, size_parameter(cell, fixture), fixture["longest_key"], fixture["unshared"],
                fixture["unshared_bytes"], fixture["largest_object"], fixture["chain_from"],
                fixture["chain_to"], frame["peak_items"], worklist["peak_items"], fixture["path"],
                frame["peak_live_bytes"], worklist["peak_live_bytes"], f"{self.heap_ratio(cell):.6f}",
                frame["allocations"], worklist["allocations"],
                int(statistics.median(self.medians(cell, "frame"))),
                int(statistics.median(self.medians(cell, "worklist"))),
                f"{point:.6f}", f"{lower:.6f}", f"{upper:.6f}",
                self.rss_increment(cell, "frame"), self.rss_increment(cell, "worklist"),
            ))))
        return rows


def write_table(path, columns, rows, delimiter=","):
    with path.open("w", newline="", encoding="utf-8") as output:
        writer = csv.DictWriter(output, fieldnames=columns, delimiter=delimiter, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def analyze(directory):
    analysis = Analysis(
        read_rows(directory / "fixtures.csv", FIXTURE_COLUMNS),
        read_rows(directory / "processes.csv", PROCESS_COLUMNS),
    )
    analysis.run()
    write_table(directory / "checks.csv", CHECK_COLUMNS, analysis.checks)
    write_table(directory / "fits.csv", FIT_COLUMNS, analysis.fits)
    write_table(directory / "summary.tsv", SUMMARY_COLUMNS, analysis.summary(), delimiter="\t")
    measured = [row for row in analysis.checks if row["measured"]]
    contradicted = [row for row in measured if row["contradicted"]]
    print(f"cells measured: {len(analysis.cells)} of {len(all_cells())}")
    print(f"checks: {len(analysis.checks)}; measured: {len(measured)}; contradicted: {len(contradicted)}")
    for row in contradicted:
        print(f"contradicted {row['check']} {row['cell']} {row['arm']}: {row['rule']}: {row['observed']}")


def main():
    parser = argparse.ArgumentParser(description="Measure and analyze the two state-difference walks.")
    parser.add_argument("--output", type=Path, required=True, help="directory of the tables")
    parser.add_argument("--fixtures", type=Path, help="directory of the durable fixture stores")
    parser.add_argument("--binary", type=Path, help="release rspace++ lib test binary")
    parser.add_argument("--source", help="commit and tree that the binary was built from")
    parser.add_argument("--cpu", type=int, default=8)
    parser.add_argument("--pairs", type=int, default=10)
    parser.add_argument("--rounds", type=int, default=51)
    parser.add_argument("--warmup", type=int, default=5)
    parser.add_argument("--child-timeout", type=float, default=3600.0)
    parser.add_argument("--cells", nargs="+", help="shape:size; the registered cells when omitted")
    parser.add_argument("--analyze-only", action="store_true")
    arguments = parser.parse_args()
    failed = []
    try:
        if not arguments.analyze_only:
            if arguments.binary is None or arguments.source is None:
                parser.error("collection needs --binary and --source")
            failed = collect(arguments)
        analyze(arguments.output)
    except CollectionError as error:
        print(f"state-difference-walks: {error}", file=sys.stderr)
        return 3
    if failed:
        print(f"not measured: {', '.join(failed)}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
