# Trust and scope

The platform owner enrolls connections and owns the receiver route. The policy
owner reviews the policy file. The incident operator controls the local state
directory and administrative entry points. The host owner supplies the filesystem,
process isolation and clock. The gate owns ordering and durable accounting. Model
identities, request strings, tool metadata and tool results have no authority.

Only registered calls through the local guard are covered. Direct receiver access,
other tool paths, provider connections, shared context outside the enrolled root,
and actions already started require separate controls. Same-user execution is a
demo. A privileged host operator can change state. No actor attribution is inferred.
