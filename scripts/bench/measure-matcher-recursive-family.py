#!/usr/bin/env python3

import argparse
import hashlib
import json
import math
import os
import platform
import random
import re
import statistics
import subprocess
from pathlib import Path

FAMILIES = (
    "New",
    "Send",
    "Receive",
    "Match",
    "ENot",
    "EPlus",
    "EList",
    "ETuple",
    "EMethod",
    "EMatches",
    "ESet",
    "EMap",
    "Connective::Not",
    "Connective::And",
    "Connective::Or",
)
PROFILES = ("release", "debug")
DEPTHS = (0, 128, 512, 2048, 4096)
SAMPLES = 31
BOOTSTRAPS = 10000
SEED = 5866
THRESHOLD = 1.2
HEAP_FLOOR_BYTES = 4096
HEAP_BOUND_BYTES = 1 << 20
RSS_FLOOR_KIB = 4
BOUND_DEPTH = 4096
TREE_EXCLUDED = (".git", "target")
ROOT = Path(__file__).resolve().parents[2]
OUTPUT = ROOT / "target/verification/matcher-recursive-family-5866"
ROW = re.compile(
    r"CURSOR_RESOURCE\t([^\t\n]+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)"
)
SAMPLE_HEADER = "profile\tfamily\tdepth\tinput_bytes\tsample\telapsed_ns\tallocations\tallocated_bytes\tpeak_live_bytes\tpeak_rss_kib\n"
SAMPLE_LINE = re.compile(
    r"([^\t\n]+)\t([^\t\n]+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\t(\d+)\n"
)
FIT_COLUMNS = (
    "profile",
    "family",
    "wall_exponent",
    "wall_upper95",
    "allocation_exponent",
    "allocated_bytes_exponent",
    "baseline_rss_kib",
    "max_rss_kib",
    "heap_growth_kib_4096",
    "heap_growth_exponent",
    "heap_rule",
    "rss_growth_kib_4096",
    "rss_growth_exponent",
    "verdict",
)
LINEAR_HEAP_GROWTH = (1 << 20, 2 << 20, 4 << 20, 8 << 20)
QUADRATIC_HEAP_GROWTH = (256 << 10, 1 << 20, 4 << 20, 16 << 20)
LINEAR_RSS_GROWTH = (1024, 2048, 4096, 8192)
SELF_TEST_FITS = (
    (
        "linear-heap-growth",
        LINEAR_HEAP_GROWTH,
        LINEAR_RSS_GROWTH,
        (1, 1, 1),
        ("8192", "1.000000", "pass", "8192", "1.000000", "PASS"),
    ),
    (
        "quadratic-heap-growth-above-1-mib",
        QUADRATIC_HEAP_GROWTH,
        LINEAR_RSS_GROWTH,
        (1, 1, 1),
        ("16384", "2.000000", "fail", "8192", "1.000000", "FAIL"),
    ),
    (
        "quadratic-heap-growth-of-1-mib",
        (16 << 10, 64 << 10, 256 << 10, 1 << 20),
        LINEAR_RSS_GROWTH,
        (1, 1, 1),
        ("1024", "2.000000", "fail", "8192", "1.000000", "FAIL"),
    ),
    (
        "quadratic-heap-growth-below-1-mib",
        (8 << 10, 32 << 10, 128 << 10, 512 << 10),
        LINEAR_RSS_GROWTH,
        (1, 1, 1),
        ("512", "2.000000", "bounded", "8192", "1.000000", "PASS"),
    ),
    (
        "heap-growth-below-the-floor",
        (-8, 0, 3, 2),
        LINEAR_RSS_GROWTH,
        (1, 1, 1),
        ("4", "0.000000", "pass", "8192", "1.000000", "PASS"),
    ),
    (
        "quadratic-rss-growth-is-reported-not-decided",
        LINEAR_HEAP_GROWTH,
        (256, 1024, 4096, 16384),
        (1, 1, 1),
        ("8192", "1.000000", "pass", "16384", "2.000000", "PASS"),
    ),
    (
        "quadratic-wall-time",
        LINEAR_HEAP_GROWTH,
        LINEAR_RSS_GROWTH,
        (2, 1, 1),
        ("8192", "1.000000", "pass", "8192", "1.000000", "FAIL"),
    ),
    (
        "quadratic-allocation-count",
        LINEAR_HEAP_GROWTH,
        LINEAR_RSS_GROWTH,
        (1, 2, 1),
        ("8192", "1.000000", "pass", "8192", "1.000000", "FAIL"),
    ),
    (
        "quadratic-allocated-bytes",
        LINEAR_HEAP_GROWTH,
        LINEAR_RSS_GROWTH,
        (1, 1, 2),
        ("8192", "1.000000", "pass", "8192", "1.000000", "FAIL"),
    ),
    (
        "quadratic-wall-time-and-heap-growth",
        QUADRATIC_HEAP_GROWTH,
        LINEAR_RSS_GROWTH,
        (2, 1, 1),
        ("16384", "2.000000", "fail", "8192", "1.000000", "FAIL"),
    ),
)
MATCHER_SOURCES = (
    "models/build.rs",
    "models/src/main/protobuf/RhoTypes.proto",
    "models/src/rust/par_bag.rs",
    "models/src/rust/rholang/match_path.rs",
    "models/src/rust/rholang/match_path_cursor.rs",
    "models/src/rust/rholang/match_region_path.rs",
    "models/src/rust/rholang/match_schema.rs",
    "models/src/rust/rholang/mod.rs",
    "rholang/src/rust/interpreter/matcher/match.rs",
    "rholang/src/rust/interpreter/matcher/spatial_matcher.rs",
    "rholang/src/rust/interpreter/matcher/spatial_matcher_pda.rs",
    "rholang/tests/matcher_recursive_family_cursor.rs",
    "rholang/tests/support/counting_alloc.rs",
    "scripts/bench/measure-matcher-recursive-family.py",
)


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def matcher_source_hashes():
    return {name: sha256_file(ROOT / name) for name in MATCHER_SOURCES}


def git_object(kind, body):
    return hashlib.sha1(kind + b" " + str(len(body)).encode() + b"\0" + body).digest()


def tree_digest(directory, excluded=()):
    entries = []
    with os.scandir(directory) as listing:
        for entry in listing:
            if entry.name in excluded:
                continue
            name = os.fsencode(entry.name)
            if entry.is_symlink():
                target = os.fsencode(os.readlink(entry.path))
                entries.append((name, b"120000", git_object(b"blob", target)))
            elif entry.is_dir():
                digest = tree_digest(entry.path)
                if digest is not None:
                    entries.append((name + b"/", b"40000", digest))
            else:
                mode = b"100755" if entry.stat().st_mode & 0o100 else b"100644"
                body = Path(entry.path).read_bytes()
                entries.append((name, mode, git_object(b"blob", body)))
    if not entries:
        return None
    entries.sort()
    return git_object(
        b"tree",
        b"".join(
            mode + b" " + name.removesuffix(b"/") + b"\0" + digest
            for name, mode, digest in entries
        ),
    )


def source_tree():
    return tree_digest(ROOT, TREE_EXCLUDED).hex()


def run(command, log, env=None):
    with log.open("w") as output:
        result = subprocess.run(
            command,
            cwd=ROOT,
            env=env,
            stdout=output,
            stderr=subprocess.STDOUT,
            check=False,
        )
    if result.returncode:
        raise RuntimeError(f"{command!r} failed with {result.returncode}; see {log}")


def build(profile):
    command = [
        "cargo",
        "test",
        "--locked",
        "-p",
        "rholang",
        "--test",
        "matcher_recursive_family_cursor",
        "--no-run",
        "--message-format=json",
    ]
    if profile == "release":
        command.insert(2, "--release")
    log = OUTPUT / f"build-{profile}.log"
    env = os.environ.copy()
    env["CARGO_BUILD_JOBS"] = "2"
    run(command, log, env)
    executables = []
    for line in log.read_text().splitlines():
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        target = message.get("target") or {}
        if (
            message.get("reason") == "compiler-artifact"
            and target.get("name") == "matcher_recursive_family_cursor"
            and message.get("executable")
        ):
            executables.append(message["executable"])
    if len(executables) != 1:
        raise RuntimeError(f"expected one {profile} matcher test binary in {log}")
    return executables[0]


def slope(points):
    xs = [math.log(size) for size, _ in points]
    ys = [math.log(value) for _, value in points]
    center_x = statistics.mean(xs)
    center_y = statistics.mean(ys)
    return sum((x - center_x) * (y - center_y) for x, y in zip(xs, ys)) / sum(
        (x - center_x) ** 2 for x in xs
    )


def floored_growth(value, baseline, floor):
    return max(floor, value - baseline)


def heap_rule(exponent, growth):
    if exponent <= THRESHOLD:
        return "pass"
    if growth < HEAP_BOUND_BYTES:
        return "bounded"
    return "fail"


def cell_from_rows(rows, family, depth, where):
    if len(rows) != SAMPLES:
        raise RuntimeError(f"expected {SAMPLES} samples {where}, found {len(rows)}")
    if [int(row[3]) for row in rows] != list(range(SAMPLES)):
        raise RuntimeError(f"incomplete sample sequence {where}")
    if any(row[0] != family or int(row[1]) != depth for row in rows):
        raise RuntimeError(f"wrong fixture {where}")
    sizes = {int(row[2]) for row in rows}
    if len(sizes) != 1:
        raise RuntimeError(f"unstable encoded input size {where}")
    peaks = sorted({int(row[7]) for row in rows})
    if len(peaks) != 1:
        raise RuntimeError(f"unstable peak live heap bytes {where}: {peaks}")
    return sizes.pop(), peaks[0]


def family_fit(groups, profile, family, rng):
    cells = [groups[profile, family, depth] for depth in DEPTHS[1:]]
    sizes = [cell[0] for cell in cells]
    if sizes != sorted(sizes) or len(set(sizes)) != len(sizes):
        raise RuntimeError(f"encoded input is not increasing for {profile} {family}")
    wall_samples = [[max(1, int(row[4])) for row in cell[3]] for cell in cells]
    wall = slope(
        [(size, statistics.median(values)) for size, values in zip(sizes, wall_samples)]
    )
    bootstrap = sorted(
        slope(
            [
                (size, statistics.median(rng.choices(values, k=SAMPLES)))
                for size, values in zip(sizes, wall_samples)
            ]
        )
        for _ in range(BOOTSTRAPS)
    )
    upper = bootstrap[math.ceil(0.95 * BOOTSTRAPS) - 1]
    alloc = slope(
        [
            (size, statistics.median(int(row[5]) for row in cell[3]))
            for size, cell in zip(sizes, cells)
        ]
    )
    allocated = slope(
        [
            (size, statistics.median(int(row[6]) for row in cell[3]))
            for size, cell in zip(sizes, cells)
        ]
    )
    baseline = groups[profile, family, 0]
    baseline_rss = baseline[1]
    max_rss = max(cell[1] for cell in cells)
    bound = DEPTHS[1:].index(BOUND_DEPTH)
    heap_growths = [
        floored_growth(cell[2], baseline[2], HEAP_FLOOR_BYTES) for cell in cells
    ]
    heap_exponent = slope(list(zip(sizes, heap_growths)))
    heap_outcome = heap_rule(heap_exponent, heap_growths[bound])
    rss_growths = [
        floored_growth(cell[1], baseline_rss, RSS_FLOOR_KIB) for cell in cells
    ]
    rss_exponent = slope(list(zip(sizes, rss_growths)))
    verdict = (
        "PASS"
        if upper <= THRESHOLD
        and alloc <= THRESHOLD
        and allocated <= THRESHOLD
        and heap_outcome != "fail"
        else "FAIL"
    )
    return (
        profile,
        family,
        f"{wall:.6f}",
        f"{upper:.6f}",
        f"{alloc:.6f}",
        f"{allocated:.6f}",
        str(baseline_rss),
        str(max_rss),
        str(heap_growths[bound] // 1024),
        f"{heap_exponent:.6f}",
        heap_outcome,
        str(rss_growths[bound]),
        f"{rss_exponent:.6f}",
        verdict,
    )


def write_fits(groups, target):
    rng = random.Random(SEED)
    failures = []
    with target.open("w") as fits:
        fits.write("\t".join(FIT_COLUMNS) + "\n")
        for profile in PROFILES:
            for family in FAMILIES:
                fit = family_fit(groups, profile, family, rng)
                if fit[-1] == "FAIL":
                    failures.append((profile, family))
                fits.write("\t".join(fit) + "\n")
    if failures:
        raise RuntimeError(
            f"resource exponent threshold failed for {failures}; see {target}"
        )


def read_samples(lines):
    lines = iter(lines)
    if next(lines, None) != SAMPLE_HEADER:
        raise RuntimeError("samples do not begin with the header of this script")
    cells = {
        (profile, family, depth): []
        for profile in PROFILES
        for family in FAMILIES
        for depth in DEPTHS
    }
    for number, line in enumerate(lines, 2):
        match = SAMPLE_LINE.fullmatch(line)
        if match is None:
            raise RuntimeError(f"malformed sample in line {number}")
        profile, *row, peak = match.groups()
        key = (profile, row[0], int(row[1]))
        if key not in cells:
            raise RuntimeError(f"unknown cell {key} in line {number}")
        cells[key].append((tuple(row), int(peak)))
    groups = {}
    for key, samples in cells.items():
        rows = [row for row, _ in samples]
        size, peak_live = cell_from_rows(rows, key[1], key[2], f"of {key}")
        peaks = {peak for _, peak in samples}
        if len(peaks) != 1:
            raise RuntimeError(f"unstable process RSS of {key}")
        groups[key] = (size, peaks.pop(), peak_live, rows)
    return groups


def replay(source, output):
    with source.open() as samples:
        groups = read_samples(samples)
    output.mkdir(parents=True, exist_ok=True)
    write_fits(groups, output / "fits.tsv")
    print(f"replayed {len(groups)} cells of {source} into {output / 'fits.tsv'}")


def synthetic_family(profile, family, heap_growths, rss_growths, powers):
    sizes = (4096, 8192, 16384, 32768, 65536)
    heaps = (2544, *(2544 + growth for growth in heap_growths))
    peaks = (6000, *(6000 + growth for growth in rss_growths))
    wall, allocations, allocated = powers
    return {
        (profile, family, depth): (
            size,
            peak,
            heap,
            [
                (
                    family,
                    str(depth),
                    str(size),
                    str(sample),
                    str(size**wall + sample),
                    str(size**allocations),
                    str(size**allocated),
                    str(heap),
                )
                for sample in range(SAMPLES)
            ],
        )
        for depth, size, peak, heap in zip(DEPTHS, sizes, peaks, heaps)
    }


def self_test():
    wrong = []

    def check(name, outcome, expected):
        if outcome == expected:
            print(f"self-test: {name}: {outcome}: ok")
        else:
            print(f"self-test: {name}: {outcome}: WRONG, expected {expected}")
            wrong.append(name)

    def shown(values):
        return " ".join(
            f"{column}={value}" for column, value in zip(FIT_COLUMNS[-6:], values)
        )

    def refusal(function, *arguments):
        try:
            function(*arguments)
        except RuntimeError as error:
            return str(error)
        return "accepted"

    for name, heap_growths, rss_growths, powers, expected in SELF_TEST_FITS:
        fit = family_fit(
            synthetic_family("self-test", name, heap_growths, rss_growths, powers),
            "self-test",
            name,
            random.Random(SEED),
        )
        check(name, shown(fit[-6:]), shown(expected))

    level = synthetic_family(
        "self-test", "level", LINEAR_HEAP_GROWTH, LINEAR_RSS_GROWTH, (1, 1, 1)
    )
    level["self-test", "level", 4096] = level["self-test", "level", 2048]
    check(
        "input-not-increasing",
        refusal(family_fit, level, "self-test", "level", random.Random(SEED)),
        "encoded input is not increasing for self-test level",
    )

    _, _, heap, rows = synthetic_family(
        "self-test", "process", LINEAR_HEAP_GROWTH, LINEAR_RSS_GROWTH, (1, 1, 1)
    )["self-test", "process", 4096]
    where = "in a synthetic process"
    check("process-read", cell_from_rows(rows, "process", 4096, where), (65536, heap))
    for name, mutant, family, expected in (
        (
            "process-with-two-peak-live-values",
            [*rows[:-1], (*rows[-1][:7], str(heap + 8))],
            "process",
            f"unstable peak live heap bytes {where}: {[heap, heap + 8]}",
        ),
        (
            "process-of-another-fixture",
            rows,
            "another",
            f"wrong fixture {where}",
        ),
        (
            "process-truncated",
            rows[:-1],
            "process",
            f"expected {SAMPLES} samples {where}, found {SAMPLES - 1}",
        ),
    ):
        check(name, refusal(cell_from_rows, mutant, family, 4096, where), expected)

    steeper = THRESHOLD + 1e-9
    for name, outcome, expected in (
        ("threshold-exponent", heap_rule(THRESHOLD, HEAP_BOUND_BYTES), "pass"),
        ("steeper-below-1-mib", heap_rule(steeper, HEAP_BOUND_BYTES - 1), "bounded"),
        ("steeper-of-1-mib", heap_rule(steeper, HEAP_BOUND_BYTES), "fail"),
        (
            "heap-growth-under-the-floor",
            floored_growth(2544 + HEAP_FLOOR_BYTES - 1, 2544, HEAP_FLOOR_BYTES),
            HEAP_FLOOR_BYTES,
        ),
        (
            "heap-growth-over-the-floor",
            floored_growth(2544 + HEAP_FLOOR_BYTES + 1, 2544, HEAP_FLOOR_BYTES),
            HEAP_FLOOR_BYTES + 1,
        ),
        ("rss-growth-under-the-floor", floored_growth(6003, 6000, RSS_FLOOR_KIB), 4),
        ("rss-growth-over-the-floor", floored_growth(6005, 6000, RSS_FLOOR_KIB), 5),
    ):
        check(name, outcome, expected)

    study = {}
    for profile in PROFILES:
        for family in FAMILIES:
            study.update(
                synthetic_family(
                    profile, family, LINEAR_HEAP_GROWTH, LINEAR_RSS_GROWTH, (1, 1, 1)
                )
            )
    cells = list(study.items())
    random.Random(SEED).shuffle(cells)
    lines = [SAMPLE_HEADER]
    for (profile, _, _), (_, peak, _, rows) in cells:
        lines.extend("\t".join((profile, *row, str(peak))) + "\n" for row in rows)
    last = cells[-1][0]
    check("samples-read-back", read_samples(lines) == study, True)

    def edited(index, value):
        fields = lines[-1].split("\t")
        fields[index] = value
        return [*lines[:-1], "\t".join(fields)]

    for name, mutant, expected in (
        (
            "samples-without-header",
            lines[1:],
            "samples do not begin with the header of this script",
        ),
        (
            "samples-truncated",
            lines[:-1],
            f"expected {SAMPLES} samples of {last}, found {SAMPLES - 1}",
        ),
        (
            "samples-malformed",
            [*lines[:-1], lines[-1][:-1]],
            f"malformed sample in line {len(lines)}",
        ),
        (
            "samples-of-unknown-cell",
            edited(1, "Unknown"),
            f"unknown cell {(last[0], 'Unknown', last[2])} in line {len(lines)}",
        ),
        (
            "samples-out-of-sequence",
            [*lines[:-1], lines[-2]],
            f"incomplete sample sequence of {last}",
        ),
        (
            "samples-of-two-sizes",
            edited(3, "1"),
            f"unstable encoded input size of {last}",
        ),
        (
            "samples-of-two-peak-live-values",
            edited(8, "1"),
            f"unstable peak live heap bytes of {last}: {[1, study[last][2]]}",
        ),
        (
            "samples-of-two-peaks",
            edited(9, "1\n"),
            f"unstable process RSS of {last}",
        ),
    ):
        check(name, refusal(read_samples, mutant), expected)

    if wrong:
        print(f"self-test: failed: {', '.join(wrong)}")
        raise SystemExit(1)
    print("self-test: ok")


def host_metadata():
    cpu_info = Path("/proc/cpuinfo").read_text()
    cpu_model = next(
        (
            line.split(":", 1)[1].strip()
            for line in cpu_info.splitlines()
            if line.startswith("model name")
        ),
        "unknown",
    )
    governor_path = Path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
    driver_path = Path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver")
    uname = platform.uname()._asdict()
    del uname["node"]
    return {
        "uname": uname,
        "cpu_model": cpu_model,
        "affinity": sorted(os.sched_getaffinity(0)),
        "governor": governor_path.read_text().strip()
        if governor_path.exists()
        else None,
        "scaling_driver": driver_path.read_text().strip()
        if driver_path.exists()
        else None,
    }


def main():
    global OUTPUT
    parser = argparse.ArgumentParser(description="Measure recursive matcher resources")
    parser.add_argument("--output", type=Path)
    parser.add_argument(
        "--experiment-id",
        type=int,
        help="experiment identifier for the manifest; null when not given",
    )
    parser.add_argument(
        "--note",
        action="append",
        default=[],
        help="text for the manifest's list of notes; repeatable",
    )
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument(
        "--replay",
        type=Path,
        metavar="SAMPLES",
        help="recompute fits.tsv from a samples.tsv into --output without measuring",
    )
    modes.add_argument(
        "--self-test",
        action="store_true",
        help="check the fit, the heap rule and the samples reader on synthetic cells",
    )
    args = parser.parse_args()
    study_options = args.experiment_id is not None or args.note
    if args.self_test:
        if study_options or args.output is not None:
            parser.error("--self-test takes no other option")
        self_test()
        return
    if args.replay is not None:
        if study_options:
            parser.error("--replay takes no other option than --output")
        if args.output is None:
            parser.error("--replay requires --output")
        replay(args.replay, args.output.resolve())
        return
    OUTPUT = (args.output or OUTPUT).resolve()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    tree = source_tree()
    source_hashes = matcher_source_hashes()
    binaries = {profile: build(profile) for profile in PROFILES}
    if matcher_source_hashes() != source_hashes:
        raise RuntimeError("matcher source changed while the resource binaries were built")
    if source_tree() != tree:
        raise RuntimeError("source tree changed while the resource binaries were built")
    (OUTPUT / "manifest.json").write_text(
        json.dumps(
            {
                "source_tree": tree,
                "matcher_source_sha256": source_hashes,
                "experiment_id": args.experiment_id,
                "notes": args.note,
                "host": host_metadata(),
                "seed": SEED,
                "families": FAMILIES,
                "depths": DEPTHS,
                "samples": SAMPLES,
                "warmups": 3,
                "bootstraps": BOOTSTRAPS,
                "threshold": THRESHOLD,
                "heap_floor_bytes": HEAP_FLOOR_BYTES,
                "heap_bound_bytes": HEAP_BOUND_BYTES,
                "rss_floor_kib": RSS_FLOOR_KIB,
                "binaries": {
                    profile: str(Path(binary).relative_to(Path(binary).parents[2]))
                    for profile, binary in binaries.items()
                },
                "binary_sha256": {
                    profile: sha256_file(Path(binary))
                    for profile, binary in binaries.items()
                },
            },
            indent=2,
        )
        + "\n"
    )

    cases = [
        (profile, family, depth)
        for profile in binaries
        for family in FAMILIES
        for depth in DEPTHS
    ]
    random.Random(SEED).shuffle(cases)
    groups = {}
    with (OUTPUT / "samples.tsv").open("w") as samples:
        samples.write(SAMPLE_HEADER)
        for index, (profile, family, depth) in enumerate(cases, 1):
            key = f"{profile}-{FAMILIES.index(family)}-{depth}"
            log = OUTPUT / f"{key}.log"
            peak_log = OUTPUT / f"{key}.rss"
            env = os.environ.copy()
            env["RHOLANG_RECURSIVE_CURSOR_FAMILY"] = family
            env["RHOLANG_RECURSIVE_CURSOR_DEPTH"] = str(depth)
            command = [
                "/usr/bin/time",
                "-f",
                "PEAK_RSS_KIB\t%M",
                "-o",
                str(peak_log),
                binaries[profile],
                "--ignored",
                "--exact",
                "recursive_family_cursor_resource_probe",
                "--nocapture",
                "--test-threads=1",
            ]
            run(command, log, env)
            rows = ROW.findall(log.read_text())
            size, peak_live = cell_from_rows(rows, family, depth, f"in {log}")
            peak_match = re.fullmatch(r"PEAK_RSS_KIB\t(\d+)\n?", peak_log.read_text())
            if peak_match is None:
                raise RuntimeError(f"missing process RSS in {peak_log}")
            peak = int(peak_match.group(1))
            groups[profile, family, depth] = (size, peak, peak_live, rows)
            for row in rows:
                samples.write("\t".join((profile, *row, str(peak))) + "\n")
            samples.flush()
            print(f"{index}/{len(cases)} {profile} {family} {depth}", flush=True)

    write_fits(groups, OUTPUT / "fits.tsv")
    if matcher_source_hashes() != source_hashes:
        raise RuntimeError("matcher source changed during the resource study")
    if source_tree() != tree:
        raise RuntimeError("source tree changed during the resource study")


if __name__ == "__main__":
    main()
