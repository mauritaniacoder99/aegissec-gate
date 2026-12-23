# Private control summaries

Operate from a private clean deployment outside the coding session and outside
model context. The researcher writes a deliberately released preventive rule,
using [the blank template](../schemas/control-template.json). Review the rule and
a newly authored synthetic fixture independently. Keep raw reports wherever the
owner already protects them. Never give them to this tool. Import accepts exactly
one explicitly named regular `*.control.json` file with fixed fields.

```sh
aegissec-gate controls init /private/controls-queue
aegissec-gate controls import /private/controls-queue /private/reviewed.control.json
aegissec-gate controls approve /private/controls-queue DIGEST_FROM_IMPORT
aegissec-gate controls test /private/controls-queue
aegissec-gate controls deactivate /private/controls-queue DIGEST_FROM_IMPORT
```

The demo registry covers `ROOT_LABEL_LIMIT` using `restricted_then_public`.
The owner-controlled approve operation records activation separately from input
reviewer metadata, under the filesystem trust model. The private queue stores
the structured input, canonical digest, revision and activation status. Unknown
invariants stay inactive. Duplicate inputs produce the same digest. Revisions
require another explicit approval. Conflicts block activation of an ambiguous
pending revision. The approved pair tests denied restricted-to-public flow and
allowed public-to-public flow. Only fixture test selection changes.

Do not export the queue or its digests. Create separately reviewed public fixtures
from invented data. Never reproduce private lesson and reviewer references.
The test constructs an invented summary in a temporary location and checks
duplicate import, conflict, revision approval, test selection and deactivation.
