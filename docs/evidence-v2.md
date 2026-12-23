# Review a local containment export

Keep the run directory and its case directories together. You need the export
and the receiver ledgers. The expected fixture is unnecessary for review.

```sh
target/release/aegissec-gate evidence verify RUN_DIRECTORY/freeze_survives_restart
target/release/aegissec-gate evidence render RUN_DIRECTORY NEW_OUTPUT_DIRECTORY
python3 scripts/verify_drill_export.py RUN_DIRECTORY
```

The Rust command checks one case. The independent Python reader checks a full
synthetic v2 run with no project fixture or gate state. Verification of a case
returns 3 when it finds missing or inconsistent evidence or an incomplete v2
journal, and 2 when it cannot parse or read required records. A legacy read can
verify the receiver ledger while reporting `legacy_incomplete` timeline
coverage. Preserve the sidecars so that a reviewer can identify the export format.

## Files and interpretation

- `events.jsonl` preserves the v1 guard sequence, verdicts and phases.
- `receiver.jsonl` is the separately synced receiver ledger. It records local
  arrivals. The export supplies no independent evidence of external effects.
- `containment.jsonl` contains gate-recorded freeze and release transitions.
- `timeline.jsonl` starts with run and case identifiers and a declared step
  count. Each attempt is synced before the action. An observation is synced only
  after its source returns. A final checkpoint records steps and actual spend.
- `summary.json` indexes cases and retains the expected-versus-observed matrix
  from the drill driver. The verifier checks the journal and receiver directly.

A step ordinal orders attempts and observations independently of timestamps.
The source is the guard, an original guard receipt, or the operator API and
fixture driver. An attempt without an observation is unconfirmed. A revision of
the receiver ledger, gate events, or journal should be investigated when the
files disagree. The v2 journal is unsigned and can establish consistency within
the supplied export. It cannot authenticate a writer or establish who ran it.
A coherent replacement of all files cannot be detected without an external
trust anchor.

An acknowledged freeze barrier blocks new handoffs for the frozen scope under
the local profile. Previously started work is separately listed. Scope B's note
arrives while scope A is frozen. The fixture reopens the durable store in the
same process and checks the recovered generation. Its reconnect simulates
re-enrolling an existing binding. The real operator socket and process-level
transport checks have separate profiles.

A duplicate attempt references the original admission and original guard
sequence. It creates no policy decision, write charge or receiver record. Review
references are opaque guard sequences. Journal snapshots retain scope state,
write totals, synthetic classification labels and review references. They omit
reviewer identity, raw authorization material, payloads and filesystem paths.
