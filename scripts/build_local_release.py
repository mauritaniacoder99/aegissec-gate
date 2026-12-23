"""Copy only the explicit locally built runtime files into a new output directory."""
import hashlib
import pathlib
import shutil
import sys

root = pathlib.Path(__file__).resolve().parents[1]
dest = (root / sys.argv[1]).resolve()
if root not in dest.parents:
    raise SystemExit("Release output must be inside the project")
dest.mkdir()
files = ["target/release/aegissec-gate", "LICENSE", "README.md",
         "docs/quickstart.md", "docs/runbook.md", "docs/evidence-v2.md", "evidence/dependencies.json"]
checksums = []
for relative in files:
    source = root / relative
    if not source.is_file() or source.is_symlink():
        raise SystemExit("Expected regular release input missing")
    target = dest / source.name
    shutil.copy2(source, target)
    checksums.append(f"{hashlib.sha256(target.read_bytes()).hexdigest()}  {target.name}")
(dest / "SHA256SUMS").write_text("\n".join(checksums) + "\n")
