import hashlib
import json
import pathlib
import shutil
import subprocess
import time

root = pathlib.Path(__file__).resolve().parents[5]
evidence = pathlib.Path(__file__).resolve().parent
source = root / "formal/rocq/cost_accounted_rho/theories/SettlementConversionRollback.v"
cache = root / "target/scratch/settlement-rollback-proof"
cache.mkdir(parents=True, exist_ok=True)
shutil.copyfile(source, cache / source.name)
checks = []
for name, command in [
    ("compile", ["coqc", "-Q", str(cache), "CostAccountedRho", str(cache / source.name)]),
    ("kernel", ["coqchk", "-Q", str(cache), "CostAccountedRho", "CostAccountedRho.SettlementConversionRollback"]),
]:
    started = time.monotonic()
    with (evidence / f"{name}.log").open("w") as output:
        process = subprocess.run(command, stdout=output, stderr=subprocess.STDOUT, timeout=60)
    checks.append({"name": name, "command": command, "exit_code": process.returncode,
                   "seconds": time.monotonic() - started})
    if process.returncode:
        print(json.dumps(checks[-1]))
        raise SystemExit(process.returncode)
assumptions = (evidence / "compile.log").read_text().count("Closed under the global context")
if assumptions != 10:
    raise SystemExit(f"Expected ten closed declarations, found {assumptions}")
receipt = {
    "source": str(source.relative_to(root)),
    "sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
    "closed_declarations": assumptions,
    "checks": checks,
    "rust_tests": "pending_shared_batch",
}
(evidence / "proof-receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
print(json.dumps(receipt))
