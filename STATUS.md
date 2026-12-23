# Project status

**0.1.0 · Research preview · Local synthetic workloads**

The project tests how a single local owner can order policy decisions,
operator actions and receiver handoffs. Its current scope is a Rust library,
a Linux CLI, a limited MCP stdio adapter and reproducible drills.

The latest full local qualification returned **FAIL**. Of the 34 checks,
33 passed. Only the durable admission latency target was missed.

| Area | Evidence and limits |
| --- | --- |
| Scoped containment | The local operator checks passed for a clean stop and an interruption. Independent OS identities and machine power loss remain untested. |
| Decisions and receipts | Six cases reconcile guard records with a separate receiver ledger. The evidence is unsigned. |
| Protocol | The pinned MCP SDK exercises a subset of stdio operations. Full protocol conformance remains unverified. |
| Browser | The full rerun passed Chromium keyboard and layout checks at 1280 and 375 pixels. Firefox checks covered screenshots only. |
| Timing | Durable admission P95 ranged from 45.235 to 49.578 ms. Each of the three rounds had to stay below 20 ms. |
| Deployment | Isolation, restricted direct receiver access and external effects require independent evidence at the intended deployment. |

The [host results](docs/qualification-garuda.md) keep the two full runs and
the targeted recheck separate. The [functional CI workflow](.github/workflows/ci.yml)
checks a subset of the local behavior.
Its result cannot certify the timing target or a deployment.

## Engineering priorities

1. Measure candidate storage designs under the same workload. Preserve
   reservation-before-start ordering, charges for unknown outcomes and freeze
   persistence before accepting an optimization.
2. Define recovery and retention when the state or control history reaches capacity.
3. Test isolation with independent OS accounts and a controlled receiver
   before evaluating a deployment on real workloads.

Policy activation, state migrations and external enforcement are outside this
version. The private controls workflow selects regression tests only. See
[versioning](docs/versioning.md) and [privacy](docs/privacy.md).
