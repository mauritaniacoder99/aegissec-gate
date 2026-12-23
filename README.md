# AegisSec Gate

**A Rust research prototype for authorizing AI tool calls and testing scoped freezes.**

When an operator freezes workspace A, which requests still reach the receiver?
AegisSec Gate records the policy decision and the receiver's arrival separately.
The bundled drill lets you compare them across a freeze, a state reopen and a release.

[Run the drill](#run-the-drill) · [Trust model](docs/threat-model.md) · [Test results](docs/qualification-garuda.md) · [Security policy](SECURITY.md)

## Run the drill

Use a Linux host with Rust 1.99 or newer, Cargo and a local filesystem.
Run from the repository root. The first build may download locked dependencies.
The drill uses synthetic inputs and requires no model, API key or external service.

```sh
cargo build --release --locked --bin aegissec-gate
run="$(mktemp -d)/drill"
target/release/aegissec-gate drill "$run"
target/release/aegissec-gate evidence verify "$run/freeze_survives_restart"
printf 'Open the local report at %s/report.html\n' "$run"
```

The expected first line is `Synthetic drill | 6 passing traces`.
Open the HTML report locally or use the [independent Python reader](docs/evidence-v2.md)
to check the exported records without loading the gate's state.

## Follow one freeze

The [fixture](fixtures/corpus.json) starts with two independent workspaces.
The first workspace has a parent and a delegated connection.

| Step | Operation | Expected observation |
| --- | --- | --- |
| 1 | A reads `r1` | Receiver records `r1` |
| 2 | Operator freezes A | Generation advances to 1 |
| 3 | A's delegated connection reads `r2` | Gate denies the request |
| 4 | B writes `n1` | Receiver records `n1` |
| 5 | Driver reopens the store in the same process | Generation remains 1 |
| 6 | A writes `n2` | Gate denies the request |
| 7 | Operator releases A | Generation advances to 2 |
| 8 | A's delegated connection reads `r3` | Receiver records `r3` |

The receiver should record **r1, n1, r3**, in order. The freeze applies to
new handoffs. Work already in progress may finish. The separate
[operator tests](docs/qualification.md) cover clean and interrupted process
restarts with a real Linux socket.

## How it works

- The host assigns each connection a profile. A typed Rust API and a limited
  Model Context Protocol (MCP) stdio adapter accept registered actions.
- The gate checks classification, shared quotas, approval state, duplicate
  operations and active freezes. One owner orders local starts and operator changes.
- For an admission, the gate commits a reservation, calls the local receiver
  and records the outcome. A delivery with an unknown outcome stays charged.
  The gate does not retry it automatically.

The demonstration runs under one OS account. It covers enrolled routes only.
The host must separately isolate the receiver and protect operator access.
At the [state capacity limit](docs/architecture.md), a new freeze can fail
to commit. Check the acknowledgement before relying on it.
The unsigned ledger establishes local arrival within the experiment. It cannot
authenticate its author or demonstrate an external business effect.

## What the tests establish

The [clean Garuda Linux run](docs/qualification-garuda.md) passed **33 of 34
checks**. All 24 Rust integration tests, six synthetic cases and Chromium
keyboard checks at both widths passed. The full qualification **failed**
because durable admission exceeded the latency target in every round.

| Durable admission P95 | Round 1 | Round 2 | Round 3 | Target per round |
| --- | ---: | ---: | ---: | ---: |
| Single client, local disk | 45.235 ms | 46.894 ms | 49.578 ms | < 20 ms |

These results describe one host and workload. Production isolation and
power-loss recovery remain unverified. See [current status](STATUS.md).

## Explore the implementation

| Question | Where to look |
| --- | --- |
| How does the owner order a freeze and a handoff? | [Design](docs/architecture.md) · [Gate](src/lib.rs) · [Concurrency tests](tests/core.rs) |
| How are tool calls bound to a profile? | [Host integration](docs/integration.md) · [MCP adapter](src/mcp.rs) |
| How can I check a report? | [Evidence format](docs/evidence-v2.md) · [Independent reader](scripts/verify_drill_export.py) |
| How can I repeat the measurements? | [Qualification](docs/qualification.md) · [Timing method](docs/qualification-v03.md) |
| How do I run the operator commands? | [Quick start](docs/quickstart.md) · [Runbook](docs/runbook.md) |
| How are private lessons used for regression tests? | [Control summaries](docs/control-import.md) · [Privacy](docs/privacy.md) |

Research project by **AegisSec Research** · [Apache-2.0](LICENSE) · [Contributing](CONTRIBUTING.md)
