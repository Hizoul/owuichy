# ADR-0002: Normalize live Open WebUI search outputs into local sources

- **Status:** Accepted for the Milestone 0 adapter; version-scoped
- **Date:** 2026-10-03

## Context

The live Milestone 0 search request on Open WebUI 0.11.4 ran the built-in `search_web` function. The persisted assistant message had an empty `sources` array, while `message.output` contained a completed `function_call` and a matching `function_call_output`. The output held a text block containing a JSON array of search records with `title`, `link`, and `snippet`. Relying only on `message.sources` would silently discard valid results.

## Decision

For this observed protocol version, the Open WebUI adapter will:

1. Find `function_call` records named `search_web` and collect their `call_id` values.
2. Parse only matching `function_call_output` records, reading JSON from text blocks or string output.
3. Normalize records with a non-empty `url`/`link` into typed local `Source { title, url, snippet }` values and deduplicate by URL.
4. Never derive a source from model prose, an inline URL, or an uncorrelated tool output.
5. Persist normalized sources locally and serialize them on subsequent chat updates; verify with a remote readback.

## Consequences

- The tested 0.11.4 response is recoverable even though its `sources` array is empty.
- Protocol-specific parsing stays behind the Open WebUI adapter and is covered by a sanitized fixture from the live response shape.
- This is not a compatibility promise for other Open WebUI versions. Unknown shapes produce no fabricated sources and need a new fixture/adapter path before support is claimed.
- The prototype currently normalizes source metadata only; the production canonical model must represent citations/sources as content blocks and preserve any additional output metadata needed by the UI.

## Evidence

See `../hybrid-sync-spike.md` and `../openwebui-protocol.md` for the live request, final API/SQLite source counts, and fixture-tested importer behavior.
