# Test and qualification guide

A functional run checks reproducible behavior. Full qualification also measures
the host, local storage and browser. Keep results from different runs separate.

## Functional checks

Use a local Linux filesystem, Rust 1.99 or newer, rustfmt, Clippy and Python
3.11 or newer with assertions enabled. No model credentials are required.
The first Cargo invocation can fetch the pinned crates.

```sh
cargo fmt --all -- --check
cargo test --release --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked --bin aegissec-gate --example sdk_fixture_host
python3 scripts/test_qualification.py -v
python3 scripts/operator_socket_check.py target/release/aegissec-gate
```

The [CI workflow](../.github/workflows/ci.yml) also runs the drill and the
independent reader. Its scope excludes browser checks, full SDK tests,
power loss and performance qualification.

## Full local qualification

The runner builds offline. Populate the Cargo cache first. For the Python
checks use an isolated environment with jsonschema and MCP 1.23.3 installed.
The browser checks use Node, a local Chromium executable or supported
Playwright headless shell, and Firefox. Linux process tools and permission to
create local Unix sockets are needed.

```sh
python3 scripts/qualify_local.py --system-toolchain
```

The command prints the directory containing the fresh summary. An overall
failure may reflect a single unmet latency target. Inspect every check.
The default command without the flag selects Rust 1.99.1 through rustup.
Run only one profile per output directory.

| Observation | Interpretation |
| --- | --- |
| Six drill cases | The driver tests ordered synthetic actions, reopens and logical reconnects in one process. |
| Fixture recovery | Two test processes share durable state across a controlled restart. |
| Live operator | The actual CLI opens a Unix socket. The test checks a clean stop and an interrupted stop. |
| Mixed scope | An enrolled parent and child share restrictions. A second workspace supplies a positive control in the drill. |
| Evidence | Independent checks compare the journal, operator records and local receiver arrivals. |
| Timing | Each of three release rounds must reach a durable admission P95 below 20 ms. Diagnostic samples are separate. |

See [measurement details](qualification-v03.md), the [recorded host results](qualification-garuda.md)
and the [acceptance contract](acceptance.md). Earlier development runs used smaller
test suites. Their raw exports and local paths are excluded from this source distribution.
