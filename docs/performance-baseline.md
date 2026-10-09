# Synthetic performance baseline

**Measured:** 2026-10-09, Linux x86_64, Rust 1.98.1, optimized release example. These are data-layer timings from this host, not packaged-app or UI latency claims.

## Reproduce

```sh
cargo run -p omarchy-owui-app-core --example performance_baseline --release
```

The example creates a fresh SQLite database under the system temporary directory, seeds 1,000 conversations × 8 messages, one 512-message Local Only branch, one 512-message Synced branch, and search markers in 100 conversations, then removes the database. It performs 20 samples per read/search/page/branch metric and 100 sequential streaming updates under each persistence policy. Percentiles use the nearest-rank definition. Startup/history-open samples reopen `AppCore` in the same process; filesystem/database caches are warm. The benchmark does not contact a provider or Open WebUI, read user data, exercise the Qt/QML renderer, or measure a cold packaged-process launch. Seed time is setup cost, not an interaction latency.

## Initial regression budgets and observed results

| Operation | Budget (p95) | Observed p50 | Observed p95 | Result |
|---|---:|---:|---:|---|
| Open app-core + load recent 200 | ≤10 ms | 1.718 ms | 2.013 ms | Pass |
| Full-history search, return up to 50 results | ≤10 ms | 0.540 ms | 0.744 ms | Pass |
| Load next 200 by exclusion | ≤10 ms | 0.696 ms | 0.933 ms | Pass |
| Load 512-message conversation branch | ≤10 ms | 0.588 ms | 0.854 ms | Pass |
| Local Only targeted streaming update, 512-message branch | ≤50 ms | 12.193 ms | 13.029 ms | Pass |
| Synced targeted update + outbox transaction, 512-message branch | ≤50 ms | 14.402 ms | 31.297 ms | Pass |

The full run seeded the synthetic database in 15,427.626 ms and measured 81.969 Local Only and 48.143 Synced streaming writes/second. The Synced loop also asserts the outbox remains Pending and each final message update reads back. Setup time is reported for reproducibility only. Budgets are initial regression thresholds for these fixed synthetic sizes; they are not release SLAs or cross-machine guarantees.

## Streaming behavior and durability

Streaming UI publications are coalesced to at most one update per 33 ms while output is arriving. Persistence is coalesced to a 50 ms cadence, with a mandatory flush on normal completion, cancellation, or a provider-stream error. Local-only Direct content writes update the message row and FTS index rather than rewriting the full conversation. Open WebUI assistant partial-content writes also use a targeted message-row update, preserving the message timestamp and conversation activity timestamp. Synced Direct partials update one message row, conversation activity timestamp, and outbox generation in a single transaction; conflict and deletion gates remain in force. Both Local Only and Synced write paths are represented in the synthetic budget table; the Open WebUI generation path is covered by targeted persistence tests and the same 50 ms handler cadence.

On abrupt process termination, the latest received-but-not-yet-flushed output can be lost: normally at most one 50 ms batching window, plus any in-progress synchronous database write. A database write failure is reported and is not covered by that loss bound. Graceful completion, cancellation, and provider-stream errors flush the latest partial content before recording terminal generation state. This baseline does not yet measure process-kill loss or end-to-end frame cadence; those remain separate hardening checks.
