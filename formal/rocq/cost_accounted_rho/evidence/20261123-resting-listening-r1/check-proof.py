import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import time

root = pathlib.Path(__file__).resolve().parents[5]
evidence = pathlib.Path(__file__).resolve().parent
cache = root / "target/scratch/resting-listening-proof"
cache.mkdir(parents=True, exist_ok=True)
temporary = cache / "tmp"
temporary.mkdir(exist_ok=True)
environment = dict(os.environ, TMPDIR=str(temporary))
sources = ["RestingCommObserver", "EpochBoundHistoryIndex", "RestingListeningQuery"]
hashes = {}
for module in sources:
    source = root / f"formal/rocq/cost_accounted_rho/theories/{module}.v"
    hashes[str(source.relative_to(root))] = hashlib.sha256(source.read_bytes()).hexdigest()
    shutil.copyfile(source, cache / source.name)
checks = []
commands = [(module, ["coqc", "-Q", str(cache), "CostAccountedRho", str(cache / f"{module}.v")])
            for module in sources]
commands.append(("kernel", ["coqchk", "-Q", str(cache), "CostAccountedRho",
                            "CostAccountedRho.RestingListeningQuery"]))
for label, command in commands:
    started = time.monotonic()
    log = evidence / f"{label}.log"
    with log.open("w") as output:
        result = subprocess.run(command, env=environment, stdout=output,
                                stderr=subprocess.STDOUT, timeout=60)
    check = {"name": label, "command": command, "exit_code": result.returncode,
             "seconds": time.monotonic() - started, "log": str(log.relative_to(root)),
             "log_sha256": hashlib.sha256(log.read_bytes()).hexdigest()}
    checks.append(check)
    if result.returncode:
        (evidence / "failed-proof.json").write_text(json.dumps(checks, indent=2) + "\n")
        print(json.dumps(check))
        raise SystemExit(result.returncode)
closed = (evidence / "RestingListeningQuery.log").read_text().count("Closed under the global context")
if closed != 6:
    raise SystemExit(f"Expected six closed declarations, found {closed}")
production = root / "casper/src/rust/api/block_api.rs"
receipt = {"source_sha256": hashes, "checks": checks, "closed_declarations": closed,
           "pre_edit_production_sha256": {str(production.relative_to(root)):
               hashlib.sha256(production.read_bytes()).hexdigest()},
           "resource_limit": {"memory_gib": 2, "swap_bytes": 0, "tmpdir": str(temporary)},
           "rust_tests": "pending_shared_batch"}
(evidence / "proof-before-rust.json").write_text(json.dumps(receipt, indent=2) + "\n")
print(json.dumps(receipt))
