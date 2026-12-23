# Source distribution

The research preview is intended for review and local builds. Keep the
working tree free of private reports and raw run directories. Check the
license and ownership of contributions and dependencies before distribution.

## Review the tree

Run the [functional checks](qualification.md) and record the result of the
full local qualification separately. Inspect the exact staged diff and the
Git author identity. Check the visible source, history and CI logs before
making any repository public.

```sh
git diff --cached --check
git diff --cached --name-status
git diff --cached
python3 scripts/project_manifest.py
```

The manifest covers the expected source directories and root documents.
Compare it to the staged paths. It cannot detect secrets or establish
authorship. Keep any local inventory out of version control.

## Optional local runtime package

Build from a clean checkout with a populated Cargo cache. The inventory
command uses Cargo on PATH and filters to the native Linux x86-64 target.
Run from the project root with a fresh destination.

```sh
cargo build --release --locked --offline --bin aegissec-gate
python3 scripts/dependency_inventory.py > evidence/dependencies.json
python3 scripts/build_local_release.py target/local-release
(cd target/local-release && sha256sum -c SHA256SUMS)
```

The local package is for internal checks. Its source documentation refers
to files in the full repository. The metadata inventory covers the selected
dependency graph. It cannot certify the completeness of third-party notices,
the authenticity of an executable or compatibility with other targets.
