# managez-core

Shared types and rules used by the managez server and agent: the agent wire protocol, IDs, permissions, provider interfaces, and errors.

- `src/lib.rs` — public exports and version helpers
- `src/agent.rs` — WebSocket protocol messages, metrics, host and resource types
- `src/auth.rs` — SSO identity provider trait and types
- `src/error.rs` — shared error type
- `src/id.rs` — snowflake IDs
- `src/permissions.rs` — permissions, roles, and rule evaluation
- `src/provider.rs` — provider abstraction and capability types
