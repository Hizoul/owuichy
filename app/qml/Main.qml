import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import QtCore
import org.omarchy.owui

ApplicationWindow {
    id: root
    width: root.backend.presentation_mode === "anchored" ? 940 : 1160
    height: root.backend.presentation_mode === "anchored" ? 680 : 760
    minimumWidth: 480
    minimumHeight: 360
    visible: root.backend.presentation_visible
    opacity: presentationReadiness.opacity
    title: qsTr("Owuichy")
    color: root.themeBackground
    property int presentationActivationCount: 0
    property bool settingsVisible: false
    property string pendingRemoteDeletionConversationId: ""
    property string pendingRenameConversationId: ""
    property string pendingDeleteConversationId: ""
    property string pendingDeleteTitle: ""
    // True when deleting also removes the chat from the Open WebUI server.
    property bool pendingDeleteRemote: false
    property string recordingShortcutActionId: ""
    property bool shortcutSettingsLoaded: false
    ChatDetailMode {
        id: chatMode
        activeConversationId: root.backend.active_conversation_id
        settingsVisible: root.settingsVisible
    }

    readonly property color themeBackground: root.backend.omarchy_theme_available
        ? root.backend.theme_background : "#17191f"
    ThemeSurfaces {
        id: themeSurfaces
        background: root.themeBackground
        foreground: root.themeForeground
    }
    readonly property color themeSurface: themeSurfaces.surface
    readonly property color themeSurfaceAlt: themeSurfaces.surfaceAlt
    readonly property color themeForeground: root.backend.omarchy_theme_available
        ? root.backend.theme_foreground : "#f1f3f6"
    readonly property color themeAccent: root.backend.omarchy_theme_available
        ? root.backend.theme_accent : "#8ab4ff"
    readonly property color themeMuted: root.backend.omarchy_theme_available
        ? root.backend.theme_muted : "#aeb6c4"
    readonly property color themeUrgent: root.backend.omarchy_theme_available
        ? root.backend.theme_urgent : "#ff8b8b"

    // Omarchy control-state tokens ([controls] in the theme's shell.toml)
    // resolved against the live palette. Every button, field, dropdown and
    // tooltip in the app paints from here, so switching the Omarchy theme
    // restyles the whole window, not just the background.
    OTheme {
        id: theme
        shellJson: root.backend.theme_shell
        syntaxJson: root.backend.theme_syntax
        background: root.themeBackground
        foreground: root.themeForeground
        accent: root.themeAccent
        muted: root.themeMuted
        urgent: root.themeUrgent
    }
    // Exposed on the window so Repeater delegates (the shortcut rows) can
    // reach the tokens: an unqualified id lookup does not resolve inside a
    // delegate and silently yields null, painting controls in fallback white.
    readonly property alias appTheme: theme
    readonly property string appFont: theme.fontFamily
    // Omarchy's type scale: `[font] base-size` is the rem root for every
    // size below, so a larger desktop font enlarges the app with it.
    readonly property int fontBody: theme.fontBody
    readonly property int fontSmall: theme.fontSmall
    readonly property int fontTitle: theme.fontTitle
    readonly property int fontHeading: theme.fontHeading
    readonly property int fontDisplay: theme.fontDisplay

    Settings {
        id: savedSettings
        property bool barClickRestoresFloating: false
        property string shortcutOverrides: "{}"
        property string uiDensity: "comfortable"
        property bool expandReasoningByDefault: false
    }

    UiMetrics {
        id: uiMetrics
        density: savedSettings.uiDensity
    }

    SearchTogglePolicy {
        id: searchTogglePolicy
        busy: root.backend.busy
        syncPolicy: root.backend.sync_policy
        hasSelectedInstance: root.backend.active_openwebui_instance_id.length > 0
        capabilityKnown: root.backend.web_search_capability_known
        webSearchAvailable: root.backend.web_search_available
    }

    Timer {
        id: windowPresentationTimer
        interval: 250
        repeat: false
        onTriggered: root.backend.applyWindowPresentation()
    }

    // Theme follows the live Omarchy palette in every presentation mode, not only
    // when the bar integration is on. Missing or invalid palettes fall back.
    Timer {
        interval: 2000
        repeat: true
        running: true
        onTriggered: root.backend.reloadOmarchyTheme()
    }


    palette.window: root.themeBackground
    palette.windowText: root.themeForeground
    palette.base: root.themeSurface
    palette.alternateBase: root.themeSurfaceAlt
    palette.text: root.themeForeground
    palette.button: root.themeSurface
    palette.buttonText: root.themeForeground
    palette.highlight: root.themeAccent
    palette.highlightedText: root.themeBackground
    palette.placeholderText: root.themeMuted
    palette.mid: theme.border
    palette.toolTipBase: theme.popupBackground
    palette.toolTipText: root.themeForeground
    // Omarchy's kit draws with the fontconfig `monospace` alias, which is
    // the family `omarchy font set` writes; the window font propagates to
    // every control that does not pin one.
    font.family: root.appFont
    font.pixelSize: root.fontBody
    onVisibleChanged: {
        if (visible) {
            root.requestActivate()
            windowPresentationTimer.restart()
        }
    }

    Connections {
        target: root.backend
        function onPresentation_serialChanged() {
            if (root.visible) {
                root.presentationActivationCount++
                root.requestActivate()
                windowPresentationTimer.restart()
            }
        }
        function onPresentation_modeChanged() { windowPresentationTimer.restart() }
    }

    readonly property AppBackend backend: AppBackend {}

    PresentationReadiness {
        id: presentationReadiness
        integrationEnabled: root.backend.omarchy_integration_enabled
        windowVisible: root.backend.presentation_visible
        presentationPending: root.backend.presentation_pending
    }

    ActionDefinitions {
        id: actionDefinitions
    }

    ShortcutRegistry {
        id: actionRegistry
        definitions: actionDefinitions.definitions
    }

    property var paletteActions: []
    KeyboardEditorRouter { id: editorRouter }

    ComposerDraftLifecycle {
        id: composerDraftLifecycle
        backend: root.backend
        composer: composer
        editSourceMessageId: root.backend.edit_source_message_id
    }

    function cursorConversationId() {
        if (localSearchField.activeFocus && localSearchList.currentIndex >= 0
                && localSearchList.currentIndex < backend.local_search_ids.length)
            return backend.local_search_ids[localSearchList.currentIndex]
        const index = conversationList.listView.currentIndex
        if (index >= 0 && index < backend.conversation_ids.length)
            return backend.conversation_ids[index]
        return backend.active_conversation_id
    }

    function buildPaletteActions() {
        if (!messageTranscript || !conversationList || !localSearchList || !composer)
            return []
        const messageIndex = messageTranscript.listView.currentIndex
        const role = backend.message_roles.length > messageIndex
            ? backend.message_roles[messageIndex] : ""
        const hasConversation = backend.active_conversation_id.length > 0
        return actionRegistry.definitions.map(function(definition) {
            let enabled = true
            let reason = ""
            if (definition.id === "new-conversation") {
                enabled = !backend.busy && backend.openwebui_settings_loaded
                reason = enabled ? "" : qsTr("Wait for the current operation to finish")
            } else if (definition.id === "rename" || definition.id === "delete-conversation") {
                enabled = !backend.busy && root.cursorConversationId().length > 0
                reason = enabled ? "" : qsTr("Select a conversation first")
            } else if (definition.id === "attach") {
                enabled = !backend.busy && hasConversation
                reason = enabled ? "" : qsTr("Select a conversation first")
            } else if (definition.id === "edit-message") {
                enabled = !backend.busy && role === "user"
                reason = enabled ? "" : qsTr("Focus a user message in the transcript")
            } else if (definition.id === "regenerate-message") {
                enabled = !backend.busy && role === "assistant"
                reason = enabled ? "" : qsTr("Focus an assistant message in the transcript")
            } else if (definition.id === "toggle-sources") {
                enabled = messageTranscript.hasSources(messageIndex)
                reason = enabled ? "" : qsTr("Focus a message that has sources")
            } else if (definition.id === "previous-branch") {
                enabled = !backend.busy && hasConversation
                    && backend.canNavigateBranchAtMessage(messageIndex, -1)
                reason = enabled ? "" : qsTr("No previous branch is available")
            } else if (definition.id === "next-branch") {
                enabled = !backend.busy && hasConversation
                    && backend.canNavigateBranchAtMessage(messageIndex, 1)
                reason = enabled ? "" : qsTr("No next branch is available")
            } else if (definition.id === "send") {
                enabled = !backend.busy && composer.text.trim().length > 0
                reason = enabled ? "" : qsTr("Enter a message")
            } else if (definition.id === "stop") {
                enabled = backend.busy && backend.can_cancel
                reason = enabled ? "" : qsTr("No cancellable generation is active")
            } else if (definition.id === "close-history") {
                enabled = chatMode.historyFullScreen
                reason = enabled ? "" : qsTr("Full-screen history is not open")
            }
            return ({ id: definition.id, label: definition.label,
                      group: definition.group,
                      shortcut: actionRegistry.bindingText(definition.id),
                      keywords: definition.keywords, enabled: enabled, reason: reason })
        })
    }

    function refreshPaletteActions() {
        root.paletteActions = root.buildPaletteActions()
    }

    function activateKeyboardAction(actionId) {
        switch (actionId) {
        case "list-up":
            root.focusConversationListOrResults()
            if (localSearchList.activeFocus && localSearchList.count > 0)
                localSearchList.currentIndex = Math.max(0, localSearchList.currentIndex - 1)
            else if (conversationList.listView.activeFocus)
                conversationList.listView.currentIndex = Math.max(
                    0, conversationList.listView.currentIndex - 1)
            break
        case "list-down":
            root.focusConversationListOrResults()
            if (localSearchList.activeFocus && localSearchList.count > 0)
                localSearchList.currentIndex = Math.min(
                    localSearchList.count - 1, localSearchList.currentIndex + 1)
            else if (conversationList.listView.activeFocus)
                conversationList.listView.currentIndex = Math.min(
                    conversationList.listView.count - 1,
                    conversationList.listView.currentIndex + 1)
            break
        case "open-conversation":
            root.selectConversation(root.cursorConversationId())
            composer.forceActiveFocus()
            break
        case "focus-composer": composer.forceActiveFocus(); break
        case "focus-search": root.openLocalSearch(); break
        case "close-history": root.closeHistory(); break
        case "focus-list": root.focusConversationListOrResults(); break
        case "new-conversation": root.createNewConversation(); break
        case "rename": root.openRenameDialog(root.cursorConversationId()); break
        case "delete-conversation": root.openDeleteDialog(root.cursorConversationId()); break
        case "attach": textAttachmentDialog.open(); break
        case "edit-message":
            if (paletteActions.find(function(item) { return item.id === actionId }).enabled)
                backend.prepareUserEdit(messageTranscript.listView.currentIndex)
            break
        case "regenerate-message":
            if (paletteActions.find(function(item) { return item.id === actionId }).enabled)
                backend.prepareAssistantRegeneration(messageTranscript.listView.currentIndex,
                    searchToggle.checked, inferenceRouteSelector.currentText === "Open WebUI")
            break
        case "toggle-sources":
            messageTranscript.toggleSources(messageTranscript.listView.currentIndex)
            break
        case "previous-branch":
            backend.navigateBranchAtMessage(messageTranscript.listView.currentIndex, -1)
            break
        case "next-branch":
            backend.navigateBranchAtMessage(messageTranscript.listView.currentIndex, 1)
            break
        case "settings": root.settingsVisible = true; break
        case "toggle-presentation": backend.toggleWindowPresentation(); break
        case "send": root.submitComposer(); break
        case "stop": backend.cancelGeneration(); break
        case "show-palette": keyboardShortcutHelp.popup.open(); break
        }
    }

    function openLocalSearch() {
        chatMode.openHistory()
        localSearchField.forceActiveFocus()
    }

    function closeHistory() {
        chatMode.closeHistory()
        composer.forceActiveFocus()
    }

    function focusConversationListOrResults() {
        // History is full-screen; list focus opens it (with a clear search box).
        if (!chatMode.historyFullScreen) {
            chatMode.openHistory()
            localSearchField.clear()
        }
        if (localSearchField.text.trim().length > 0 && localSearchList.count > 0) {
            if (localSearchList.currentIndex < 0)
                localSearchList.currentIndex = 0
            localSearchList.forceActiveFocus()
        } else {
            conversationList.listView.forceActiveFocus()
        }
    }

    // Binds to composer.activeFocus (a real property) so the "/" shortcut
    // re-evaluates when focus moves, unlike reading Window.activeFocusItem.
    function composerIsEmpty() {
        return composer.activeFocus && composer.text.length === 0
    }

    function isComposerOrSearchFocused() {
        return root.activeFocusItem === composer
            || root.activeFocusItem === localSearchField
    }

    function openRenameDialog(conversationId) {
        if (!conversationId || conversationId.length === 0)
            return
        pendingRenameConversationId = conversationId
        renameConversationDialog.open()
    }

    function openDeleteDialog(conversationId) {
        if (!conversationId || conversationId.length === 0 || root.backend.busy)
            return
        const index = root.backend.conversation_ids.indexOf(conversationId)
        const state = index >= 0 ? root.backend.conversation_sync_states[index] : ""
        pendingDeleteConversationId = conversationId
        pendingDeleteTitle = index >= 0 ? root.backend.conversation_titles[index] : ""
        // Every state except these means a chat exists on the server too.
        pendingDeleteRemote = ["", "Local Only", "Temporary", "Remote deleted"].indexOf(state) < 0
        deleteConversationConfirmation.open()
    }

    function submitComposer() {
        if (root.backend.busy || composer.text.trim().length === 0)
            return
        root.persistActiveComposerDraft()
        root.backend.sendMessage(composer.text, searchToggle.checked,
            inferenceRouteSelector.currentText === "Open WebUI", false)
    }

    function dismissTopmostOverlay() {
        if (keyboardShortcutHelp.popup.visible)
            keyboardShortcutHelp.popup.close()
        else if (textAttachmentDialog.visible)
            textAttachmentDialog.close()
        else if (deleteConversationConfirmation.visible)
            deleteConversationConfirmation.reject()
        else if (remoteDeletionRemovalConfirmation.visible)
            remoteDeletionRemovalConfirmation.reject()
        else if (conflictRecoveryConfirmation.visible)
            conflictRecoveryConfirmation.reject()
        else if (temporaryPolicyConfirmation.visible)
            temporaryPolicyConfirmation.reject()
        else if (renameConversationDialog.visible)
            renameConversationDialog.reject()
        else if (chatMode.historyFullScreen)
            root.closeHistory()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("toggle-presentation")[0] || ""
        onActivated: root.backend.toggleWindowPresentation()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("new-conversation")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible
            && !root.settingsVisible && !root.backend.busy
        onActivated: {
            root.createNewConversation()
        }
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-composer")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && !keyboardShortcutHelp.editorFocused
        onActivated: composer.forceActiveFocus()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-search")[0] || ""
        context: Qt.WindowShortcut
        // "/" opens history from anywhere, including an empty composer (the
        // composer's own key handler lets the chord through when it is empty).
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && (!keyboardShortcutHelp.editorFocused || root.composerIsEmpty())
        onActivated: root.openLocalSearch()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-search")[1] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && (!keyboardShortcutHelp.editorFocused || root.isComposerOrSearchFocused())
        onActivated: root.openLocalSearch()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-list")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && root.isComposerOrSearchFocused()
        onActivated: root.focusConversationListOrResults()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-list")[1] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && root.isComposerOrSearchFocused()
        onActivated: root.focusConversationListOrResults()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-composer")[1] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && root.isComposerOrSearchFocused()
        onActivated: composer.forceActiveFocus()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("attach")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && !keyboardShortcutHelp.editorFocused
        onActivated: textAttachmentDialog.open()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("stop")[0] || "Escape"
        context: Qt.WindowShortcut
        onActivated: escapeRouter.dispatch()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("rename")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && !keyboardShortcutHelp.editorFocused
            && root.backend.active_conversation_id.length > 0
        onActivated: root.openRenameDialog(root.cursorConversationId())
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("delete-conversation")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && root.backend.active_conversation_id.length > 0
        onActivated: root.openDeleteDialog(root.cursorConversationId())
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("settings")[0] || ""
        context: Qt.WindowShortcut
        // Ctrl+, is never an editing chord, so it stays available while the
        // composer has focus (the composer starts focused on launch).
        enabled: !keyboardShortcutHelp.popup.visible
            && (!keyboardShortcutHelp.editorFocused || root.isComposerOrSearchFocused())
        onActivated: root.settingsVisible = true
    }

    KeyboardShortcutHelp {
        id: keyboardShortcutHelp
        width: 0
        height: 0
        shortcuts: root.paletteActions
        shortcutSequence: actionRegistry.sequencesFor("show-palette")[0] || ""
        foreground: root.themeForeground
        mutedColor: root.themeMuted
        accentColor: root.themeAccent
        surfaceColor: root.themeSurface
        theme: root.appTheme
        onActionTriggered: function(actionId) { root.activateKeyboardAction(actionId) }
    }

    KeyboardEscapeRouter {
        id: escapeRouter
        width: 0
        height: 0
        overlayOpen: keyboardShortcutHelp.popup.visible || textAttachmentDialog.visible
            || renameConversationDialog.visible || temporaryPolicyConfirmation.visible
            || conflictRecoveryConfirmation.visible
            || remoteDeletionRemovalConfirmation.visible
            || deleteConversationConfirmation.visible || chatMode.historyFullScreen
        editorFocused: keyboardShortcutHelp.editorFocused
        busy: root.backend.busy
        canStop: root.backend.can_cancel
        onActionRequested: function(action) {
            if (action === "dismiss-overlay") {
                root.dismissTopmostOverlay()
            } else if (action === "leave-editor") {
                if (root.settingsVisible)
                    settingsButton.forceActiveFocus()
                else
                    headerHistoryButton.forceActiveFocus()
            } else if (action === "stop") {
                root.backend.cancelGeneration()
            } else if (action === "close") {
                if (root.settingsVisible)
                    root.settingsVisible = false
                else if (root.backend.presentation_mode === "anchored")
                    root.backend.toggleWindowPresentation()
                else
                    root.close()
            }
        }
    }

    Connections {
        target: actionRegistry
        function onOverridesChanged() {
            if (root.shortcutSettingsLoaded)
                savedSettings.shortcutOverrides = JSON.stringify(actionRegistry.overrides)
        }
    }

    Connections {
        target: keyboardShortcutHelp.popup
        function onOpened() { root.refreshPaletteActions() }
    }

    property bool smokeProviderRequested: false
    property bool smokeDraftProviderRequested: false
    property bool smokeDraftMessageRequested: false
    property bool smokeDraftReported: false
    property bool smokeMessageRequested: false
    property bool smokeRenameRequested: false
    property bool smokeSearchRequested: false
    property bool smokeTitleSeeded: false
    property bool smokeOpenWebUiConversationSelectionRequested: false
    property bool smokeOpenWebUiMessageRequested: false

    property string pendingTemporaryConversationId: ""
    property string pendingConflictConversationId: ""

    Timer {
        interval: 100
        repeat: true
        running: Qt.application.arguments.includes("--smoke-test")
        onTriggered: root.completeSmokeWhenReady()
    }

    Timer {
        interval: 100
        repeat: true
        running: root.backend.debug_smoke_test_enabled
            && root.smokeOpenWebUiRecoveryConversationId().length > 0
        onTriggered: root.completeOpenWebUiRecoverySmokeWhenReady()
    }

    Timer {
        interval: 100
        repeat: true
        running: Qt.application.arguments.includes("--smoke-title-wrap")
        onTriggered: {
            if (!root.smokeTitleSeeded) {
                if (root.backend.busy)
                    return
                root.backend.conversation_titles = [
                    "An older Open WebUI conversation title that needs two lines"]
                root.backend.conversation_ids = ["older-smoke-id"]
                root.backend.conversation_sync_states = ["Synced"]
                root.backend.active_conversation_id = ""
                root.smokeTitleSeeded = true
                root.backend.presentWindow()
                // The list only exists in the full-screen history view now.
                chatMode.openHistory()
            }
            const row = conversationList.listView.itemAtIndex(0)
            if (!row)
                return
            // Pin the row to the width the old sidebar had, so the scenario
            // keeps testing a two-line wrap regardless of window width.
            // Pin the row to the width the old sidebar had, so the scenario
            // keeps testing a two-line wrap regardless of window width.
            row.width = 300
            if (!row.titleTextTruncated && row.titleLineCount >= 2)
                Qt.quit()
        }
    }

    Timer {
        interval: 100
        repeat: true
        running: Qt.application.arguments.includes("--smoke-defaults-configured")
            || Qt.application.arguments.includes("--smoke-defaults-unconfigured")
        onTriggered: {
            const configured = Qt.application.arguments.includes("--smoke-defaults-configured")
            root.backend.active_openwebui_instance_id = configured
                ? "00000000-0000-4000-8000-000000000001" : ""
            root.backend.web_search_available = true
            const searchDefault = root.backend.prepareNewConversation()
            searchToggle.checked = searchDefault
            const expectedRoute = configured ? "Open WebUI" : "Direct"
            if (root.backend.inference_route === expectedRoute
                    && searchDefault === configured
                    && searchToggle.checked === configured) {
                Qt.quit()
            }
        }
    }

    // --smoke-draft-send: prove that a message sent from the empty startup
    // draft creates the conversation (no "New conversation" row on launch).
    Timer {
        interval: 100
        repeat: true
        running: Qt.application.arguments.includes("--smoke-draft-send")
        onTriggered: {
            if (root.backend.busy || !root.backend.openwebui_settings_loaded)
                return
            if (root.backend.active_conversation_id.length > 0) {
                // A conversation exists: it must have come from the send.
                if (root.backend.message_roles.length >= 2 && !root.smokeDraftReported) {
                    root.smokeDraftReported = true
                    root.backend.reportDraftSmoke()
                    Qt.quit()
                }
                return
            }
            if (root.backend.active_profile_id.length === 0) {
                if (!root.smokeDraftProviderRequested) {
                    root.smokeDraftProviderRequested = true
                    root.backend.saveProviderProfile(
                        "Smoke provider", "http://127.0.0.1:9/v1", "smoke-model", "")
                }
                return
            }
            if (root.backend.model_names.indexOf("smoke-model") < 0)
                return
            if (!root.smokeDraftMessageRequested) {
                root.smokeDraftMessageRequested = true
                root.backend.sendMessage("Reply with exactly Draft response.", false, false, false)
            }
        }
    }

    Timer {
        interval: 100
        running: Qt.application.arguments.includes("--smoke-presentation")
            || Qt.application.arguments.includes("--smoke-settings-write")
            || Qt.application.arguments.includes("--smoke-settings-read")
        onTriggered: {
            if (Qt.application.arguments.includes("--smoke-settings-write")) {
                root.toggleSettingsView()
                root.setBarClickRestoresFloating(true)
                root.setUiDensity("compact")
                savedSettings.expandReasoningByDefault = true
                root.backend.reportSettingsSmoke(
                    settingsPanel.visible && !chatPanel.visible,
                    savedSettings.uiDensity === "compact",
                    savedSettings.expandReasoningByDefault)
                Qt.quit()
            } else if (Qt.application.arguments.includes("--smoke-settings-read")) {
                root.backend.reportSettingsSmoke(
                    false,
                    savedSettings.uiDensity === "compact",
                    savedSettings.expandReasoningByDefault)
                Qt.quit()
            } else {
                const initialSerial = root.backend.presentation_serial
                const initialActivations = root.presentationActivationCount
                root.backend.presentWindow()
                root.backend.presentWindow()
                if (root.visible && root.backend.presentation_serial === initialSerial + 2
                        && root.presentationActivationCount === initialActivations + 2)
                    root.backend.reportPresentationSmoke()
                Qt.quit()
            }
        }
    }

    FileDialog {
        id: textAttachmentDialog
        title: qsTr("Attach UTF-8 text file")
        fileMode: FileDialog.OpenFile
        nameFilters: ["Text files (*.txt *.md *.markdown *.csv *.json *.yaml *.yml *.toml)"]
        onAccepted: root.backend.addTextAttachment(selectedFile.toLocalFile())
    }

    // Shared card chrome for the confirmation/rename dialogs: a menu-surface
    // panel with the theme's popup border and square corners, so no stock
    // Fusion dialog frame leaks through.
    component ThemedDialogBackground: Rectangle {
        radius: theme.cornerRadius
        color: theme.popupBackground
        border.width: 1
        border.color: theme.popupBorder
    }

    // OK/Cancel row built from the themed buttons (the stock DialogButtonBox
    // would bring back Fusion chrome). `destructive` marks irreversible actions.
    component ThemedDialogFooter: DialogButtonBox {
        id: footerBox
        property string acceptText: qsTr("OK")
        property bool destructive: false
        background: Item {}
        spacing: theme.spaceMd
        padding: theme.spaceLg
        // `parent` inside a DialogButtonBox child is its content item, and an
        // unqualified `theme` would bind to the button's own property, so both
        // go through explicit references.
        OButton {
            theme: root.appTheme
            primary: !footerBox.destructive
            bordered: footerBox.destructive
            destructive: footerBox.destructive
            text: footerBox.acceptText
            DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole
        }
        OButton {
            theme: root.appTheme
            bordered: true
            text: qsTr("Cancel")
            DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
        }
    }

    Dialog {
        id: deleteConversationConfirmation
        anchors.centerIn: Overlay.overlay
        implicitWidth: 440
        title: qsTr("Delete conversation?")
        background: ThemedDialogBackground {}
        modal: true
        footer: ThemedDialogFooter { acceptText: qsTr("Delete"); destructive: true }
        onAccepted: {
            root.backend.deleteConversation(root.pendingDeleteConversationId)
            root.pendingDeleteConversationId = ""
        }
        onRejected: root.pendingDeleteConversationId = ""
        contentItem: Label {
            text: (root.pendingDeleteRemote
                ? qsTr("\u201C%1\u201D will be deleted from this computer and from your Open WebUI server. If the server cannot be reached, nothing is deleted.")
                : qsTr("\u201C%1\u201D and its messages will be deleted from this computer."))
                .arg(root.pendingDeleteTitle) + " " + qsTr("This cannot be undone.")
            wrapMode: Text.Wrap
            color: root.themeForeground
        }
    }

    Dialog {
        id: renameConversationDialog
        anchors.centerIn: Overlay.overlay
        title: qsTr("Rename conversation")
        modal: true
        footer: ThemedDialogFooter { acceptText: qsTr("Save") }
        background: ThemedDialogBackground {}
        onOpened: {
            const index = root.backend.conversation_ids.indexOf(
                root.pendingRenameConversationId)
            renameTitle.text = index >= 0 ? root.backend.conversation_titles[index] : ""
            renameTitle.forceActiveFocus()
        }
        onAccepted: root.backend.renameConversation(
            root.pendingRenameConversationId, renameTitle.text)
        contentItem: OTextField {
            id: renameTitle
            theme: root.appTheme
            placeholderText: qsTr("Conversation title")
            text: {
                const index = root.backend.conversation_ids.indexOf(
                    root.pendingRenameConversationId)
                return index >= 0 ? root.backend.conversation_titles[index] : ""
            }
            onAccepted: renameConversationDialog.accept()
        }
    }

    Dialog {
        id: temporaryPolicyConfirmation
        anchors.centerIn: Overlay.overlay
        implicitWidth: 420
        title: qsTr("Make conversation temporary?")
        background: ThemedDialogBackground {}
        modal: true
        footer: ThemedDialogFooter {}
        onAccepted: {
            root.backend.setConversationSyncPolicy(
                root.pendingTemporaryConversationId, "Temporary")
            root.pendingTemporaryConversationId = ""
        }
        onRejected: {
            syncPolicySelector.currentIndex = root.backend.sync_policy === "Synced" ? 1
                : root.backend.sync_policy === "Temporary" ? 2 : 0
            root.pendingTemporaryConversationId = ""
        }
        contentItem: Label {
            text: qsTr("This removes the saved local copy. It will remain only until the app exits and will not sync. If it was previously synced, its existing remote copy will remain.")
            wrapMode: Text.Wrap
        }
    }

    Dialog {
        id: conflictRecoveryConfirmation
        anchors.centerIn: Overlay.overlay
        implicitWidth: 420
        title: qsTr("Upload a new remote copy?")
        background: ThemedDialogBackground {}
        modal: true
        footer: ThemedDialogFooter {}
        onAccepted: {
            root.backend.uploadConflictAsNewRemote(root.pendingConflictConversationId)
            root.pendingConflictConversationId = ""
        }
        onRejected: root.pendingConflictConversationId = ""
        contentItem: Label {
            text: qsTr("The local conversation will be kept. Its stale remote IDs will be detached and it will upload as a new chat. The existing remote copy will not be changed or deleted.")
            wrapMode: Text.Wrap
        }
    }

    Dialog {
        id: remoteDeletionRemovalConfirmation
        anchors.centerIn: Overlay.overlay
        implicitWidth: 420
        title: qsTr("Permanently remove local copy?")
        background: ThemedDialogBackground {}
        modal: true
        footer: ThemedDialogFooter {}
        onAccepted: {
            root.backend.removeRemoteDeletedConversation(
                root.pendingRemoteDeletionConversationId)
            root.pendingRemoteDeletionConversationId = ""
        }
        onRejected: root.pendingRemoteDeletionConversationId = ""
        contentItem: Label {
            text: qsTr("This permanently deletes the local conversation and its messages. The remote chat was confirmed absent. This action cannot be undone.")
            wrapMode: Text.Wrap
        }
    }

    function completeSmokeWhenReady() {
        if (!Qt.application.arguments.includes("--smoke-test")
                || (root.backend.conversation_titles.indexOf("Smoke conversation") < 0
                    && root.backend.conversation_titles.indexOf("Smoke renamed") < 0)
                || root.backend.active_conversation_id.length === 0) {
            return
        }
        if (root.backend.active_profile_id.length === 0) {
            if (!root.smokeProviderRequested) {
                root.smokeProviderRequested = true
                root.backend.saveProviderProfile(
                    "Smoke provider", "http://127.0.0.1:9/v1", "smoke-model", "")
            }
            return
        }
        if (root.backend.model_names.indexOf("smoke-model") < 0) {
            return
        }
        if (!root.smokeMessageRequested) {
            root.smokeMessageRequested = true
            root.backend.sendMessage("Reply with exactly Smoke response.", false, false, false)
            return
        }
        if (!root.backend.busy
                && root.backend.message_lines.join(" ").includes("Smoke response")) {
            if (root.backend.conversation_titles.indexOf("Smoke renamed") >= 0) {
                if (!root.smokeSearchRequested) {
                    root.smokeSearchRequested = true
                    root.backend.searchConversations("Smoke response")
                } else if (root.backend.local_search_query === "Smoke response"
                           && root.backend.local_search_ids.indexOf(
                               root.backend.active_conversation_id) >= 0) {
                    Qt.quit()
                }
            } else if (!root.smokeRenameRequested) {
                root.smokeRenameRequested = true
                root.backend.renameConversation(
                    root.backend.active_conversation_id, "Smoke renamed")
            }
        }
    }

    function smokeOpenWebUiRecoveryConversationId() {
        const prefix = "--smoke-openwebui-recovery="
        for (let index = 0; index < Qt.application.arguments.length; index++) {
            const argument = Qt.application.arguments[index]
            if (argument.indexOf(prefix) === 0)
                return argument.substring(prefix.length)
        }
        return ""
    }

    function completeOpenWebUiRecoverySmokeWhenReady() {
        const conversationId = root.smokeOpenWebUiRecoveryConversationId()
        if (conversationId.length === 0
                || !root.backend.openwebui_settings_loaded
                || root.backend.active_openwebui_instance_id.length === 0
                || root.backend.openwebui_model_names.length === 0
                || root.backend.conversation_ids.indexOf(conversationId) < 0
                || root.backend.busy) {
            return
        }
        if (root.backend.active_conversation_id !== conversationId) {
            if (!root.smokeOpenWebUiConversationSelectionRequested) {
                root.smokeOpenWebUiConversationSelectionRequested = true
                root.selectConversation(conversationId)
            }
            return
        }
        if (root.backend.sync_policy !== "Synced"
                || root.smokeOpenWebUiMessageRequested) {
            return
        }
        root.smokeOpenWebUiMessageRequested = true
        root.backend.inference_route = "Open WebUI"
        root.backend.selected_openwebui_model = root.backend.openwebui_model_names[0]
        root.backend.sendMessage(
            "Reply with exactly Partial OpenWebUI response.", false, true, false)
    }

    function toggleSettingsView() {
        settingsVisible = !settingsVisible
    }

    function persistActiveComposerDraft() {
        composerDraftLifecycle.persistActive()
    }

    // "+" starts a draft: an empty, focused composer. The conversation is
    // only created when the first message is sent, so history never collects
    // empty "New conversation" rows.
    function createNewConversation() {
        root.persistActiveComposerDraft()
        root.backend.startDraft()
        searchToggle.checked = root.backend.prepareNewConversation()
        composer.clear()
        composer.forceActiveFocus()
    }

    function selectConversation(conversationId) {
        root.persistActiveComposerDraft()
        chatMode.openConversation()
        root.backend.selectConversation(conversationId)
    }

    function setBarClickRestoresFloating(enabled) {
        savedSettings.barClickRestoresFloating = enabled
        backend.bar_click_restores_floating = enabled
    }

    function setUiDensity(density) {
        if (density === "comfortable" || density === "compact")
            savedSettings.uiDensity = density
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.max(uiMetrics.spacing(56), theme.controlHeight + theme.spaceMd * 2)
            color: root.themeSurface

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: theme.spaceLg
                anchors.rightMargin: theme.spaceMd
                spacing: theme.spaceMd

                Image {
                    source: "qrc:/qt/qml/org/omarchy/owui/assets/logo.svg"
                    sourceSize.width: 24
                    sourceSize.height: 24
                    Layout.preferredWidth: 24
                    Layout.preferredHeight: 24
                    smooth: true
                }
                Label {
                    text: qsTr("Owuichy")
                    color: root.themeForeground
                    font.pixelSize: root.fontHeading
                    font.weight: Font.DemiBold
                }
                // Conversation history lives next to the brand so the whole
                // right side of the bar stays free for the primary actions.
                OIconButton {
                    id: headerHistoryButton
                    theme: root.appTheme
                    glyph: "\uF1DA"
                    label: chatMode.historyFullScreen
                        ? qsTr("Close history") : qsTr("Conversation history (%1)").arg(actionRegistry.bindingText("focus-search"))
                    onClicked: chatMode.historyFullScreen
                               ? root.closeHistory() : root.openLocalSearch()
                }
                Item { Layout.fillWidth: true }
                Label {
                    // Never let a long status push the actions off-screen.
                    Layout.maximumWidth: Math.min(420, root.width * 0.45)
                    text: root.backend.presentation_error.length > 0
                        ? root.backend.presentation_error : root.backend.status
                    color: root.backend.presentation_error.length > 0
                        || root.backend.status.startsWith("Error:")
                        ? root.themeUrgent : root.themeMuted
                    font.pixelSize: root.fontSmall
                    elide: Text.ElideRight
                }
                OIconButton {
                    id: headerNewChatButton
                    theme: root.appTheme
                    glyph: "+"
                    label: qsTr("New conversation (%1)").arg(actionRegistry.bindingText("new-conversation"))
                    enabled: !root.backend.busy && root.backend.openwebui_settings_loaded
                    onClicked: root.createNewConversation()
                }
                OButton {
                    id: settingsButton
                    theme: root.appTheme
                    flat: true
                    text: root.settingsVisible ? qsTr("Back") : qsTr("Settings")
                    Accessible.name: root.settingsVisible
                        ? qsTr("Return to chat") : qsTr("Open settings")
                    onClicked: root.toggleSettingsView()
                }
                OButton {
                    theme: root.appTheme
                    flat: true
                    visible: root.backend.omarchy_integration_enabled
                        && root.backend.presentation_mode === "anchored"
                    text: qsTr("Pop out")
                    Accessible.name: qsTr("Pop out chat window")
                    onClicked: root.backend.popOutWindow()
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            Rectangle {
                id: sidebarPanel
                // History is either full-window or hidden; the narrow icon rail
                // is gone because its two actions live in the header now.
                visible: chatMode.historyFullScreen
                Layout.fillWidth: true
                Layout.fillHeight: true
                color: root.themeBackground
                ColumnLayout {
                    anchors.fill: parent
                    anchors.leftMargin: uiMetrics.spacing(28)
                    anchors.rightMargin: uiMetrics.spacing(28)
                    anchors.topMargin: uiMetrics.spacing(20)
                    anchors.bottomMargin: uiMetrics.spacing(16)
                    spacing: uiMetrics.spacing(12)

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: uiMetrics.spacing(12)
                        Label {
                            text: qsTr("Conversations")
                            color: root.themeForeground
                            font.pixelSize: root.fontDisplay
                            font.weight: Font.DemiBold
                        }
                        Label {
                            text: qsTr("%1 chats").arg(conversationList.listView.count)
                            color: root.themeMuted
                            font.pixelSize: root.fontSmall
                            visible: conversationList.listView.count > 0
                        }
                        Item { Layout.fillWidth: true }
                        OTextField {
                            id: localSearchField
                            Layout.preferredWidth: Math.min(420, Math.max(240, parent.width * 0.4))
                            theme: root.appTheme
                            Accessible.name: qsTr("Search local history")
                            placeholderText: qsTr("Search local history")
                            onTextEdited: localSearchDebounce.restart()
                            Keys.onPressed: function(event) {
                                if (event.key === Qt.Key_Escape) {
                                    root.closeHistory()
                                    event.accepted = true
                                } else if (event.key === Qt.Key_Down) {
                                    if (localSearchList.count > 0)
                                        localSearchList.forceActiveFocus()
                                    else
                                        conversationList.listView.forceActiveFocus()
                                    event.accepted = true
                                }
                            }
                        }
                        OIconButton {
                            theme: root.appTheme
                            glyph: "\u2715"
                            label: qsTr("Close history")
                            Accessible.name: qsTr("Close full-screen history")
                            onClicked: root.closeHistory()
                        }
                    }

                    Timer {
                        id: localSearchDebounce
                        interval: 250
                        repeat: false
                        onTriggered: root.backend.searchConversations(localSearchField.text)
                    }
                    KeyboardConversationList {
                        id: conversationList
                        metrics: uiMetrics
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        visible: localSearchField.text.trim().length === 0
                        titles: root.backend.conversation_titles
                        conversationIds: root.backend.conversation_ids
                        syncStates: root.backend.conversation_sync_states
                        snippets: root.backend.conversation_snippets
                        updatedAt: root.backend.conversation_updated_at
                        timeFormat: TimeFormat {}
                        theme: root.appTheme
                        upShortcuts: actionRegistry.sequencesFor("list-up")
                        downShortcuts: actionRegistry.sequencesFor("list-down")
                        activeConversationId: root.backend.active_conversation_id
                        composerTarget: composer
                        foreground: root.themeForeground
                        muted: root.themeMuted
                        accent: root.themeAccent
                        surface: root.themeSurface
                        selectedFill: theme.selectedFill
                        hoverFill: theme.hoverFill
                        focusBorder: theme.focusBorder
                        onRenameRequested: function(conversationId) {
                            root.openRenameDialog(conversationId)
                        }
                        onDeleteRequested: function(conversationId) {
                            root.openDeleteDialog(conversationId)
                        }
                        onActivated: function(id) { root.selectConversation(id) }
                    }
                    ListView {
                        id: localSearchList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        currentIndex: count > 0 ? 0 : -1
                        keyNavigationEnabled: false
                        Accessible.role: Accessible.List
                        Accessible.name: qsTr("Local history search results")
                        visible: localSearchField.text.trim().length > 0
                            && root.backend.local_search_query === localSearchField.text
                        model: root.backend.local_search_titles
                        Keys.priority: Keys.BeforeItem
                        Keys.onPressed: function(event) {
                            const keyName = event.key === Qt.Key_Up ? "Up"
                                : event.key === Qt.Key_Down ? "Down"
                                : event.key >= Qt.Key_A && event.key <= Qt.Key_Z
                                    ? String.fromCharCode(event.key).toLowerCase() : ""
                            if (actionRegistry.sequencesFor("list-up").indexOf(keyName) >= 0) {
                                if (currentIndex <= 0)
                                    localSearchField.forceActiveFocus()
                                else
                                    currentIndex = Math.max(0, currentIndex - 1)
                                event.accepted = true
                            } else if (actionRegistry.sequencesFor("list-down")
                                       .indexOf(keyName) >= 0) {
                                currentIndex = Math.min(count - 1, currentIndex + 1)
                                event.accepted = true
                            } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                                if (currentIndex >= 0
                                        && currentIndex < root.backend.local_search_ids.length) {
                                    root.selectConversation(
                                        root.backend.local_search_ids[currentIndex])
                                    composer.forceActiveFocus()
                                    localSearchField.clear()
                                }
                                event.accepted = true
                            } else if (event.key === Qt.Key_Escape) {
                                if (localSearchField.text.length > 0)
                                    localSearchField.clear()
                                else
                                    root.closeHistory()
                                event.accepted = true
                            }
                        }
                        SmoothWheelHandler {
                            flickable: localSearchList
                        }
                        delegate: ItemDelegate {
                            id: searchResultDelegate
                            required property int index
                            required property string modelData
                            readonly property bool keyboardCurrent:
                                index === localSearchList.currentIndex
                                && (localSearchField.activeFocus || localSearchList.activeFocus)
                            width: localSearchList.width
                            highlighted: keyboardCurrent
                            hoverEnabled: true
                            Accessible.role: Accessible.ListItem
                            Accessible.name: qsTr("Conversation: %1").arg(modelData)
                            Accessible.description:
                                root.backend.local_search_excerpts[index]
                            background: Rectangle {
                                radius: theme.cornerRadius
                                color: searchResultDelegate.keyboardCurrent
                                    ? theme.selectedFill
                                    : (searchResultDelegate.hovered ? theme.hoverFill : "transparent")
                                border.width: searchResultDelegate.keyboardCurrent
                                             && theme.selectedBorderWidth > 0 ? theme.selectedBorderWidth : 0
                                border.color: theme.focusBorder
                            }
                            contentItem: ColumnLayout {
                                spacing: theme.spaceXs
                                Label {
                                    Layout.fillWidth: true
                                    text: modelData
                                    color: root.themeForeground
                                    elide: Text.ElideRight
                                    font.weight: Font.DemiBold
                                }
                                Label {
                                    Layout.fillWidth: true
                                    text: root.backend.local_search_excerpts[index]
                                    elide: Text.ElideRight
                                    maximumLineCount: 2
                                    wrapMode: Text.Wrap
                                    color: root.themeMuted
                                    font.pixelSize: root.fontSmall
                                }
                            }
                            onClicked: {
                                root.selectConversation(root.backend.local_search_ids[index])
                                localSearchField.clear()
                            }
                        }
                    }
                    ConversationHistoryLoadMore {
                        Layout.fillWidth: true
                        visible: localSearchField.text.trim().length === 0
                            && root.backend.conversation_history_has_more
                        hasMore: root.backend.conversation_history_has_more
                        loading: root.backend.conversation_history_loading
                        theme: root.appTheme
                        onLoadRequested: root.backend.loadMoreConversations(
                            root.backend.conversation_ids)
                    }
                    // Nothing saved yet: say so instead of an empty panel.
                    // Centered in the leftover space below the search row.
                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        visible: conversationList.listView.count === 0
                            && localSearchField.text.trim().length === 0
                            && !root.backend.busy
                        ColumnLayout {
                            anchors.centerIn: parent
                            width: parent.width
                            spacing: theme.spaceSm
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: qsTr("No conversations yet")
                                color: root.themeForeground
                                font.pixelSize: root.fontHeading
                                font.weight: Font.DemiBold
                            }
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: qsTr("Close this history and type your first message.")
                                color: root.themeMuted
                                font.pixelSize: root.fontBody
                            }
                            OButton {
                                Layout.alignment: Qt.AlignHCenter
                                Layout.topMargin: theme.spaceMd
                                theme: root.appTheme
                                bordered: true
                                text: qsTr("Start a conversation")
                                onClicked: root.closeHistory()
                            }
                        }
                    }
                    Label {
                        Layout.fillWidth: true
                        Layout.topMargin: theme.spaceMd
                        visible: localSearchField.text.trim().length > 0
                            && root.backend.local_search_query === localSearchField.text
                            && root.backend.local_search_titles.length === 0
                        text: qsTr("No matching local history")
                        color: root.themeMuted
                    }
                }
            }

            Rectangle {
                id: chatPanel
                Layout.fillWidth: true
                Layout.fillHeight: true
                color: root.themeBackground
                visible: chatMode.chatVisible
                ColumnLayout {
                    anchors.fill: parent
                    anchors.leftMargin: uiMetrics.spacing(28)
                    anchors.rightMargin: uiMetrics.spacing(28)
                    anchors.topMargin: uiMetrics.spacing(16)
                    anchors.bottomMargin: uiMetrics.spacing(20)
                    spacing: uiMetrics.spacing(12)

                    // Empty conversation: a quiet welcome centered in the space
                    // above the composer. It takes only the leftover height so
                    // the composer card always keeps its natural size.
                    Item {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.minimumHeight: 0
                        visible: root.backend.message_lines.length === 0
                        ColumnLayout {
                            anchors.centerIn: parent
                            width: Math.min(640, parent.width)
                            spacing: theme.spaceMd
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                text: root.backend.active_conversation_id.length > 0
                                       ? qsTr("What's on your mind?") : qsTr("Start a conversation")
                                color: root.themeForeground
                                font.pixelSize: root.fontDisplay
                                font.weight: Font.DemiBold
                            }
                            Label {
                                Layout.alignment: Qt.AlignHCenter
                                Layout.maximumWidth: 560
                                horizontalAlignment: Text.AlignHCenter
                                wrapMode: Text.Wrap
                                text: root.backend.active_profile_id.length > 0
                                       ? qsTr("Type below. The keys at the bottom of the window do the rest.")
                                       : qsTr("Add a provider under Settings before the first message.")
                                color: root.themeMuted
                                font.pixelSize: root.fontBody
                            }
                        }
                    }

                    KeyboardTranscript {
                        id: messageTranscript
                        metrics: uiMetrics
                        theme: root.appTheme
                        reasoningExpandedByDefault: savedSettings.expandReasoningByDefault
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        Layout.minimumHeight: 0
                        visible: root.backend.message_lines.length > 0
                        messageLines: root.backend.message_lines
                        messageRoles: root.backend.message_roles
                        streamingText: root.backend.streaming_text
                        conversationId: root.backend.active_conversation_id
                        foreground: root.themeForeground
                        surface: root.themeSurface
                        surfaceAlt: root.themeSurfaceAlt
                        accent: root.themeAccent
                        busy: root.backend.busy
                        canNavigatePreviousBranch:
                            root.backend.can_navigate_previous_branch
                        canNavigateNextBranch: root.backend.can_navigate_next_branch
                        branchAvailability: function(messageIndex, direction) {
                            return !root.backend.busy
                                && root.backend.canNavigateBranchAtMessage(
                                    messageIndex, direction)
                        }
                        upShortcuts: actionRegistry.sequencesFor("list-up")
                        downShortcuts: actionRegistry.sequencesFor("list-down")
                        leftShortcuts: actionRegistry.sequencesFor("previous-branch")
                        rightShortcuts: actionRegistry.sequencesFor("next-branch")
                        editShortcuts: actionRegistry.sequencesFor("edit-message")
                        regenerateShortcuts: actionRegistry.sequencesFor("regenerate-message")
                        toggleSourcesShortcuts: actionRegistry.sequencesFor("toggle-sources")
                        scrollLineUpShortcuts: actionRegistry.sequencesFor("scroll-line-up")
                        scrollLineDownShortcuts: actionRegistry.sequencesFor("scroll-line-down")
                        scrollHalfPageUpShortcuts: actionRegistry.sequencesFor("scroll-half-page-up")
                        scrollHalfPageDownShortcuts: actionRegistry.sequencesFor("scroll-half-page-down")
                        scrollPageUpShortcuts: actionRegistry.sequencesFor("scroll-page-up")
                        scrollPageDownShortcuts: actionRegistry.sequencesFor("scroll-page-down")
                        onEditRequested: function(messageIndex) {
                            root.backend.prepareUserEdit(messageIndex)
                        }
                        onRegenerateRequested: function(messageIndex) {
                            root.backend.prepareAssistantRegeneration(
                                messageIndex,
                                searchToggle.checked,
                                inferenceRouteSelector.currentText === "Open WebUI")
                        }
                        onBranchRequested: function(direction, messageIndex) {
                            root.backend.navigateBranchAtMessage(messageIndex, direction)
                        }
                    }

                    RowLayout {
                        Layout.alignment: Qt.AlignHCenter
                        visible: root.backend.branch_navigation_label.length > 0
                        OIconButton {
                            theme: root.appTheme
                            glyph: "\u2039"
                            label: qsTr("Previous response branch")
                            enabled: root.backend.can_navigate_previous_branch && !root.backend.busy
                            onClicked: root.backend.navigateActiveBranch(-1)
                        }
                        Label {
                            text: root.backend.branch_navigation_label
                            color: root.themeMuted
                            font.pixelSize: root.fontSmall
                        }
                        OIconButton {
                            theme: root.appTheme
                            glyph: "\u203A"
                            label: qsTr("Next response branch")
                            enabled: root.backend.can_navigate_next_branch && !root.backend.busy
                            onClicked: root.backend.navigateActiveBranch(1)
                        }
                    }

                    // Composer card: route/model controls on top, the text area
                    // in the middle, actions at the right. One surface instead
                    // of three loose rows, so the chat gets the vertical space.
                    Rectangle {
                        id: composerCard
                        Layout.fillWidth: true
                        Layout.topMargin: theme.spaceSm
                        radius: theme.cornerRadius
                        color: theme.normalFill
                        border.width: composer.activeFocus ? theme.focusBorderWidth : theme.normalBorderWidth
                        border.color: composer.activeFocus ? theme.focusBorder : theme.normalBorder
                        // Size from the content so the card never collapses or
                        // overlaps the hint below it.
                        // Height follows the content; width comes from the layout.
                        // Reads the column's implicit size, which depends only on
                        // its rows' implicit sizes (not on its own geometry), so
                        // there is no loop through the anchored fill.
                        implicitHeight: composerColumn.implicitHeight + 2 * border.width

                        ColumnLayout {
                            id: composerColumn
                            // Top/left/right anchored with the card's width; the
                            // height is the column's implicitHeight, which the
                            // card reads. Anchoring the bottom as well would
                            // make the card's height depend on itself.
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.top: parent.top
                            anchors.margins: composerCard.border.width
                            height: implicitHeight
                            spacing: 0

                            RowLayout {
                                Layout.fillWidth: true
                                Layout.leftMargin: theme.controlPaddingX
                                Layout.rightMargin: theme.controlPaddingX
                                Layout.topMargin: theme.spaceSm
                                spacing: theme.spaceSm

                                OComboBox {
                                    id: inferenceRouteSelector
                                    Layout.preferredWidth: 118
                                    theme: root.appTheme
                                    Accessible.name: qsTr("Inference route")
                                    model: ["Direct", "Open WebUI"]
                                    currentIndex: root.backend.inference_route === "Open WebUI" ? 1 : 0
                                    enabled: !root.backend.busy
                                    onActivated: {
                                        root.backend.inference_route = currentText
                                        searchToggle.checked = false
                                    }
                                }
                                DirectModelSelector {
                                    id: directModelSelector
                                    Layout.preferredWidth: 260
                                    Layout.maximumWidth: 360
                                    theme: root.appTheme
                                    visible: root.backend.inference_route !== "Open WebUI"
                                    enabled: !root.backend.busy && root.backend.model_names.length > 0
                                    modelNames: root.backend.model_names
                                    selectedModel: root.backend.selected_model
                                    onModelSelected: function(modelId) {
                                        root.backend.selected_model = modelId
                                    }
                                }
                                OComboBox {
                                    id: openWebUiModelSelector
                                    Layout.preferredWidth: 220
                                    theme: root.appTheme
                                    Accessible.name: qsTr("Open WebUI model")
                                    visible: root.backend.inference_route === "Open WebUI"
                                    enabled: !root.backend.busy && root.backend.openwebui_model_names.length > 0
                                    model: root.backend.openwebui_model_names
                                    currentIndex: root.backend.openwebui_model_names.indexOf(
                                        root.backend.selected_openwebui_model)
                                    onActivated: root.backend.selected_openwebui_model = currentText
                                }
                                // Fills the free width and shrinks (elides) before it can
                                // widen the composer. Only the Open WebUI route needs a
                                // hint here: it explains a disabled Send. The Search
                                // checkbox explains itself in its tooltip.
                                Label {
                                    Layout.fillWidth: true
                                    Layout.minimumWidth: 0
                                    horizontalAlignment: Text.AlignRight
                                    text: qsTr("Needs a Synced conversation and a model")
                                    color: root.themeUrgent
                                    font.pixelSize: root.fontSmall
                                    elide: Text.ElideRight
                                    visible: root.backend.active_conversation_id.length > 0
                                        && inferenceRouteSelector.currentText === "Open WebUI"
                                        && (root.backend.sync_policy !== "Synced"
                                            || root.backend.selected_openwebui_model.length === 0)
                                }
                                Item {
                                    Layout.fillWidth: true
                                    Layout.minimumWidth: 0
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                visible: root.backend.attachment_names.length > 0
                                    || root.backend.attachment_status.length > 0
                                Layout.leftMargin: theme.controlPaddingX
                                Layout.rightMargin: theme.controlPaddingX
                                Layout.topMargin: theme.spaceXs
                                Label {
                                    Layout.fillWidth: true
                                    text: root.backend.attachment_names.length > 0
                                        ? qsTr("Attachments: ") + root.backend.attachment_names.join(", ")
                                        : root.backend.attachment_status
                                    color: root.themeMuted
                                    font.pixelSize: root.fontSmall
                                    elide: Text.ElideMiddle
                                }
                                OButton {
                                    theme: root.appTheme
                                    flat: true
                                    text: qsTr("Clear")
                                    visible: root.backend.attachment_names.length > 0
                                    enabled: !root.backend.busy
                                    onClicked: root.backend.clearTextAttachments()
                                }
                            }

                            RowLayout {
                                Layout.fillWidth: true
                                Layout.leftMargin: theme.spaceXs
                                Layout.rightMargin: theme.spaceSm
                                Layout.topMargin: theme.spaceXs
                                Layout.bottomMargin: theme.spaceSm
                                spacing: theme.spaceSm

                                OCheckBox {
                                    id: searchToggle
                                    theme: root.appTheme
                                    text: qsTr("Search")
                                    Accessible.name: qsTr("Use web search for this turn")
                                    enabled: searchTogglePolicy.toggleEnabled
                                    ToolTip.visible: hovered
                                    ToolTip.delay: 500
                                    ToolTip.text: searchTogglePolicy.tooltipText
                                }
                                OIconButton {
                                    theme: root.appTheme
                                    glyph: "\uF0C6"
                                    label: qsTr("Attach text file (%1)").arg(actionRegistry.bindingText("attach"))
                                    enabled: !root.backend.busy
                                        && root.backend.active_conversation_id.length > 0
                                    onClicked: textAttachmentDialog.open()
                                }
                                OTextArea {
                                    id: composer
                                    Layout.fillWidth: true
                                    Layout.minimumWidth: 120
                                    Layout.preferredWidth: 400
                                    theme: root.appTheme
                                    // The card is the field: no second frame inside it.
                                    padX: theme.spaceSm
                                    padY: theme.spaceSm
                                    // Grow with the text up to a cap, then scroll.
                                    // Sized from the text metrics rather than
                                    // contentHeight, which would loop while the
                                    // width is still being laid out.
                                    Layout.preferredHeight: Math.min(
                                        220, Math.max(theme.controlHeight,
                                            Math.max(1, lineCount) * (font.pixelSize + 4)
                                            + topPadding + bottomPadding))
                                    enabled: !root.backend.busy
                                    placeholderText: qsTr("Ask anything\u2026")
                                    background: Item {}
                                    Keys.onPressed: function(event) {
                                        const route = editorRouter.route(
                                            event.key, event.modifiers,
                                            actionRegistry.sequencesFor("send")[0] || "Enter")
                                        if (route === "send") {
                                            if (!root.backend.busy && composer.text.trim().length > 0) {
                                                root.persistActiveComposerDraft()
                                                root.backend.sendMessage(
                                                    composer.text,
                                                    searchToggle.checked,
                                                    inferenceRouteSelector.currentText === "Open WebUI",
                                                    false)
                                                event.accepted = true
                                            }
                                        } else if (route === "leave-editor") {
                                            composer.focus = false
                                            event.accepted = true
                                        } else if (event.key === Qt.Key_Slash
                                                   && event.modifiers === Qt.NoModifier
                                                   && composer.text.length === 0) {
                                            // A focused text input consumes printable keys
                                            // before window shortcuts, so the "/"
                                            // history chord is handled right here.
                                            root.openLocalSearch()
                                            event.accepted = true
                                        } else if (event.key === Qt.Key_I
                                                   && event.modifiers === Qt.ControlModifier) {
                                            event.accepted = false
                                        }
                                    }
                                }
                                OButton {
                                    theme: root.appTheme
                                    flat: true
                                    text: qsTr("Cancel edit")
                                    visible: root.backend.edit_source_message_id.length > 0
                                    onClicked: {
                                        root.backend.edit_source_message_id = ""
                                        root.backend.edit_draft = ""
                                        composer.clear()
                                    }
                                }
                                OButton {
                                    theme: root.appTheme
                                    bordered: true
                                    text: qsTr("Stop")
                                    visible: root.backend.busy && root.backend.can_cancel
                                    onClicked: root.backend.cancelGeneration()
                                }
                                OButton {
                                    theme: root.appTheme
                                    primary: true
                                    text: root.backend.edit_source_message_id.length > 0
                                        ? qsTr("Resubmit") : qsTr("Send")
                                    // A draft (no conversation yet) is sendable:
                                    // the backend creates the conversation on send.
                                    enabled: !root.backend.busy
                                        && composer.text.trim().length > 0
                                        && (searchToggle.checked
                                            ? searchTogglePolicy.toggleEnabled
                                            : inferenceRouteSelector.currentText === "Open WebUI"
                                                ? root.backend.sync_policy === "Synced"
                                                    && root.backend.active_openwebui_instance_id.length > 0
                                                    && root.backend.selected_openwebui_model.length > 0
                                                : root.backend.active_profile_id.length > 0)
                                    onClicked: root.submitComposer()
                                }
                            }
                        }
                        Behavior on border.color { ColorAnimation { duration: 120 } }
                    }

                    // Keycap legend for the main chords, always visible and
                    // quiet, like the Omarchy bar's own hints.
                    Row {
                        Layout.fillWidth: true
                        Layout.topMargin: theme.spaceSm
                        spacing: theme.spaceLg
                        KeyHint { theme: root.appTheme; key: actionRegistry.bindingText("send"); label: qsTr("send") }
                        KeyHint { theme: root.appTheme; key: "Shift+" + actionRegistry.bindingText("send"); label: qsTr("newline") }
                        KeyHint { theme: root.appTheme; key: actionRegistry.bindingText("focus-search"); label: qsTr("history") }
                        KeyHint { theme: root.appTheme; key: actionRegistry.bindingText("new-conversation"); label: qsTr("new chat") }
                        KeyHint { theme: root.appTheme; key: actionRegistry.bindingText("show-palette"); label: qsTr("all shortcuts") }
                    }
                }
            }

            Rectangle {
                id: settingsPanel
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: root.settingsVisible
                color: root.themeBackground

                ScrollView {
                    id: settingsScroll
                    anchors.fill: parent
                    anchors.margins: uiMetrics.spacing(28)
                    clip: true

                    ColumnLayout {
                        width: settingsScroll.availableWidth
                        spacing: uiMetrics.spacing(16)

                        SmoothWheelHandler {
                            flickable: settingsScroll.contentItem
                        }

                        Label {
                            text: qsTr("Settings")
                            color: root.themeForeground
                            font.pixelSize: root.fontDisplay
                            font.weight: Font.DemiBold
                        }

                        GroupBox {
                            Layout.fillWidth: true
                            title: qsTr("Appearance")
                            ColumnLayout {
                                anchors.fill: parent
                                spacing: uiMetrics.spacing(8)
                                RowLayout {
                                    Layout.fillWidth: true
                                    Label {
                                        Layout.fillWidth: true
                                        text: qsTr("Layout density")
                                        color: root.themeForeground
                                    }
                                    OComboBox {
                                        id: densitySelector
                                        theme: root.appTheme
                                        model: [qsTr("Comfortable"), qsTr("Compact")]
                                        currentIndex: savedSettings.uiDensity === "compact" ? 1 : 0
                                        onActivated: root.setUiDensity(
                                            currentIndex === 1 ? "compact" : "comfortable")
                                    }
                                }
                                Label {
                                    Layout.fillWidth: true
                                    text: qsTr("Comfortable uses more breathing room. Compact reduces spacing while keeping Omarchy colors and text sizes.")
                                    color: root.themeMuted
                                    wrapMode: Text.Wrap
                                }
                            }
                        }

                        GroupBox {
                            Layout.fillWidth: true
                            title: qsTr("Transcript")
                            ColumnLayout {
                                anchors.fill: parent
                                spacing: uiMetrics.spacing(8)
                                OCheckBox {
                                    theme: root.appTheme
                                    text: qsTr("Expand reasoning by default")
                                    checked: savedSettings.expandReasoningByDefault
                                    onToggled: savedSettings.expandReasoningByDefault = checked
                                }
                                Label {
                                    Layout.fillWidth: true
                                    text: qsTr("Reasoning stays collapsed for each answer unless you expand it or change this preference.")
                                    color: root.themeMuted
                                    wrapMode: Text.Wrap
                                }
                            }
                        }

                        GroupBox {
                            Layout.fillWidth: true
                            title: qsTr("Keyboard shortcuts")
                            ColumnLayout {
                                anchors.fill: parent
                                Label {
                                    Layout.fillWidth: true
                                    text: qsTr("Enter a key chord or choose Record and press it. Conflicting and text-editing shortcuts are rejected.")
                                    color: root.themeMuted
                                    wrapMode: Text.Wrap
                                }
                                Repeater {
                                    model: actionRegistry.definitions
                                    delegate: RowLayout {
                                        required property var modelData
                                        Layout.fillWidth: true
                                        Label {
                                            Layout.preferredWidth: 260
                                            text: modelData.label
                                            color: root.themeForeground
                                            wrapMode: Text.Wrap
                                        }
                                        OTextField {
                                            id: shortcutBindingField
                                            theme: root.appTheme
                                            Layout.fillWidth: true
                                            text: actionRegistry.bindingText(modelData.id)
                                            Accessible.name: qsTr("Shortcut for ") + modelData.label
                                            placeholderText: qsTr("Key chord")
                                            onEditingFinished: {
                                                if (root.recordingShortcutActionId === modelData.id)
                                                    return
                                                if (actionRegistry.setBinding(modelData.id, text))
                                                    text = actionRegistry.bindingText(modelData.id)
                                            }
                                            Keys.onPressed: function(event) {
                                                if (root.recordingShortcutActionId !== modelData.id)
                                                    return
                                                if (event.key === Qt.Key_Escape) {
                                                    root.recordingShortcutActionId = ""
                                                    event.accepted = true
                                                    return
                                                }
                                                const chord = actionRegistry.chordFromEvent(event)
                                                if (chord.length > 0) {
                                                    if (actionRegistry.setBinding(modelData.id, chord)) {
                                                        text = actionRegistry.bindingText(modelData.id)
                                                        root.recordingShortcutActionId = ""
                                                    }
                                                    event.accepted = true
                                                }
                                            }
                                        }
                                        OButton {
                                            theme: root.appTheme
                                            flat: true
                                            text: root.recordingShortcutActionId === modelData.id
                                                ? qsTr("Press a key…") : qsTr("Record")
                                            Accessible.name: qsTr("Record shortcut for ") + modelData.label
                                            onClicked: {
                                                root.recordingShortcutActionId = modelData.id
                                                shortcutBindingField.forceActiveFocus()
                                            }
                                        }
                                        OButton {
                                            theme: root.appTheme
                                            flat: true
                                            text: qsTr("Reset")
                                            Accessible.name: qsTr("Reset shortcut for ") + modelData.label
                                            onClicked: {
                                                if (actionRegistry.resetBinding(modelData.id))
                                                    shortcutBindingField.text =
                                                        actionRegistry.bindingText(modelData.id)
                                            }
                                        }
                                    }
                                }
                                RowLayout {
                                    OButton {
                                        theme: root.appTheme
                                        flat: true
                                        text: qsTr("Reset all shortcuts")
                                        onClicked: actionRegistry.resetAll()
                                    }
                                    Label {
                                        Layout.fillWidth: true
                                        visible: actionRegistry.errorMessage.length > 0
                                        text: actionRegistry.errorMessage
                                        color: root.themeUrgent
                                        wrapMode: Text.Wrap
                                    }
                                }
                            }
                        }

                        GroupBox {
                            Layout.fillWidth: true
                            title: qsTr("Omarchy integration")
                            ColumnLayout {
                                anchors.fill: parent
                                OCheckBox {
                                    id: barClickRestoresFloatingCheckBox
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    text: qsTr("Bar icon returns a popped-out window to floating mode")
                                    checked: savedSettings.barClickRestoresFloating
                                    enabled: root.backend.omarchy_integration_enabled
                                    onToggled: root.setBarClickRestoresFloating(checked)
                                }
                                Label {
                                    Layout.fillWidth: true
                                    text: root.backend.omarchy_integration_enabled
                                        ? qsTr("Off: the bar hides/shows the normal window after Pop out. On: the bar returns it to the anchored floating view.")
                                        : qsTr("Window controls are available when running in an Omarchy/Hyprland session.")
                                    color: root.themeMuted
                                    wrapMode: Text.Wrap
                                }
                            }
                        }

                        GroupBox {
                            Layout.fillWidth: true
                            title: qsTr("Conversation privacy")
                            ColumnLayout {
                                anchors.fill: parent
                                OComboBox {
                                    id: syncPolicySelector
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    model: [qsTr("Local Only"), qsTr("Synced"), qsTr("Temporary")]
                                    currentIndex: root.backend.sync_policy === "Synced" ? 1
                                        : root.backend.sync_policy === "Temporary" ? 2 : 0
                                    enabled: root.backend.active_conversation_id.length > 0
                                        && root.backend.sync_status !== "Remote deleted"
                                        && !root.backend.busy
                                    onActivated: {
                                        if (currentText === "Temporary"
                                                && root.backend.sync_policy !== "Temporary") {
                                            root.pendingTemporaryConversationId =
                                                root.backend.active_conversation_id
                                            temporaryPolicyConfirmation.open()
                                        } else {
                                            root.backend.setConversationSyncPolicy(
                                                root.backend.active_conversation_id, currentText)
                                        }
                                    }
                                }
                                Label {
                                    Layout.fillWidth: true
                                    text: root.backend.sync_status
                                    color: root.themeMuted
                                    wrapMode: Text.Wrap
                                }
                                OButton {
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    visible: root.backend.sync_status === "Conflict"
                                        && root.backend.active_conversation_id.length > 0
                                    text: qsTr("Upload as new remote copy…")
                                    onClicked: {
                                        root.pendingConflictConversationId =
                                            root.backend.active_conversation_id
                                        conflictRecoveryConfirmation.open()
                                    }
                                }
                                OButton {
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    visible: root.backend.sync_status === "Remote deleted"
                                        && root.backend.active_conversation_id.length > 0
                                    enabled: !root.backend.busy
                                    text: qsTr("Restore local copy")
                                    onClicked: root.backend.restoreRemoteDeletedConversation(
                                        root.backend.active_conversation_id)
                                }
                                OButton {
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    visible: root.backend.sync_status === "Remote deleted"
                                        && root.backend.active_conversation_id.length > 0
                                    enabled: !root.backend.busy
                                    text: qsTr("Permanently remove local copy…")
                                    onClicked: {
                                        root.pendingRemoteDeletionConversationId =
                                            root.backend.active_conversation_id
                                        remoteDeletionRemovalConfirmation.open()
                                    }
                                }
                            }
                        }

                        GroupBox {
                            Layout.fillWidth: true
                            title: qsTr("Inference provider")
                            ColumnLayout {
                                anchors.fill: parent
                                OTextField {
                                    id: providerNameInput
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Provider name")
                                    text: root.backend.provider_name
                                    onTextEdited: root.backend.provider_name = text
                                }
                                OTextField {
                                    id: providerBaseUrlInput
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("OpenAI-compatible base URL")
                                    text: root.backend.provider_base_url
                                    onTextEdited: root.backend.provider_base_url = text
                                }
                                OTextField {
                                    id: modelInput
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Default model ID")
                                    text: root.backend.selected_model
                                    onTextEdited: root.backend.selected_model = text
                                }
                                OComboBox {
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    visible: root.backend.model_names.length > 0
                                    model: root.backend.model_names
                                    onActivated: {
                                        modelInput.text = currentText
                                        root.backend.selected_model = currentText
                                    }
                                }
                                OTextField {
                                    id: apiKeyInput
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("API key (stored in Secret Service)")
                                    echoMode: TextInput.Password
                                }
                                OButton {
                                    theme: root.appTheme
                                    bordered: true
                                    Layout.fillWidth: true
                                    text: qsTr("Save and discover models")
                                    enabled: !root.backend.busy
                                    onClicked: {
                                        root.backend.saveProviderProfile(
                                            providerNameInput.text,
                                            providerBaseUrlInput.text,
                                            modelInput.text,
                                            apiKeyInput.text)
                                        apiKeyInput.clear()
                                    }
                                }
                            }
                        }

                        GroupBox {
                            Layout.fillWidth: true
                            title: qsTr("Open WebUI sync")
                            ColumnLayout {
                                anchors.fill: parent
                                OComboBox {
                                    id: syncInstanceSelector
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    visible: root.backend.openwebui_instance_names.length > 0
                                    model: root.backend.openwebui_instance_names
                                    currentIndex: root.backend.openwebui_instance_ids.indexOf(
                                        root.backend.active_openwebui_instance_id)
                                    onActivated: {
                                        root.backend.active_openwebui_instance_id =
                                            root.backend.openwebui_instance_ids[index]
                                        root.backend.openwebui_instance_name = currentText
                                        root.backend.openwebui_base_url =
                                            root.backend.openwebui_instance_urls[index]
                                        root.backend.refreshOpenWebUiCapabilities(
                                            root.backend.active_openwebui_instance_id)
                                        searchToggle.checked = false
                                    }
                                }
                                OTextField {
                                    id: syncInstanceName
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Instance name")
                                    text: root.backend.openwebui_instance_name
                                    onTextEdited: root.backend.openwebui_instance_name = text
                                }
                                OTextField {
                                    id: syncBaseUrl
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Open WebUI URL")
                                    text: root.backend.openwebui_base_url
                                    onTextEdited: root.backend.openwebui_base_url = text
                                }
                                OComboBox {
                                    id: syncAuthMode
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    model: [qsTr("API key"), qsTr("Password")]
                                }
                                OTextField {
                                    id: syncEmail
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    visible: syncAuthMode.currentText === "Password"
                                    placeholderText: qsTr("Account email")
                                }
                                OTextField {
                                    id: syncSecret
                                    theme: root.appTheme
                                    Layout.fillWidth: true
                                    placeholderText: syncAuthMode.currentText === "Password"
                                        ? qsTr("Account password (stored in Secret Service)")
                                        : qsTr("API key (stored in Secret Service)")
                                    echoMode: TextInput.Password
                                }
                                OButton {
                                    theme: root.appTheme
                                    bordered: true
                                    Layout.fillWidth: true
                                    text: qsTr("Save and connect")
                                    enabled: !root.backend.busy
                                    onClicked: {
                                        root.backend.saveOpenWebUiInstance(
                                            syncInstanceName.text,
                                            syncBaseUrl.text,
                                            syncAuthMode.currentText,
                                            syncEmail.text,
                                            syncSecret.text)
                                        syncSecret.clear()
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Connections {
        target: root.backend
        function onConversation_titlesChanged() { root.completeSmokeWhenReady() }
        function onActive_conversation_idChanged() {
            composerDraftLifecycle.activateConversation(
                root.backend.active_conversation_id)
            root.backend.edit_source_message_id = ""
            root.backend.edit_draft = ""
            root.backend.failed_draft = ""
            root.backend.regeneration_source_message_id = ""
            root.completeSmokeWhenReady()
        }
        function onActive_profile_idChanged() { root.completeSmokeWhenReady() }
        function onModel_namesChanged() { root.completeSmokeWhenReady() }
        function onMessage_linesChanged() { root.completeSmokeWhenReady() }
        function onBusyChanged() {
            root.completeSmokeWhenReady()
            if (!root.backend.busy)
                Qt.callLater(root.focusComposerWhenReady)
        }
        function onSync_policyChanged() { if (root.backend.sync_policy !== "Synced") searchToggle.checked = false }
        function onWeb_search_availableChanged() {
            if (root.backend.web_search_capability_known
                    && !root.backend.web_search_available)
                searchToggle.checked = false
        }
        function onWeb_search_capability_knownChanged() {
            if (root.backend.web_search_capability_known
                    && !root.backend.web_search_available)
                searchToggle.checked = false
        }
        function onEdit_draftChanged() {
            if (root.backend.edit_source_message_id.length > 0) {
                composer.text = root.backend.edit_draft
                composer.forceActiveFocus()
            }
        }
        function onFailed_draftChanged() {
            if (root.backend.failed_draft.length > 0) {
                composer.text = root.backend.failed_draft
                composer.forceActiveFocus()
            }
        }
        function onCompletion_serialChanged() {
            composerDraftLifecycle.clearAfterSuccessfulSend()
            searchToggle.checked = false
        }
    }

    onClosing: root.persistActiveComposerDraft()

    // The empty window opens ready to type: focus the composer as soon as the
    // first history load finishes (or fails), unless a view that owns focus
    // (history, settings) is open.
    function focusComposerWhenReady() {
        if (!chatMode.chatVisible || root.backend.busy)
            return
        composer.forceActiveFocus()
    }

    function initializeApplication() {
        try {
            const persistedShortcuts = JSON.parse(savedSettings.shortcutOverrides)
            if (persistedShortcuts && typeof persistedShortcuts === "object"
                    && !Array.isArray(persistedShortcuts)) {
                Object.keys(persistedShortcuts).forEach(function(actionId) {
                    actionRegistry.setBinding(actionId, persistedShortcuts[actionId])
                })
            }
        } catch (error) {
            actionRegistry.errorMessage = qsTr("Saved shortcut settings were invalid; defaults are active.")
        }
        root.shortcutSettingsLoaded = true
        root.backend.bar_click_restores_floating =
            savedSettings.barClickRestoresFloating
        root.backend.reloadOmarchyTheme()

        if (Qt.application.arguments.includes("--smoke-settings-write")
                || Qt.application.arguments.includes("--smoke-settings-read")
                || Qt.application.arguments.includes("--smoke-title-wrap")
                || Qt.application.arguments.includes("--smoke-defaults-configured")
                || Qt.application.arguments.includes("--smoke-defaults-unconfigured"))
            return

        root.backend.startOmarchyIpc()
        if (Qt.application.arguments.includes("--smoke-presentation"))
            return
        root.backend.loadOpenWebUiSettings()
        if (Qt.application.arguments.includes("--smoke-test")
                && !Qt.application.arguments.includes("--smoke-draft-send")) {
            root.backend.createConversation("Smoke conversation")
        } else {
            root.backend.loadConversations()
        }
    }

    Timer {
        interval: 1
        repeat: false
        running: true
        onTriggered: root.initializeApplication()
    }
}
