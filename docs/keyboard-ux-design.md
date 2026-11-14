# Keyboard UX Design

**Status:** Implemented in `02e601e` and visually/keyboard reviewed by the user on 2026-10-08. Automated evidence and remaining acceptance-test gaps are recorded in `ROADMAP.md`.

**Reference:** OmaChat's `ActionMenu.qml` pattern for the centered floating, searchable action window.

The initial navigation and help commits (`0d53952`, `00d5082`) are retained in Git history. This document records the full intended behavior, including acceptance items still awaiting direct automated coverage.

## Product goals

- Make common chat, message, navigation, and application actions usable without a mouse.
- Keep actions discoverable through a searchable `?` palette.
- Preserve literal text entry and native editing behavior in text fields, except for explicitly approved Ctrl-based focus/navigation aliases.
- Keep conversation drafts local; never send an unsent draft to Open WebUI.
- Keep Temporary conversation data session-only.

## Focus and navigation

1. On open, focus the retained conversation list and place its cursor on the active conversation.
2. Use Up/Down and `j`/`k` to move within the focused conversation list or transcript. Keep the active conversation highlight distinct from the keyboard cursor.
3. Treat the transcript as one Tab stop. Arrows/`j`/`k` move its message cursor; Tab leaves the transcript for the next region, and Shift+Tab returns to the previous region.
4. Enter on a conversation-list row opens that conversation and focuses the composer. Enter in the composer sends; Shift+Enter inserts a newline.
5. `i`/Ctrl+I focuses the composer; `/`/Ctrl+F opens local conversation history search full-screen.
6. Ctrl+J/K while the composer or local search owns focus moves focus to the corresponding conversation list/results without switching chats. Enter performs the switch. Preserve the draft until that switch occurs.
7. Layout modes: with a conversation selected, the conversation list collapses to a narrow icon rail (history/search and new-conversation buttons) and the transcript/composer fill the rest of the window. Full-screen history/search takes the whole window and hides the chat panel; the two full-screen states are never shown together. Opening the rail's history button, `/`, Ctrl+F or Ctrl+J/K opens it; Enter on a conversation or Escape (layered, after overlays) returns to chat detail. Opening settings leaves full-screen history.
8. Conversation rows show the title and a one- or two-line plain-text snippet of the latest assistant answer (Markdown stripped, ellipsised).

## Agreed initial shortcut map

| Context/action | Default |
|---|---|
| Move conversation cursor | Up/Down and `j`/`k` |
| Focus conversation list from composer/search | Ctrl+J / Ctrl+K; focus only, do not switch |
| Open the cursor conversation | Enter |
| Focus composer | `i` and Ctrl+I |
| Focus local history search (full-screen) | `/` and Ctrl+F |
| Close full-screen history | Layered Escape (no direct chord; user-bindable) |
| New conversation | Ctrl+N |
| Rename keyboard-cursor conversation | F2; do not switch chats first |
| Attach text file | Ctrl+O |
| Edit focused user message | `e` |
| Regenerate focused assistant message | `r` |
| Change branch at focused row / nearest fork on its path | Left/Right |
| Open searchable action palette | `?` outside text editors |
| Open settings | Ctrl+, |
| Toggle window presentation | Ctrl+Shift+Space |
| Send / newline | Enter / Shift+Enter |
| Stop active generation | Layered Escape behavior below |

These are the configured defaults. The shortcut registry is the source of truth for routing, conflict handling and palette display.

## `?` searchable action palette

- Use a centered floating modal with a search field focused immediately on open.
- With no query, group actions by Navigation, Composer, Conversations, Messages, and App. While searching, show a flat list of matching actions.
- Each row shows its action label and effective shortcut. Enter runs the selected action; mouse click may run it as well.
- Keep context-dependent actions discoverable when unavailable, but disable them and briefly explain why.
- Destructive actions may appear in the palette only with confirmation; do not assign them direct shortcuts.
- List app-specific actions and composer Enter/Shift+Enter behavior. Leave general OS/text-editor shortcuts such as Ctrl+A/C/V implicit.
- `?` inside a text editor, including the palette search field, remains literal text.

## Transcript actions and targeting

- The transcript is a single Tab stop; keyboard focus selects one message row at a time.
- `e` applies to the focused User message; `r` applies to the focused Assistant message. Ineligible actions remain visible but disabled in the palette with a reason.
- Branch navigation targets sibling messages at the focused row; if the focused row is not itself a fork, use the nearest fork on its path.
- Preserve ordinary mouse focus behavior; keyboard activation may focus the composer as specified above.

## Escape and action safety

Apply Escape in this order:

1. Dismiss the topmost overlay, including the action palette.
2. Leave the focused text editor without discarding its text.
3. Stop an active generation.
4. On a later Escape, hide/close the window according to presentation mode.

Ctrl-based focus/navigation aliases are available in the composer and local search as specified; do not intercept Ctrl shortcuts in rename or settings fields.

## Draft retention and privacy

- Persist plain composer text per Local Only/Synced conversation in the existing local SQLite store. Draft text is local-only and must never enter the sync queue or remote chat payload until the user sends it.
- Temporary conversation drafts remain in process memory and disappear when the app exits.
- Persist only composer text. Staged text-attachment contents remain memory-only and disappear on app exit.
- Save a draft when switching away from its conversation and on clean app quit. Do not continuously persist every edit; the user accepts that a crash may lose edits since the last save.
- Restore a saved draft when returning to its conversation; clear it after successful send. Keep the retained-list-first focus model on app open.

## Shortcut configuration

- Settings supports both recording a key chord and directly entering its textual form.
- Detect and explain conflicts before saving; support reset-per-action and reset-all.
- Keep native text editing keys intact in rename/settings fields. In the composer/local-search contexts, honor only the specifically agreed Ctrl-based aliases.

## Verification and remaining coverage

- QML fixtures cover list↔composer Tab/Shift+Tab traversal, transcript single-stop traversal despite mouse-only row actions, palette filtering/activation, shortcut conflict/reset handling, row actions, Escape/editor routing, and the composer-draft controller transitions. The controller is used by Main.qml to save/restore on conversation switches, avoid persisting edit prompts, and clear after successful completion. An app-core/protocol test confirms unsent drafts do not appear in serialized Open WebUI chat payloads. See `ROADMAP.md` for the final suite totals and commands.
- Storage/app-core tests cover per-conversation draft isolation, persistence across reopen, clearing, Temporary exclusion from SQLite, and absence from serialized remote payloads. Broader transcript copy/select/scroll behavior remains a separate Milestone 6 acceptance item.
- The user completed the native visual/keyboard review before commit `02e601e`. No global Hyprland bindings or desktop configuration changes were made.

## Deliberate exclusions

- Ctrl+J/K focuses the list/results only; it does not immediately switch conversations.
- Direct keyboard deletion/purge shortcuts.
- Persisting Temporary drafts or staged attachment contents.
- Saving every keystroke; crash recovery of the latest unsaved edit is not promised.
- Listing generic OS/editor navigation shortcuts in the app action palette.
