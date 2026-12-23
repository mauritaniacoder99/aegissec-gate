# What the experiment checks

## Functional expectations

- A registered receiver starts only after a successful reservation commit.
  For a held or denied attempt the receiver sees no new arrival and the gate
  charges no new spend.
- An acknowledged freeze prevents new in-scope handoffs until release.
  Previously started work may complete. The scoped exercise checks that
  another workspace can still act.
- Release preserves charges and classification. A stale review cannot
  authorize the next attempt after a freeze and release.
- Uncertain delivery retains its charge. Replay must not start a second
  delivery for the same recorded operation.
- The six [synthetic cases](../fixtures/corpus.json) specify expected verdicts,
  receiver sequences and final spend. Compare the exported records using the
  [independent reader](evidence-v2.md).

## Timing

Each non-diagnostic round must have a durable admission P95 below 20 ms.
Three complete rounds are required. A completed benchmark can miss the
target. See the [recorded outcome](qualification-garuda.md).

## Beyond the experiment

A deployment evaluation would need to test independent OS principals,
receiver access restrictions, cancellation semantics, storage exhaustion,
power loss and the intended application workload. External business effects
require separate application records.
