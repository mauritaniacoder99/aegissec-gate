# Application-owned integration

Enroll each connection on the trusted side. Pass a fixed `Profile` to
`mcp::Session` or the typed `Gate::invoke` call. Model IDs and tools metadata
are outside this contract. Keep the gate and receiver handle in an application
component inaccessible to the model. For shared authority place all adapters
behind the same `Mutex<Gate<R>>` in one owner process. Give OS principals separate
access to the agent transport and to the private state and operator endpoints.
Verify direct receiver access restrictions. The stdio demo uses the same local
account and only binds the fixture parent. The in-process mixed-path test enrolls
the child independently.

Supply the owner-reviewed bounded `Receiver::start` implementation to the gate
at startup. The gate owns start ordering. The receiver must return promptly and
perform only a bounded local start. For an asynchronous external transport,
acknowledge only the durably recorded local handoff and separately track remote
receipt and effect. Suspend a route if its contract or isolation can no longer
be verified. Recover with the same ledger and state plus an operator review of
unknowns. Use opaque host-issued request identifiers in real integrations.

The business pack contains read, restricted read, restricted note and reviewed
public publish. A restricted read raises the shared root label before the receiver
returns. A restricted destination accepts the note. A public destination cannot
accept the resulting root context. Fictional Toolbox [inventory mapping](../fixtures/toolbox-inventory.json):
`demo_read_v1 -> read`, `demo_note_v1 -> note`. No Toolbox process, database or
external configuration is involved. Deployment requires an owner-reviewed
argument projection and tests at the actual target boundary.

The release pack is host-only. `Gate::request_release` binds the single fixture
tuple to trusted provenance and an operator review and appends a marker. An
immutable artifact ID identifies the fixture artifact. A real verifier needs
identity, origin, target and freshness evidence from deployment-owned systems.
Bytes identified by a digest can still behave unsafely. The fixture performs
no artifact loading or deployment.

To add an action, extend the typed catalog enum and exact policy schema, assign
a reviewed cost and flow classification, and register a receiver projection.
The decision function already consumes rules generically. Write an eligible
arrival test and a withheld test for the same capability, then run mixed and
SDK tests if exported over MCP. Enroll the route only after reviewing the
receiver evidence and route inventory.

The tested partial MCP profile uses newline-delimited UTF-8 JSON-RPC, 8 KiB
frames, initialize/initialized, ping, tools/list and tools/call. SDK client
1.23.3 negotiated 2025-11-25. EOF closes stdio. The server processes messages
sequentially. Cancellation notifications grant no authority and have no ability
to stop a synchronous handoff already running. The external client owns its
timeout. A stalled local sink may also delay freeze, so timeouts cannot be
treated as acknowledgement. Other profiles, full protocol conformance and active
operator socket behavior under real isolation remain unverified.
[Lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)
· [Transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
· [Tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)
