# Architecture decisions

## Durable snapshot and exclusive owner

The stable Rust file lock selects one local owner. Within an owner, exclusive
mutation serializes admission and operator changes. The example tree keeps
separate gate and receiver files. Store commit writes a bounded JSON snapshot
to a sibling scratch file, syncs it, atomically renames it and syncs the
directory. There is no memory-only fallback. A named bootstrap creates a new
directory and cannot replace one that exists. Opening fails on missing state,
incompatible schema or a different configured policy digest.

Keep state on a local filesystem where directory fsync, same-directory atomic
rename and exclusive file locks work as intended. Multi-host, network filesystems
and power-loss testing are unqualified. The state snapshot has an 8 MiB limit.
The gate allows up to 8,192 events and 8,192 control changes. The byte limit
can be reached first. There is no automatic compaction or storage reserved for
emergency actions. A freeze can fail to commit at capacity. Treat a missing
acknowledgement as unconfirmed and follow the [runbook](runbook.md).

## Handoff sequence

The owner evaluates the bound request, commits spend, classification,
consumed review and the start record, then starts the local receiver and
persists the outcome. There is no queue between reservation and receiver.
The successful freeze commit follows or precedes the start under the same lock.
It is not a cancellation contract. Crash after reservation but before receipt
leaves a charged uncertainty window. Delivery status and evidence distinguish it.

## Revision and rollback

The active compiled policy is pinned by SHA-256 of its canonical typed JSON.
CLI validates proposals and compares them offline. Runtime policy activation and
in-place migrations are not shipped. Unsupported formats fail closed. To roll
back an application binary, test the older binary against an isolated copy of
synthetic current state with identical policy semantics and format. Stop the
owner, reopen the actual current state with the verified binary and validate
its digest. Never restore an older snapshot over spending or reviews. If the
older binary rejects the current state, keep the affected route unavailable.

## Separation

Administrative calls are Rust host calls or Linux operator socket requests. The
agent-side server exposes only fixture tools. The accepted frame size bounds
buffering. Independent queue management, hard disk I/O deadlines, cross-process
shared adapters are future qualification items.

The host-only incident API records an alert-only event or latches a workspace
pause under the same durable barrier. Clearing ordinary containment leaves a
latched incident active. Only the separate trusted incident operation clears it.
There is no agent-side incident endpoint.

## Synthetic timeline journal

The drill driver creates a separate append-only journal for each case and syncs
an attempt before calling the guard or operator. It records observations only
after the call returns. A store reopen preserves the journal's file handle and
ordinal independently of gate recovery. The receiver and containment files are
cross-checked against journal observations. The journal does not change
authorization, guard event ordering or admission timing.
