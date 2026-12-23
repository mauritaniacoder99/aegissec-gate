# Contributing

Use synthetic examples. For security-sensitive reports, follow the
[security policy](SECURITY.md) before starting a public discussion.

For a behavior change, describe the expected decision, any state transition
and the receiver observation. Include a test that distinguishes the changed
behavior from the previous one. Explain how the change handles a restart if
it affects storage or ordering.

Run these checks from the repository root on Linux with Python 3.11 or newer,
Rust 1.99 or newer, rustfmt and Clippy.

```sh
cargo fmt --all -- --check
cargo test --locked --release
cargo clippy --locked --all-targets -- -D warnings
python3 scripts/test_qualification.py -v
```

For changes to the CLI, run the [drill](README.md#run-the-drill) and compare
its receiver entries with the [fixture](fixtures/corpus.json). For timing,
recovery or protocol changes, include the relevant [qualification](docs/qualification.md)
results and state which checks you could not run.

Keep diffs focused. Review the staged file list for generated evidence, local
paths and credentials. Use the existing English terminology for public
diagnostics and report labels.
