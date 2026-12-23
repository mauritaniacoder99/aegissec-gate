# Versioning

The experimental Rust package is 0.1.0. The policy and private control
formats use schema version 1. Formats can change before the
first stable release. A schema change requires a tested migration preserving
all accounting, classifications and unresolved handoffs. Unsupported migration
or policy change keeps the existing state offline pending operator action.

The synthetic logical-step journal is separately versioned as evidence v2. The
guard events and receiver ledger retain their v1 format and sequence. Legacy
exports remain readable. Their logical-step coverage is explicitly incomplete.
See [evidence review](evidence-v2.md).
