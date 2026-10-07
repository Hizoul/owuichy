# Project Target

Build a production-quality, native Linux AI chat client optimized for Omarchy/Hyprland.

The application should combine:

- fast native direct LLM inference
- local-first conversation storage
- optional Open WebUI synchronization
- access to Open WebUI capabilities when explicitly needed
- thin Omarchy shell integration

The application should feel like a native Linux equivalent of Conduit, but with a stronger architecture built around Rust, local-first storage, direct inference, and optional Open WebUI integration.

The defining principle is:

**Direct by default. Open WebUI when capabilities are needed. Everything can stay synchronized.**

Hermes Desktop is the development agent/environment used to build this project. Hermes itself is not an architectural dependency.

**Approved initial-release clarification (2026-10-06):** the routing philosophy below describes explicit Direct/Hybrid behavior, not an unconditional setup default. With Open WebUI configured, new chats default to Open WebUI inference, Synced policy and Search when available; without it, Direct and Local Only. Direct remains independently selectable, inference and sync remain orthogonal, and a Search turn does not permanently change an explicitly Direct conversation. The approved decisions and ordered release gates in `ROADMAP.md` also require lossless separate reasoning, recoverable incoming-deletion trash, keyboard-first controls and incremental history browsing. Native folder/pin/tag management is deferred; preserving their existing remote metadata is not.

---

# 1. Hard Technical Constraints

The codebase should be overwhelmingly Rust.

Preferred stack:

- Rust for application/core logic
- Qt 6 / Qt Quick
- QML for declarative presentation
- cxx-qt or another mature Rust↔Qt integration mechanism
- Tokio
- reqwest/hyper or equivalent mature Rust networking
- SQLite
- SQLx or rusqlite
- serde
- D-Bus or Unix sockets for Omarchy IPC
- Linux Secret Service/libsecret-compatible credential storage

C++ may be used only where Qt integration or another native dependency genuinely requires it.

Do NOT introduce:

- Python
- Ruby
- JavaScript
- TypeScript
- Node.js
- Electron
- Flutter
- Dart
- browser-based application UI
- webviews as the primary application interface
- localhost web applications masquerading as native applications

Do not introduce interpreted/runtime-heavy technologies merely because they simplify prototyping.

Prefer native Rust libraries.

---

# 2. Do Not Copy Hermes Desktop's Architecture

Hermes Desktop is the agent/environment building this project.

It is NOT the architecture to copy.

Do not reproduce its Electron/web frontend architecture.

Hermes may later be supported as an optional inference/backend adapter, but this project must remain an independent native Rust/Qt Linux application.

The fact that Hermes uses a technology is not justification for adding that technology here.

---

# 3. Product Model

There are three user-facing setup modes.

## Direct Only

The application talks directly to configured LLM APIs.

Open WebUI is not required.

Example:

Native App
    |
    v
OpenAI-compatible API
    |
    v
Ollama / Ollama Cloud / vLLM / llama.cpp / other provider

The application owns:

- inference
- streaming
- local conversation history
- model selection
- local search
- conversation metadata
- attachments where supported by the provider

Chats live locally in SQLite.

Direct Only must work without any Open WebUI instance.

A fully offline configuration using a local inference server must be possible.

---

## Hybrid

Hybrid is the preferred/default advanced mode.

Normal inference goes directly to the selected LLM provider.

Conversation history synchronizes with Open WebUI.

Example:

                  LLM Provider
                       ^
                       |
                    inference
                       |
                 Native App
                       |
                       | sync
                       v
                  Open WebUI

Normal turns should NOT travel through Open WebUI unnecessarily.

Open WebUI acts as:

- synchronization target
- remote conversation history
- multi-device interoperability
- metadata/workspace backend
- optional capability execution backend

If Open WebUI becomes unavailable:

- direct inference continues
- chats continue working
- changes persist locally
- synchronization becomes pending
- synchronization resumes later

Hybrid must therefore remain useful during an Open WebUI outage.

---

## Open WebUI

Open WebUI handles inference and persistence.

Example:

Native App
    |
    v
Open WebUI
    |
    v
Configured provider/model

This mode provides behavior closest to the official Open WebUI frontend.

Open WebUI may perform:

- inference
- model routing
- filters
- tools
- pipelines
- RAG
- web search
- functions
- other server-side orchestration

---

# 4. Internal Model: Mode Is Not a Monolith

Do NOT implement the three user-facing modes as three unrelated application architectures.

Internally, separate:

## Inference policy

Direct preferred
OR
Open WebUI only

from:

## Synchronization policy

Open WebUI sync enabled
OR
Open WebUI sync disabled

Therefore:

Direct Only =
    Direct preferred
    Sync OFF

Hybrid =
    Direct preferred
    Sync ON

Open WebUI =
    Open WebUI inference
    Sync ON

This separation is fundamental.

---

# 5. Inference and Synchronization Are Orthogonal

Never assume:

"Because a conversation synchronizes with Open WebUI, inference must go through Open WebUI."

Never assume:

"Because inference happened directly against an LLM provider, the conversation cannot exist in Open WebUI."

A conversation has:

- an inference route
- a persistence policy
- zero or more synchronization targets

These concepts are independent.

---

# 6. Direct-by-Default Routing

In Hybrid mode, ordinary turns should use direct inference.

Example:

User
 |
 v
Native App
 |
 +-------> Direct LLM API
 |
 +-------> Local SQLite
 |
 +-------> Open WebUI synchronization

Open WebUI should not sit in the latency-sensitive inference path unless its capabilities are required.

---

# 7. Open WebUI Capability Routing

The application is NOT an agent/tool runtime.

Do NOT locally reimplement Open WebUI capabilities.

Specifically, do not build local implementations of:

- web search
- RAG
- Open WebUI knowledge
- Open WebUI skills
- MCP execution
- Open WebUI memory
- code execution
- server-side tools
- pipelines
- filters
- other Open WebUI orchestration

When a user requests a capability owned by Open WebUI, route that turn through Open WebUI.

Conceptually:

Normal turn
    |
    v
Direct Provider

Capability turn
    |
    v
Open WebUI
    |
    +--> search/tools/etc.
    |
    v
Configured LLM

After either path, normalize the resulting conversation into the same canonical local representation.

---

# 8. Initial Capability Scope: Web Search Only

For the initial release, Web Search is the ONLY Open WebUI capability requiring dedicated client UI.

Do not expand scope into implementing UI for every Open WebUI capability.

The composer should eventually resemble:

+-------------------------------------------+
| Ask anything...                           |
|                                           |
|  +      Search                 Model  v   |
+-------------------------------------------+

In Hybrid mode:

Search OFF:
    route directly to LLM provider

Search ON:
    route this turn through Open WebUI
    with Web Search enabled

The client itself does not perform web search.

It delegates search entirely to Open WebUI.

Open WebUI remains responsible for:

- search provider configuration
- search execution
- page retrieval
- search-related tools
- search orchestration
- passing results to the model
- citations/sources where available

The native application only:

- requests Web Search for the turn
- renders status appropriately
- renders returned sources/citations
- stores the resulting conversation
- synchronizes normally

This boundary is intentional.

---

# 9. Do Not Create a Local Tool Runtime

Direct inference does NOT mean implementing an agent framework.

Direct mode should support:

- normal chat
- streaming
- multimodal requests where provider supports them
- reasoning output
- structured output where useful
- provider-generated metadata
- provider-side capabilities

But the application should NOT become responsible for executing arbitrary model tool calls.

If an OpenAI-compatible provider returns tool/reasoning events, preserve and render them where useful.

Do not automatically execute arbitrary tools locally.

This distinction matters:

Supporting protocol-level tool events is acceptable.

Building a local tool ecosystem is out of scope.

---

# 10. Per-Turn Routing

Routing must be possible per turn.

A Hybrid conversation may look like:

Turn 1:
    direct -> qwen

Turn 2:
    direct -> qwen

Turn 3:
    Web Search enabled
    -> Open WebUI -> qwen + web search

Turn 4:
    direct -> qwen again

Using an Open WebUI capability for one turn must not permanently change the conversation to Open WebUI inference.

Represent routing explicitly.

Conceptually:

enum InferenceRoute {
    Direct(ProviderId),
    OpenWebUi(OpenWebUiInstanceId),
}

and independently:

struct SyncPolicy {
    targets: Vec<SyncTarget>,
}

Do not bury routing behavior inside HTTP client code.

---

# 11. Future Capability Extension

Design routing so additional Open WebUI capabilities can later be exposed without architectural changes.

Possible future UI:

+ Add
  |
  +-- File
  +-- Web Search
  +-- Knowledge
  +-- Open WebUI Tools

However:

ONLY Web Search is required initially.

Do not implement the others unless required for core compatibility or explicitly added to scope later.

Avoid feature creep.

---

# 12. Provider Architecture

Inference must use a provider abstraction.

Conceptually:

trait InferenceProvider {
    async fn models(...);
    async fn capabilities(...);
    async fn complete(...);
    async fn stream(...);
}

Initial providers:

OpenAiCompatibleProvider
OpenWebUiProvider

Potential future providers:

OllamaNativeProvider
OpenAiResponsesProvider
AnthropicProvider
HermesProvider

Do not write unnecessary provider-specific integrations.

If Ollama Cloud, vLLM, llama.cpp, or another service exposes a sufficiently compatible OpenAI API, use OpenAiCompatibleProvider.

---

# 13. Provider Capabilities

Do not assume all OpenAI-compatible endpoints behave identically.

Represent capabilities explicitly.

Example:

ProviderCapabilities {
    streaming
    vision
    files
    reasoning
    structured_output
    tool_events
    model_discovery
    image_generation
    audio_input
    audio_output
}

Gracefully expose only supported features.

Do not scatter provider-name checks throughout the application.

---

# 14. Canonical Conversation Model

Do NOT use:

- Open WebUI JSON
- OpenAI message JSON
- Ollama structures
- QML objects

as the application's canonical representation.

Create an independent Rust conversation model.

Conceptually:

Conversation
    id
    title
    created_at
    updated_at
    folder
    tags
    provider
    model
    sync_policy
    sync_state
    remote_mappings
    messages

Message
    id
    parent_id
    role
    timestamp
    provider
    model
    content_blocks
    metadata
    remote_mappings

ContentBlock may represent:

- text
- reasoning
- image
- file
- citation
- source
- tool call
- tool result
- generated artifact
- status
- error

Build adapters:

Canonical Conversation
        |
        +--> OpenAI-compatible format
        |
        +--> Open WebUI format
        |
        +--> SQLite
        |
        +--> future Hermes format

Protocol representations belong in protocol/provider crates.

---

# 15. Conversation Trees

Preserve conversation branching.

Messages should support parent relationships.

Do not permanently flatten Open WebUI conversations.

This is required for:

- regeneration
- edit-and-resubmit
- alternate responses
- Open WebUI interoperability

The first UI may show only the active branch, but the data model must preserve the complete tree.

---

# 16. Local-First Architecture

SQLite is the application's primary runtime persistence layer.

The UI should primarily observe local application state.

Conceptually:

QML
 |
 v
App Core
 |
 v
Local Repository
 |
 v
SQLite

Separately:

Open WebUI
 ^
 |
Sync Engine
 |
 v
Local Repository

and:

LLM Provider
 ^
 |
Inference Engine
 |
 v
App Core

Network latency must not directly control ordinary UI responsiveness.

Startup should show cached state before waiting for remote services.

---

# 17. Hybrid Turn Lifecycle

Normal Hybrid turn:

1. User submits message.
2. Persist user message locally.
3. Select direct provider.
4. Construct request from canonical conversation.
5. Send directly to provider.
6. Stream response.
7. Incrementally persist assistant response.
8. Finalize local message.
9. Queue Open WebUI synchronization.
10. Synchronize conversation.
11. Record remote IDs/revisions.

Open WebUI synchronization must not block inference.

---

# 18. Hybrid Web Search Turn Lifecycle

Hybrid turn with Web Search enabled:

1. User enables Search.
2. User submits message.
3. Persist message locally.
4. Routing policy detects Open WebUI capability requirement.
5. Route turn through Open WebUI.
6. Request Web Search using Open WebUI's supported mechanism.
7. Open WebUI performs search/orchestration/inference.
8. Stream response into native application.
9. Normalize citations/sources into canonical content blocks.
10. Persist result locally.
11. Reconcile Open WebUI remote IDs.
12. Continue synchronization normally.

The following ordinary turn should return to direct inference unless Search is enabled again.

---

# 19. Durable Synchronization

Hybrid synchronization must be durable.

Create a persistent synchronization queue.

Example fields:

id
backend
object_type
object_id
operation
created_at
attempt_count
next_attempt_at
last_error
state

Use appropriate retry/backoff behavior.

Expose simple user-facing states:

Synced
Syncing
Pending
Conflict
Error

Transient connectivity problems should normally remain unobtrusive.

---

# 20. Bidirectional Synchronization

Hybrid does not mean "upload conversations occasionally."

Synchronization must eventually support both directions.

Open WebUI -> Native:

- new conversations
- messages
- renames
- deletions
- folders
- pins
- tags
- compatible metadata

Native -> Open WebUI:

- conversations
- messages
- externally generated assistant responses
- titles
- supported metadata

Avoid destructive blind last-write-wins behavior.

Explicitly design conflict handling.

---

# 21. Remote Identity

Local IDs must never depend on backend IDs.

Example:

Local conversation:
    019...

Remote mappings:
    openwebui.home = abc...
    openwebui.work = xyz...

Messages require equivalent mappings.

Design the database so multiple Open WebUI instances could eventually be supported even if the first UI exposes only one.

---

# 22. Privacy / Sync Policy

A conversation may independently be:

Synced
Local Only
Temporary

Synced:
    persists locally and synchronizes

Local Only:
    persists locally
    never uploads to Open WebUI

Temporary:
    follows temporary-session semantics
    never synchronizes

Never silently upload Local Only conversations.

This terminology is intentionally separate from Direct Only.

"Direct" describes inference.

"Local Only" describes persistence/synchronization.

---

# 23. Open WebUI Protocol

Treat Open WebUI as its own application protocol.

Do not reduce Open WebUI integration to `/chat/completions`.

Study:

- REST APIs
- WebSocket/event behavior
- authentication
- chat creation
- chat updates
- message IDs
- message trees
- completion lifecycle
- model discovery
- server capabilities
- search invocation
- citations
- synchronization semantics
- version differences

Create typed Rust representations where behavior is understood.

Keep compatibility/version hacks inside the Open WebUI protocol crate.

Higher layers should operate on capabilities rather than Open WebUI version strings.

---

# 24. Conduit

Use Conduit as a behavioral reference.

Study it for:

- Open WebUI interoperability
- synchronization behavior
- chat UX
- feature coverage
- edge cases
- offline behavior

Do NOT port its Flutter/Dart architecture.

Maintain:

docs/conduit-feature-parity.md

Track:

- feature
- relevance
- Direct support
- Hybrid support
- Open WebUI support
- API/protocol involved
- implementation state
- intentional differences
- tests
- known edge cases

---

# 25. UI

Build a polished keyboard-first Qt Quick interface.

Primary layout:

- conversation sidebar
- central chat
- optional context/details panel
- composer
- model selector
- Search toggle
- attachments
- sync/server status
- command palette

Prioritize:

- extremely fast startup
- smooth long conversations
- efficient token streaming
- keyboard navigation
- Wayland
- HiDPI
- dark/light themes
- Omarchy-compatible appearance

The application should feel like a native Linux application, not a website in a window.

---

# 26. Search UX

Search should be easy to understand without exposing architecture.

Do not require the user to manually select "Open WebUI inference" merely to search.

In Hybrid mode:

Search OFF:
    direct inference

Search ON:
    automatically route through Open WebUI

Optionally expose detailed routing information through a tooltip/status indicator.

Example:

Search
"Uses Open WebUI for this message"

Do not clutter the primary UI with protocol terminology.

---

# 27. Omarchy Integration

The primary application remains a normal native Linux application.

Create a separate thin Omarchy shell plugin.

Potential functions:

- bar button
- show/hide application
- quick chat
- recent chats
- current model
- sync state
- running/generating indicator

Use clean IPC.

Prefer D-Bus if suitable.

Do NOT put:

- SQLite
- authentication
- provider networking
- Open WebUI networking
- synchronization
- inference
- search
- credentials

inside the Omarchy shell plugin.

The shell integration should remain disposable and small.

---

# 28. Security

Use Linux Secret Service/libsecret-compatible storage for credentials where possible.

Never store API keys in ordinary plaintext configuration or SQLite.

Treat all remote/model content as untrusted:

- Markdown
- HTML
- URLs
- citations
- filenames
- tool output
- generated text

Do not execute model output.

Do not turn Markdown rendering into arbitrary code execution.

---

# 29. Performance

Performance is a first-class requirement.

Avoid:

- blocking network calls on UI thread
- blocking SQLite work on UI thread
- unnecessary serialization
- rebuilding entire QML models per token
- excessive allocation during streaming
- loading entire databases unnecessarily
- polling where event-driven mechanisms work

Large conversations containing thousands of messages should remain usable.

Streaming at high token rates should remain smooth.

Startup should immediately display cached state.

Measure important paths rather than guessing.

---

# 30. Proposed Workspace

Target approximately:

crates/
    app-core/
    conversation-model/
    inference/
    provider-openai/
    provider-openwebui/
    openwebui-protocol/
    sync-engine/
    storage/
    secret-storage/
    platform-linux/
    ipc/
    hermes-client/

app/
    qml/
    src/

omarchy-plugin/

Keep dependency direction clean.

QML contains presentation.

Provider crates contain provider protocols.

Open WebUI protocol contains Open WebUI-specific behavior.

Sync engine contains synchronization.

App core orchestrates them.

---

# 31. Milestone 0 — Research and Critical Hybrid Spike

Before building substantial architecture, investigate:

- current Conduit behavior
- current Open WebUI APIs
- Open WebUI WebSocket behavior
- Open WebUI conversation representation
- message tree semantics
- chat creation/update
- externally generated messages
- Open WebUI Web Search invocation
- citation/source representation
- OpenAI-compatible streaming
- Ollama/OpenAI compatibility
- Rust↔Qt options
- Omarchy plugin architecture
- Linux secret storage

Produce:

docs/architecture.md
docs/openwebui-protocol.md
docs/conduit-feature-parity.md
docs/omarchy-integration.md
docs/hybrid-sync-spike.md
docs/decisions/

## Mandatory Hybrid Spike

Before implementing the full synchronization engine, prove this exact flow:

1. Connect directly to an OpenAI-compatible provider.
2. Generate a conversation without Open WebUI participating.
3. Persist that conversation into Open WebUI.
4. Open the official Open WebUI frontend.
5. Verify the conversation appears correctly.
6. Continue the conversation from Open WebUI.
7. Synchronize those changes back into the prototype.
8. Continue the conversation directly against the provider.
9. Synchronize it back into Open WebUI again.

Then prove:

10. From the native prototype, submit a turn through Open WebUI with Web Search enabled.
11. Receive the response and sources/citations.
12. Normalize them into the local conversation representation.
13. Send the next ordinary turn directly to the provider.
14. Verify the resulting mixed-route conversation remains valid in both clients.

This spike validates the central architecture.

If Open WebUI imposes constraints that prevent this exact implementation, investigate and document them before changing the architecture.

Do not quietly work around the problem with duplicate conversations or lossy synchronization.

---

# 32. Milestone 1 — Direct Client

Deliver a runnable native application containing:

- Rust workspace
- Qt/QML UI
- SQLite
- secret storage
- OpenAI-compatible provider
- provider configuration
- model discovery
- conversation list
- streaming chat
- local history

No Open WebUI should be required.

---

# 33. Milestone 2 — Hybrid Synchronization

Implement:

- Open WebUI authentication
- capability discovery
- import conversations
- upload locally generated conversations
- explicit ID mappings
- durable sync queue
- reconnect
- bidirectional synchronization foundations
- conflict detection

At completion, ordinary Hybrid chat must work end-to-end.

---

# 34. Milestone 3 — Web Search Routing

Implement ONLY the first Open WebUI capability integration:

Web Search.

Deliver:

- Search composer toggle
- automatic per-turn Open WebUI routing
- search-enabled inference through Open WebUI
- streamed response
- citations/sources
- local normalization
- synchronization
- automatic return to direct routing for subsequent ordinary turns

Do not expand into general Open WebUI tools during this milestone.

---

# 35. Milestone 4 — Open WebUI Mode

Implement complete Open WebUI inference routing.

The same conversation model and UI should work regardless of whether inference is:

Direct

or:

Open WebUI

---

# 36. Milestone 5 — Production Chat

Harden:

- Markdown
- code rendering
- reasoning
- citations
- attachments
- editing
- regeneration
- branching
- cancellation
- model switching
- error handling
- reconnect behavior

---

# 37. Milestone 6 — Conduit/Open WebUI Parity

Implement useful non-tool functionality where appropriate.

Do not automatically implement every Open WebUI feature.

Evaluate features individually against:

- usefulness
- complexity
- native UX
- maintenance cost
- whether Open WebUI can simply handle them

Keep the application intentionally focused.

---

# 38. Milestone 7 — Omarchy

Implement thin Omarchy shell integration and IPC.

Do not move application logic into the shell.

---

# 39. Milestone 8 — Hardening

Focus on:

- performance
- security
- migrations
- offline behavior
- conflict handling
- large histories
- Wayland
- HiDPI
- packaging
- crash recovery
- automated testing

---

# 40. Milestone 9 — Optional Hermes

Only after the three core configurations are strong:

- Direct
- Hybrid
- Open WebUI

may Hermes-specific integration become a priority.

Keep Hermes behind an independent adapter.

---

# 41. Autonomous Agent Rules

Work autonomously.

Do not ask the user for routine engineering decisions.

Make reasonable choices, document them, and continue.

Ask only when:

- scope materially changes
- credentials/access are required
- alternatives have major user-visible tradeoffs
- user data could be destroyed
- requirements genuinely cannot resolve the issue

If an implementation approach fails, investigate alternatives.

Do not stop merely because the first approach failed.

Do not generate huge amounts of scaffolding without producing runnable vertical slices.

At the end of every milestone:

- build the complete project
- run tests
- run clippy
- run rustfmt
- inspect warnings
- run relevant integration tests
- update architecture docs
- update Open WebUI protocol docs
- update Conduit parity matrix
- update ROADMAP.md
- record known issues
- commit a working state

Never knowingly leave the main branch broken.

---

# 42. Strict Scope Boundary

This rule should be consulted whenever there is uncertainty about adding functionality:

**The application is an inference client and Open WebUI client, not an agent/tool runtime.**

Do not implement web search, RAG, MCP execution, skills, memory, code execution, or other Open WebUI server capabilities locally.

When a user requests a capability owned by Open WebUI, route that turn through Open WebUI.

For the initial release, Web Search is the only Open WebUI capability requiring dedicated UI.

Supporting protocol-level events is not the same as implementing their execution runtime.

Prefer delegating complex server capabilities over duplicating Open WebUI.

---

# 43. Final Product Definition

This is not merely an Open WebUI frontend.

It is a native, local-first AI conversation client with Open WebUI interoperability.

The target architecture is:

                      LLM APIs
                         ^
                         |
                  direct inference
                         |
                         |
                    Rust Core
                   /    |    \
                  /     |     \
             SQLite     |      Qt/QML
                        |
                        | synchronization
                        |
                    Open WebUI
                        ^
                        |
             capability execution
             when explicitly needed

Normal Hybrid turn:

Native -> LLM directly -> local history -> sync Open WebUI

Search-enabled Hybrid turn:

Native -> Open WebUI -> Web Search + LLM -> local history

Direct Only:

Native -> LLM directly -> local history

Open WebUI:

Native -> Open WebUI -> LLM

The application remains useful when either side disappears:

No Open WebUI:
    Direct inference continues.

No direct provider:
    Open WebUI mode continues.

Open WebUI temporarily unavailable:
    Hybrid inference continues and synchronization queues locally.

Both available:
    Direct inference provides the fast normal path.
    Open WebUI provides synchronization and advanced capabilities.

The core product philosophy is:

**Direct by default. Open WebUI when capabilities are needed. Local-first always. Rust wherever possible.**
