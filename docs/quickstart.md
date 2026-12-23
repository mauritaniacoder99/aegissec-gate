# Run a synthetic drill

Use Linux, Cargo, Rust 1.99 or newer and a local filesystem. Start in the
project root. The first build can fetch the dependencies recorded in Cargo.lock.
If the locked crates are already cached, add `--offline` to the Cargo commands.

```sh
cargo test --release --locked
cargo build --release --locked --bin aegissec-gate
bin=target/release/aegissec-gate
run="$(mktemp -d)/drill"
"$bin" drill "$run"
"$bin" evidence verify "$run/freeze_survives_restart"
python3 scripts/verify_drill_export.py "$run"
printf 'Report file %s/report.html\n' "$run"
```

The drill must create its own directory. Use Python 3.11 or newer with
assertions enabled for the independent reader. The six cases should total
39 steps and 13 arrivals. In the freeze case the arrivals are r1, n1 and r3.
A complete timeline has eight observations and no new in-scope handoff while
frozen. Inspect the [evidence guide](evidence-v2.md) before sharing any output.

## Try a scoped freeze

Use the same shell as above. These commands create an isolated synthetic state
and perform offline administration with no live server.

```sh
mkdir -p .local
state="$(mktemp -d .local/state-XXXXXXXX)/demo"
"$bin" init "$state"
"$bin" freeze "$state" A
"$bin" status "$state" --json
"$bin" release "$state" A
```

The status between freeze and release should show workspace A frozen.
Always use a fresh state directory for a new exercise. Never initialize a new
store over previous incident evidence.

## Exercise the Linux operator

```sh
python3 scripts/operator_socket_check.py target/release/aegissec-gate
```

The driver starts its own processes with private directories and short socket
paths. Check for both clean and interrupted runs. `serve --stdio` supports
concurrent control via the local socket. `serve --stdio-demo` requires the owner
to exit before offline administration. Use the [runbook](runbook.md) if an
acknowledgement is unavailable.

For MCP integration, review the [host contract](integration.md). For the
full local checks, see [qualification](qualification.md).
