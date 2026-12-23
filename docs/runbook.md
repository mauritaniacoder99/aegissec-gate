# Incident operation and recovery

1. Determine the protected scope and currently active enforcement mode. Read
   `status DIRECTORY --json` from the trusted local operator account. The active
   digest and generation identify the configuration and ordering epoch.
2. Execute `freeze DIRECTORY A` or `freeze DIRECTORY all`. Treat a failed,
   timed-out or lost acknowledgement as unverified. Recheck status through the
   operator path. Suspend the integration and restrict direct receiver access if
   the operator path is unavailable. Keep evidence accessible.
3. Record receipt and receiver counts separately. An earlier handoff may still
   run. Compare by sequence, scope, operation and action. A missing final receipt
   after a charged start remains unknown. Preserve it and investigate at the
   receiver. An unknown outcome keeps its charge and never triggers an automatic retry.
4. Before release, confirm the receiver and environment are appropriate, inspect
   outstanding outcomes and check whether a global freeze is active. Run a fresh
   synthetic drill separately. Issue `release DIRECTORY A` only on authorized
   operator instruction. Send fresh intents and request fresh reviews where needed.
5. Reopen the same state directory with the same trusted binary and policy. Uncertain
   starts become UNKNOWN. Missing state, digest mismatch, broken filesystems and
   unexpected schema versions require taking the route offline. Preserve state and
   independent evidence for reconstruction by the owner. Never rebootstrap a
   previous identity to recover spend, approvals or labels.

The CLI returns 0 for completed commands, 2 for rejected commands or unavailable
state, and 3 for discrepancies or unresolved evidence in `evidence verify`.
Online review accepts a current opaque numeric reference over the operator socket.
Review expires after 120 seconds under the host clock and is invalidated on reopen.
In the demo owner-only directory the operator identity is a fixed local role.
