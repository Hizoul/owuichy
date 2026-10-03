# ADR-0001: Gate implementation on the hybrid spike

- **Status:** Accepted as a project execution constraint (2026-10-03)
- **Context:** `PROJECT_GOAL.md` makes the exact hybrid direct-inference + Open WebUI persistence/round-trip + delegated Web Search flow mandatory before full sync architecture. The supplied workspace has no test server, endpoint credentials, source code, or Git history.
- **Decision:** Record Milestone 0 research as provisional; do not begin full synchronization engine or claim the mandatory spike passed. The official documented chat/tree formats inform protocol hypotheses only. Complete live testing using a disposable Open WebUI instance and direct provider before committing to a full sync write strategy.
- **Consequences:** Product architecture remains bounded by the specification, but exact REST/socket/auth/citation behavior is unresolved. A runnable implementation slice is deferred because it would assume unresolved prerequisites. No duplicate-conversation or lossy fallback is authorized.
- **Revisit when:** Test instance and provider access are available, or direct source-level protocol evidence enables a justified revised test plan (without skipping required live UI checks).
