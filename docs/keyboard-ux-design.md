# Keyboard UX Design

**Status:** Agreed product baseline; implementation was explicitly authorized on 2026-10-08. Native visual/keyboard review remains required before feature commits.

**Reference:** `/home/mmb/git/omachat/ActionMenu.qml` for the centered floating, searchable action window.

**Current implementation checkpoints:**
- `0d53952 feat: add keyboard conversation navigation`: retained-conversation focus, arrow navigation with a visible cursor, and Enter-to-open/focus-composer behavior.
- `00d5082 feat: add searchable keyboard shortcut help`: centered searchable help window opened by `?`. The current window is informational; this design changes it into an executable action palette.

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
5. `i`/Ctrl+I focuses the composer; `/`/Ctrl+F focuses local conversation search.
6. Ctrl+J/K while the composer or local search owns focus moves focus to the corresponding conversation list/results without switching chats. Enter performs the switch. Preserve the draft until that switch occurs.

## Agreed initial shortcut map

| Context/action | Default |
|---|---|
| Move conversation cursor | Up/Down and `j`/`k` |
| Focus conversation list from composer/search | Ctrl+J / Ctrl+K; focus only, do not switch |
| Open the cursor conversation | Enter |
| Focus composer | `i` and Ctrl+I |
| Focus local history search | `/` and Ctrl+F |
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

These are defaults for the first complete shortcut pass. Rebinding will be configurable; the action registry and conflict rules must remain the source of truth for both routing and palette display.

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

## Test and implementation gates

Implement as small test-first slices; do not treat this design note as implementation approval.

- QML tests cover focus/context routing, literal editor input, action enablement/reasons, transcript cursor and row actions, palette filtering/activation, draft save/restore/clear behavior, and Escape layering.
- Storage/app-core tests verify drafts are per conversation, local-only, absent from sync payloads, removed with the conversation where appropriate, and excluded from Temporary persistence.
- Native smoke loads the real QML module and verifies the composed route; run full workspace tests, formatter, Clippy, release build, and native smoke.
- User reviews the native UI before feature commits. No global Hyprland bindings or desktop configuration changes are part of this work.

## Deliberate exclusions

- Ctrl+J/K focuses the list/results only; it does not immediately switch conversations.
- Direct keyboard deletion/purge shortcuts.
- Persisting Temporary drafts or staged attachment contents.
- Saving every keystroke; crash recovery of the latest unsaved edit is not promised.
- Listing generic OS/editor navigation shortcuts in the app action palette.
