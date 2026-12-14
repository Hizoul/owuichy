# ADR-0001: Gate implementation on the hybrid spike

- **Status:** Accepted as a project execution constraint (2026-10-03)
- **Context:** The original project brief required the exact hybrid direct-inference + Open WebUI persistence/round-trip + delegated Web Search flow before full sync architecture. The supplied workspace has no test server, endpoint credentials, source code, or Git history.
- **Decision:** Record Milestone 0 research as provisional; do not begin full synchronization engine or claim the mandatory spike passed. The official documented chat/tree formats inform protocol hypotheses only. Complete live testing using a disposable Open WebUI instance and direct provider before committing to a full sync write strategy.
- **Consequences:** Product architecture remains bounded by the specification, but exact REST/socket/auth/citation behavior is unresolved. A runnable implementation slice is deferred because it would assume unresolved prerequisites. No duplicate-conversation or lossy fallback is authorized.
- **Revisit when:** Test instance and provider access are available, or direct source-level protocol evidence enables a justified revised test plan (without skipping required live UI checks).

## Gate closeout (2026-10-03)
The required 14-step Milestone 0 flow was exercised on Open WebUI 0.11.4 with Ollama Cloud. Direct generation, chat REST persistence/readback, UI-originated continuation and local pull, direct continuation and re-upload, native `search_web` execution, source normalization, and final local/remote tree consistency are recorded in `../hybrid-sync-spike.md`. After the final mixed-route writes, the user refreshed the same official chat and confirmed the latest direct reply rendered. The gate is satisfied; full synchronization-engine work is now Milestone 2 and must still implement durable retries, conflict detection, and bidirectional metadata semantics. Source-card appearance was not separately reported and remains a Milestone 3 UI check.
