# managez-migration

Versioned SeaORM schema migrations for managez, from the initial schema through current machine, permissions, and networking changes.

- `src/lib.rs` — migration registry
- `src/m20261230_000001_initial.rs` … `src/m20261247_000001_resource_network.rs` — one migration per schema change
