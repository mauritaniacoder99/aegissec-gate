"""Print deterministic project source/evidence checksums from explicit directories."""
import hashlib
import pathlib

ROOT = pathlib.Path(__file__).resolve().parents[1]
ROOT_FILES = {
    ".gitignore", "Cargo.toml", "Cargo.lock", "README.md", "STATUS.md",
    "LICENSE", "CONTRIBUTING.md", "SECURITY.md", "evidence/README.md",
}
DIRECTORIES = {
    ".github/workflows": {".yml"},
    "docs": {".md"},
    "examples": {".rs"},
    "fixtures": {".json"},
    "schemas": {".json"},
    "scripts": {".py", ".mjs"},
    "src": {".rs"},
    "tests": {".rs"},
}
files = [ROOT / name for name in ROOT_FILES]
for directory, suffixes in DIRECTORIES.items():
    files.extend(path for path in (ROOT / directory).iterdir() if path.suffix in suffixes)
for path in sorted(files):
    if path.is_symlink() or not path.is_file():
        raise SystemExit("Manifest requires regular project files")
    print(hashlib.sha256(path.read_bytes()).hexdigest(), path.relative_to(ROOT).as_posix(), sep="  ")
