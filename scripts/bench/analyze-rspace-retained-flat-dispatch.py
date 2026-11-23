"""Analyze the preregistered flat-dispatch comparison of the retained set automaton.

Task 14339 compares the generated flat-dispatch transition index (arm
``flat_dispatch``, behind the feature ``retained-flat-dispatch-experiment``)
with the production PathMap index (arm ``pathmap``) in one feature build, as
decision D6 of docs/design/rspace/pathmap-bag-rspace-integration.md
("Generated flat-dispatch treatment of the retained set automaton")
prescribes. The no-index ``control`` arms run alongside and are reported as
context only.

The analyzer rejects an incomplete run before computing anything: every
timed cell must hold its preregistered sample count per arm, every timed
benchmark must reach "Analyzing" in the run log with no panic anywhere (each
flat_dispatch fixture asserts its preflight before its benchmark starts, so a
failed preflight panics first), and the two outputs of
rspace_retained_automaton_space must be byte-identical.

For each timed cell it computes the flat_dispatch/pathmap ratio of the mean
time per iteration, the one-sided 99% upper bound of that ratio from an
unpaired bootstrap (10,000 resamples per arm, seed 0x41315648, a fresh
generator for every bound, treatment indices drawn before control indices),
the same bound for an A/A split of the pathmap samples into even
(pseudo-treatment) and odd (pseudo-control) sample indices, and the rule of
experiment P. In a space cell the ratio is that of the live bytes after
compile; it is deterministic and is its own guardrail value.

Outputs: the samples CSV (``group,arm,size,sample,iters,time_ns,mean_ns``,
``mean_ns = time_ns / iters``, ``sample`` the zero-based index in Criterion's
sample.json), the guardrails CSV (``arm,cell,value``: arm flat_dispatch holds
the 29 treatment values of experiment G, arm aa_noise_floor the A/A bounds of
the 24 timed cells) and the summary TSV, whose header records the SHA-256 of
the log, both CSV files, both space outputs and this analyzer.

Exit status: 0 for a valid run, 3 for a void run (an A/A bound above 1.05, or
an A/A split that P's rule accepts), 2 for an invalid input.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import io
import json
import math
import platform
import statistics
import sys
from pathlib import Path
from typing import Any

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

import numpy as np
import scipy
from scipy.stats import ttest_ind

from paired_benchmark_statistics import sample_summary

SCHEMA = "rspace-retained-flat-dispatch-v1"
CONTROL = "pathmap"
TREATMENT = "flat_dispatch"
NO_INDEX = "control"
AA_NOISE_FLOOR = "aa_noise_floor"
SEED = 0x4131_5648
SELF_TEST_SEED = 0x4131_4339
REPLICATES = 10_000
CONFIDENCE = 0.99
GUARDRAIL = 1.05
P_ALPHA = 0.01
P_MIN_COHENS_D = 0.5
P_MIN_IMPROVEMENT = 0.05
SIZES = (16, 256, 4096)
END_TO_END_SAMPLES = 51
SELECTOR_SAMPLES = 82
GROUPS: tuple[tuple[str, str, tuple[str, ...], int], ...] = (
    ("end_to_end", "waiting_receive_diverse_prefix", (NO_INDEX, CONTROL, TREATMENT), END_TO_END_SAMPLES),
    ("end_to_end", "waiting_receive_shared_prefix", (NO_INDEX, CONTROL, TREATMENT), END_TO_END_SAMPLES),
    ("product", "retained_bag_product_diverse_prefix", (NO_INDEX, CONTROL, TREATMENT), SELECTOR_SAMPLES),
    ("product", "retained_bag_product_shared_prefix", (NO_INDEX, CONTROL, TREATMENT), SELECTOR_SAMPLES),
    ("product", "retained_bag_product_multikey_diverse_prefix", (CONTROL, TREATMENT), SELECTOR_SAMPLES),
    ("product", "retained_bag_product_multikey_shared_prefix", (CONTROL, TREATMENT), SELECTOR_SAMPLES),
    ("compile", "retained_automaton_compile_diverse_prefix", (CONTROL, TREATMENT), SELECTOR_SAMPLES),
    ("compile", "retained_automaton_compile_shared_prefix", (CONTROL, TREATMENT), SELECTOR_SAMPLES),
)
PRIMARY = ("waiting_receive_shared_prefix", 4096)
SPACE_GROUP = "rspace_retained_automaton_space"
CORPORA = ("diverse", "shared")
SPACE_COLUMNS = (
    "arm",
    "corpus",
    "size",
    "compile_allocations",
    "compile_allocated_bytes",
    "live_bytes_after_compile",
    "candidate_count",
    "indexed_candidate_count",
    "pattern_count",
    "indexed_pattern_count",
    "fallback_pattern_count",
    "terminal_count",
    "distinct_terminal_path_count",
    "shared_terminal_count",
    "live_terminal_count",
    "dead_terminal_count",
    "maximum_terminal_depth",
)
SPACE_STATS = SPACE_COLUMNS[6:]
LIVE_BYTES = "live_bytes_after_compile"
SAMPLE_COLUMNS = ("group", "arm", "size", "sample", "iters", "time_ns", "mean_ns")
GUARDRAIL_COLUMNS = ("arm", "cell", "value")
SUMMARY_COLUMNS = (
    "kind",
    "cell",
    "size",
    "unit",
    "role",
    "pathmap_n",
    "flat_dispatch_n",
    "pathmap_mean",
    "pathmap_standard_deviation",
    "flat_dispatch_mean",
    "flat_dispatch_standard_deviation",
    "ratio",
    "upper99",
    "aa_ratio",
    "aa_upper99",
    "aa_accepted_by_p_rule",
    "welch_t",
    "welch_p_less",
    "cohens_d",
    "relative_improvement",
    "p_rule_accepted",
    "no_index_control_mean",
)


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("input", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--summary-tsv", type=Path, required=True)
    parser.add_argument("--bootstrap-replicates", type=int, default=REPLICATES)
    parser.add_argument("--guardrails", type=Path, required=True)
    parser.add_argument("--baseline", required=True)
    parser.add_argument("--seam-baseline", required=True)
    parser.add_argument("--space", type=Path, required=True)
    parser.add_argument("--space-repeat", type=Path, required=True)
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--facts", type=Path)
    return parser.parse_args(argv)


def sha256_of(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def number_text(value: float) -> str:
    if float(value).is_integer() and abs(value) < 2**53:
        return str(int(value))
    return repr(float(value))


def read_sample(path: Path, expected: int) -> list[tuple[float, float]]:
    try:
        data = json.loads(path.read_text())
    except FileNotFoundError as error:
        raise ValueError(f"{path}: missing") from error
    if not isinstance(data, dict) or set(data) != {"sampling_mode", "iters", "times"}:
        raise ValueError(f"{path}: not a Criterion sample.json")
    if data["sampling_mode"] not in ("Linear", "Flat"):
        raise ValueError(f"{path}: unknown sampling mode {data['sampling_mode']!r}")
    iters, times = data["iters"], data["times"]
    if len(iters) != len(times):
        raise ValueError(f"{path}: {len(iters)} iteration counts for {len(times)} times")
    if len(iters) != expected:
        raise ValueError(f"{path}: {len(iters)} samples, {expected} preregistered")
    pairs = []
    for index, (count, elapsed) in enumerate(zip(iters, times)):
        count, elapsed = float(count), float(elapsed)
        if not (math.isfinite(count) and count > 0 and count.is_integer()):
            raise ValueError(f"{path}: sample {index} has iteration count {count!r}")
        if not (math.isfinite(elapsed) and elapsed > 0):
            raise ValueError(f"{path}: sample {index} has time {elapsed!r}")
        pairs.append((count, elapsed))
    return pairs


def benchmark_id(group: str, arm: str, size: int) -> str:
    return f"{group}/{arm}/{size}"


def read_matrix(root: Path, baseline: str) -> dict[tuple[str, int], dict[str, list[tuple[float, float]]]]:
    matrix: dict[tuple[str, int], dict[str, list[tuple[float, float]]]] = {}
    for _, group, arms, expected in GROUPS:
        for size in SIZES:
            matrix[(group, size)] = {
                arm: read_sample(root / group / arm / str(size) / baseline / "sample.json", expected)
                for arm in arms
            }
    return matrix


def check_log(text: str) -> list[str]:
    lines = text.splitlines()
    panics = [line for line in lines if "panicked at" in line]
    if panics:
        raise ValueError(f"the log holds a panic: {panics[0]!r}")
    analyzed = {line.rstrip() for line in lines}
    expected = [
        benchmark_id(group, arm, size)
        for _, group, arms, _ in GROUPS
        for size in SIZES
        for arm in arms
    ]
    missing = [name for name in expected if f"Benchmarking {name}: Analyzing" not in analyzed]
    if missing:
        raise ValueError(f"{len(missing)} timed benchmarks never reach Analyzing in the log, first {missing[0]}")
    return expected


def read_space(path: Path) -> dict[tuple[str, str, int], dict[str, int]]:
    rows = path.read_text().splitlines()
    if not rows or tuple(rows[0].split("\t")) != SPACE_COLUMNS:
        raise ValueError(f"{path}: the header is not the space benchmark's")
    table: dict[tuple[str, str, int], dict[str, int]] = {}
    for line_number, line in enumerate(rows[1:], start=2):
        fields = line.split("\t")
        if len(fields) != len(SPACE_COLUMNS):
            raise ValueError(f"{path}:{line_number}: {len(fields)} fields")
        arm, corpus = fields[0], fields[1]
        try:
            values = {name: int(value) for name, value in zip(SPACE_COLUMNS[2:], fields[2:])}
        except ValueError as error:
            raise ValueError(f"{path}:{line_number}: a field is not an integer") from error
        key = (arm, corpus, values["size"])
        if arm not in (CONTROL, TREATMENT) or corpus not in CORPORA or values["size"] not in SIZES:
            raise ValueError(f"{path}:{line_number}: unexpected cell {key!r}")
        if key in table:
            raise ValueError(f"{path}:{line_number}: duplicate cell {key!r}")
        table[key] = values
    if len(table) != len(CORPORA) * len(SIZES) * 2:
        raise ValueError(f"{path}: {len(table)} rows, {len(CORPORA) * len(SIZES) * 2} expected")
    return table


def space_cells(table: dict[tuple[str, str, int], dict[str, int]]) -> list[dict[str, Any]]:
    cells = []
    for corpus in CORPORA:
        for size in SIZES:
            control = table[(CONTROL, corpus, size)]
            treatment = table[(TREATMENT, corpus, size)]
            for name in SPACE_STATS:
                if control[name] != treatment[name]:
                    raise ValueError(f"space {corpus}/{size}: {name} differs between the arms")
            if control[LIVE_BYTES] <= 0 or treatment[LIVE_BYTES] <= 0:
                raise ValueError(f"space {corpus}/{size}: live bytes must be positive")
            cells.append(
                {
                    "kind": "space",
                    "cell": f"{SPACE_GROUP}/{corpus}/{size}",
                    "size": size,
                    "unit": "live bytes after compile",
                    "control": control[LIVE_BYTES],
                    "treatment": treatment[LIVE_BYTES],
                    "ratio": treatment[LIVE_BYTES] / control[LIVE_BYTES],
                }
            )
    return cells


def bootstrap_upper_bound(
    treatment: list[float], control: list[float], replicates: int, seed: int
) -> float:
    if replicates < REPLICATES:
        raise ValueError(f"at least {REPLICATES} bootstrap replicates are required")
    treated = np.asarray(treatment, dtype=np.float64)
    controls = np.asarray(control, dtype=np.float64)
    for values in (treated, controls):
        if values.size < 2 or not np.all(np.isfinite(values)) or np.any(values <= 0):
            raise ValueError("bootstrap arms need at least two finite positive observations")
    generator = np.random.default_rng(seed)
    treatment_draws = generator.integers(0, treated.size, size=(replicates, treated.size))
    control_draws = generator.integers(0, controls.size, size=(replicates, controls.size))
    ratios = treated[treatment_draws].mean(axis=1) / controls[control_draws].mean(axis=1)
    return float(np.quantile(ratios, CONFIDENCE))


def cohens_d(control: list[float], treatment: list[float]) -> float:
    count_control, count_treatment = len(control), len(treatment)
    pooled = math.sqrt(
        (
            (count_control - 1) * statistics.variance(control)
            + (count_treatment - 1) * statistics.variance(treatment)
        )
        / (count_control + count_treatment - 2)
    )
    if pooled == 0:
        return 0.0
    return (statistics.mean(treatment) - statistics.mean(control)) / pooled


def p_rule(control: list[float], treatment: list[float]) -> dict[str, Any]:
    test = ttest_ind(treatment, control, equal_var=False, alternative="less")
    statistic, pvalue = float(test.statistic), float(test.pvalue)
    effect = cohens_d(control, treatment)
    control_mean = statistics.mean(control)
    improvement = (control_mean - statistics.mean(treatment)) / abs(control_mean)
    accepted = (
        math.isfinite(pvalue)
        and pvalue < P_ALPHA
        and abs(effect) >= P_MIN_COHENS_D
        and improvement >= P_MIN_IMPROVEMENT
    )
    return {
        "welch_t": statistic,
        "welch_p_less": pvalue,
        "cohens_d": effect,
        "relative_improvement": improvement,
        "accepted": accepted,
    }


def per_iteration(pairs: list[tuple[float, float]]) -> list[float]:
    return [elapsed / count for count, elapsed in pairs]


def timed_cell(
    kind: str,
    group: str,
    size: int,
    arms: dict[str, list[tuple[float, float]]],
    replicates: int,
) -> dict[str, Any]:
    control = per_iteration(arms[CONTROL])
    treatment = per_iteration(arms[TREATMENT])
    even, odd = control[0::2], control[1::2]
    control_summary = sample_summary(control)
    treatment_summary = sample_summary(treatment)
    rule = p_rule(control, treatment)
    aa_rule = p_rule(odd, even)
    no_index = statistics.mean(per_iteration(arms[NO_INDEX])) if NO_INDEX in arms else None
    return {
        "kind": kind,
        "cell": f"{group}/{size}",
        "group": group,
        "size": size,
        "unit": "ns per produce" if kind == "end_to_end" else "ns per iteration",
        "control_summary": control_summary,
        "treatment_summary": treatment_summary,
        "ratio": treatment_summary["mean"] / control_summary["mean"],
        "upper99": bootstrap_upper_bound(treatment, control, replicates, SEED),
        "aa_ratio": statistics.mean(even) / statistics.mean(odd),
        "aa_upper99": bootstrap_upper_bound(even, odd, replicates, SEED),
        "aa_rule": aa_rule,
        "rule": rule,
        "no_index_mean": no_index,
    }


def sample_rows(matrix: dict[tuple[str, int], dict[str, list[tuple[float, float]]]]) -> str:
    buffer = io.StringIO()
    writer = csv.writer(buffer, lineterminator="\n")
    writer.writerow(SAMPLE_COLUMNS)
    for _, group, arms, _ in GROUPS:
        for size in SIZES:
            for arm in arms:
                for index, (count, elapsed) in enumerate(matrix[(group, size)][arm]):
                    writer.writerow(
                        (
                            group,
                            arm,
                            size,
                            index,
                            number_text(count),
                            number_text(elapsed),
                            repr(elapsed / count),
                        )
                    )
    return buffer.getvalue()


def guardrail_rows(timed: list[dict[str, Any]], space: list[dict[str, Any]]) -> tuple[str, list[tuple[str, float]]]:
    treatment_values = [
        (cell["cell"], cell["upper99"])
        for cell in timed
        if (cell["group"], cell["size"]) != PRIMARY
    ] + [(cell["cell"], cell["ratio"]) for cell in space]
    noise_floor = [(cell["cell"], cell["aa_upper99"]) for cell in timed]
    if len(treatment_values) != 29 or len(noise_floor) != 24:
        raise ValueError("the guardrail family must hold 29 treatment values and 24 A/A bounds")
    buffer = io.StringIO()
    writer = csv.writer(buffer, lineterminator="\n")
    writer.writerow(GUARDRAIL_COLUMNS)
    for cell, value in treatment_values:
        writer.writerow((TREATMENT, cell, repr(value)))
    for cell, value in noise_floor:
        writer.writerow((AA_NOISE_FLOOR, cell, repr(value)))
    return buffer.getvalue(), treatment_values


def fixed(value: float | None, digits: int = 6) -> str:
    if value is None:
        return "NA"
    return f"{value:.{digits}f}"


def summary_table(timed: list[dict[str, Any]], space: list[dict[str, Any]]) -> list[str]:
    lines = ["\t".join(SUMMARY_COLUMNS)]
    for cell in timed:
        role = "P" if (cell["group"], cell["size"]) == PRIMARY else "G"
        rule, aa_rule = cell["rule"], cell["aa_rule"]
        lines.append(
            "\t".join(
                (
                    cell["kind"],
                    cell["cell"],
                    str(cell["size"]),
                    cell["unit"],
                    role,
                    str(cell["control_summary"]["n"]),
                    str(cell["treatment_summary"]["n"]),
                    fixed(cell["control_summary"]["mean"], 3),
                    fixed(cell["control_summary"]["standard_deviation"], 3),
                    fixed(cell["treatment_summary"]["mean"], 3),
                    fixed(cell["treatment_summary"]["standard_deviation"], 3),
                    fixed(cell["ratio"]),
                    fixed(cell["upper99"]),
                    fixed(cell["aa_ratio"]),
                    fixed(cell["aa_upper99"]),
                    "yes" if aa_rule["accepted"] else "no",
                    fixed(rule["welch_t"], 4),
                    f"{rule['welch_p_less']:.6g}",
                    fixed(rule["cohens_d"], 4),
                    fixed(rule["relative_improvement"]),
                    "yes" if rule["accepted"] else "no",
                    fixed(cell["no_index_mean"], 3),
                )
            )
        )
    for cell in space:
        lines.append(
            "\t".join(
                (
                    cell["kind"],
                    cell["cell"],
                    str(cell["size"]),
                    cell["unit"],
                    "G",
                    "1",
                    "1",
                    str(cell["control"]),
                    "NA",
                    str(cell["treatment"]),
                    "NA",
                    fixed(cell["ratio"]),
                    fixed(cell["ratio"]),
                    *(["NA"] * 8),
                    "NA",
                )
            )
        )
    return lines


def read_facts(path: Path | None) -> list[str]:
    if path is None:
        return []
    facts = json.loads(path.read_text())
    lines = facts.get("header", [])
    if not isinstance(lines, list) or not all(isinstance(line, str) for line in lines):
        raise ValueError(f"{path}: header must be a list of strings")
    if any("\n" in line or "\r" in line for line in lines):
        raise ValueError(f"{path}: a header line holds a line break")
    return lines


def analyze(args: argparse.Namespace) -> int:
    analyzer = Path(__file__).resolve().read_bytes()
    log_bytes = args.log.read_bytes()
    space_bytes = args.space.read_bytes()
    repeat_bytes = args.space_repeat.read_bytes()
    if space_bytes != repeat_bytes:
        raise ValueError("the two outputs of rspace_retained_automaton_space differ")
    check_log(log_bytes.decode("utf-8", errors="replace"))
    matrix = read_matrix(args.input, args.baseline)
    seam = per_iteration(
        read_sample(
            args.input / PRIMARY[0] / CONTROL / str(PRIMARY[1]) / args.seam_baseline / "sample.json",
            END_TO_END_SAMPLES,
        )
    )
    space = space_cells(read_space(args.space))
    timed = [
        timed_cell(kind, group, size, matrix[(group, size)], args.bootstrap_replicates)
        for kind, group, _, _ in GROUPS
        for size in SIZES
    ]
    samples_text = sample_rows(matrix)
    guardrails_text, guardrail_values = guardrail_rows(timed, space)
    args.output.write_text(samples_text)
    args.guardrails.write_text(guardrails_text)

    primary = next(cell for cell in timed if (cell["group"], cell["size"]) == PRIMARY)
    worst_cell, worst_value = max(guardrail_values, key=lambda item: item[1])
    g_accepted = worst_value <= GUARDRAIL
    p_accepted = primary["rule"]["accepted"]
    loud = [cell["cell"] for cell in timed if cell["aa_upper99"] > GUARDRAIL]
    fooled = [cell["cell"] for cell in timed if cell["aa_rule"]["accepted"]]
    void = bool(loud or fooled)
    noise = max(timed, key=lambda cell: cell["aa_upper99"])
    seam_mean = statistics.mean(seam)
    feature_mean = primary["control_summary"]["mean"]
    rule = primary["rule"]

    header = [
        "RSpace retained set automaton: generated flat dispatch against PathMap, experiments P and G of task 14339.",
        f"Schema {SCHEMA}; analyzer sha256:{sha256_of(analyzer)}; Criterion baselines {args.baseline} (feature build)"
        f" and {args.seam_baseline} (seam, default build).",
        *read_facts(args.facts),
        f"Statistics: per cell the flat_dispatch/pathmap ratio of mean time per iteration (mean of time_ns/iters);"
        f" one-sided {CONFIDENCE:.0%} upper bound from an unpaired bootstrap, {args.bootstrap_replicates} resamples"
        f" per arm, seed {SEED:#x}; A/A: pathmap even against odd sample index; space: ratio of live bytes after"
        " compile; P's rule: one-sided Welch t at alpha 0.01, |Cohen's d| >= 0.5, mean improvement >= 5%.",
        f"Software: Python {platform.python_version()}, NumPy {np.__version__}, SciPy {scipy.__version__}.",
        "Validity: every timed benchmark reaches Analyzing in the log and no panic occurs, so every flat_dispatch"
        " preflight passed before its benchmark; the two space outputs are byte-identical; "
        + (
            "VOID: "
            + "; ".join(
                part
                for part in (
                    f"A/A bound above {GUARDRAIL} in {', '.join(loud)}" if loud else "",
                    f"A/A split accepted by P's rule in {', '.join(fooled)}" if fooled else "",
                )
                if part
            )
            if void
            else f"every A/A bound is at most {GUARDRAIL} (largest {noise['aa_upper99']:.6f} in {noise['cell']})"
            " and P's rule accepts no A/A split."
        ),
        f"Analyzer view of P ({PRIMARY[0]}/{PRIMARY[1]}): {'ACCEPTED' if p_accepted else 'REJECTED'}; ratio"
        f" {primary['ratio']:.6f}, upper bound {primary['upper99']:.6f}, Welch t {rule['welch_t']:.4f}, one-sided"
        f" p {rule['welch_p_less']:.6g}, Cohen's d {rule['cohens_d']:.4f}, mean improvement"
        f" {rule['relative_improvement']:.6f}.",
        f"Analyzer view of G: {'ACCEPTED' if g_accepted else 'REJECTED'}; largest of the 29 values"
        f" {worst_value:.6f} in {worst_cell} (threshold {GUARDRAIL}).",
        f"Seam (reported, not decided): default-build pathmap mean {seam_mean:.3f} ns against the feature build's"
        f" {feature_mean:.3f} ns in {PRIMARY[0]}/{PRIMARY[1]}, ratio {seam_mean / feature_mean:.6f}.",
        f"SHA-256: {args.log.name} {sha256_of(log_bytes)}; {args.output.name} {sha256_of(samples_text.encode())};"
        f" {args.guardrails.name} {sha256_of(guardrails_text.encode())}; {args.space.name} {sha256_of(space_bytes)};"
        f" {args.space_repeat.name} {sha256_of(repeat_bytes)}; {Path(__file__).name} {sha256_of(analyzer)}.",
    ]
    lines = [f"# {line}" for line in header] + summary_table(timed, space)
    args.summary_tsv.write_text("\n".join(lines) + "\n")
    print(f"P {'accepted' if p_accepted else 'rejected'} by the analyzer: ratio {primary['ratio']:.6f}")
    print(f"G {'accepted' if g_accepted else 'rejected'} by the analyzer: max {worst_value:.6f} in {worst_cell}")
    print(f"largest A/A bound {noise['aa_upper99']:.6f} in {noise['cell']}; void {void}")
    print(f"wrote {args.output}, {args.guardrails}, {args.summary_tsv}")
    return 3 if void else 0


def require(condition: bool, message: str) -> None:
    if not condition:
        raise AssertionError(message)


def self_test() -> int:
    generator = np.random.default_rng(SELF_TEST_SEED)
    for count in (END_TO_END_SAMPLES, SELECTOR_SAMPLES):
        control = [float(value) for value in 100_000.0 * np.exp(generator.normal(0.0, 0.01, count))]
        slower = [value * 1.10 for value in control]
        slower_bound = bootstrap_upper_bound(slower, control, REPLICATES, SEED)
        require(slower_bound > GUARDRAIL, f"n={count}: a 10% slower treatment has bound {slower_bound}")
        even, odd = control[0::2], control[1::2]
        aa_rule = p_rule(odd, even)
        require(not aa_rule["accepted"], f"n={count}: P's rule accepts an A/A split")
        aa_bound = bootstrap_upper_bound(even, odd, REPLICATES, SEED)
        require(aa_bound <= GUARDRAIL, f"n={count}: the A/A bound of a quiet control is {aa_bound}")
        faster = [value * 0.90 for value in control]
        faster_rule = p_rule(control, faster)
        require(faster_rule["accepted"], f"n={count}: P's rule rejects a 10% faster treatment")
        faster_bound = bootstrap_upper_bound(faster, control, REPLICATES, SEED)
        require(faster_bound < 1.0, f"n={count}: a 10% faster treatment has bound {faster_bound}")
        print(
            f"self-test n={count}: x1.10 bound {slower_bound:.6f} > {GUARDRAIL}; A/A bound {aa_bound:.6f},"
            f" A/A rule rejected (p {aa_rule['welch_p_less']:.6g}, improvement {aa_rule['relative_improvement']:.6f});"
            f" x0.90 rule accepted, bound {faster_bound:.6f}"
        )
    require(
        per_iteration([(1.0, 10.0), (2.0, 30.0)]) == [10.0, 15.0],
        "mean_ns must be time_ns / iters",
    )
    require(number_text(3.0) == "3" and number_text(2.5) == "2.5", "integral values must print as integers")
    print("self-test passed")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--self-test"]:
        return self_test()
    try:
        return analyze(parse_args(argv))
    except ValueError as error:
        print(f"invalid input: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
