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
    title: qsTr("Omarchy Chat")
    color: root.themeBackground
    property int presentationActivationCount: 0
    property bool settingsVisible: false
    property string pendingRemoteDeletionConversationId: ""
    property string pendingRenameConversationId: ""
    property string recordingShortcutActionId: ""
    property bool shortcutSettingsLoaded: false

    readonly property color themeBackground: root.backend.omarchy_theme_available
        ? root.backend.theme_background : "#17191f"
    readonly property color themeSurface: Qt.darker(themeBackground, 1.18)
    readonly property color themeSurfaceAlt: Qt.darker(themeBackground, 1.08)
    readonly property color themeForeground: root.backend.omarchy_theme_available
        ? root.backend.theme_foreground : "#f1f3f6"
    readonly property color themeAccent: root.backend.omarchy_theme_available
        ? root.backend.theme_accent : "#8ab4ff"
    readonly property color themeMuted: root.backend.omarchy_theme_available
        ? root.backend.theme_muted : "#aeb6c4"
    readonly property color themeUrgent: root.backend.omarchy_theme_available
        ? root.backend.theme_urgent : "#ff8b8b"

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

    Timer {
        interval: 2000
        repeat: true
        running: root.backend.omarchy_integration_enabled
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

    ShortcutRegistry {
        id: actionRegistry
        definitions: [
            ({ id: "list-up", label: qsTr("Move up in the conversation list"),
               group: qsTr("Navigation"), defaultShortcuts: ["Up", "k"],
               scope: "list", keywords: "previous conversation cursor" }),
            ({ id: "list-down", label: qsTr("Move down in the conversation list"),
               group: qsTr("Navigation"), defaultShortcuts: ["Down", "j"],
               scope: "list", keywords: "next conversation cursor" }),
            ({ id: "open-conversation", label: qsTr("Open selected conversation"),
               group: qsTr("Navigation"), defaultShortcuts: ["Enter"],
               scope: "list", keywords: "select chat" }),
            ({ id: "focus-list", label: qsTr("Focus conversation list or search results"),
               group: qsTr("Navigation"), defaultShortcuts: ["Ctrl+J", "Ctrl+K"],
               keywords: "focus sidebar" }),
            ({ id: "focus-composer", label: qsTr("Focus composer"),
               group: qsTr("Composer"), defaultShortcuts: ["i", "Ctrl+I"],
               scope: "focus", keywords: "write prompt message" }),
            ({ id: "focus-search", label: qsTr("Focus local history search"),
               group: qsTr("Navigation"), defaultShortcuts: ["/", "Ctrl+F"],
               scope: "focus", keywords: "find history" }),
            ({ id: "send", label: qsTr("Send message (Shift+Enter inserts a newline)"),
               group: qsTr("Composer"), defaultShortcuts: ["Enter"],
               scope: "composer", keywords: "submit" }),
            ({ id: "new-conversation", label: qsTr("New conversation"),
               group: qsTr("Conversations"), defaultShortcuts: ["Ctrl+N"],
               keywords: "create chat" }),
            ({ id: "rename", label: qsTr("Rename keyboard-cursor conversation"),
               group: qsTr("Conversations"), defaultShortcuts: ["F2"],
               keywords: "title" }),
            ({ id: "attach", label: qsTr("Attach text file"),
               group: qsTr("Composer"), defaultShortcuts: ["Ctrl+O"],
               keywords: "file upload" }),
            ({ id: "edit-message", label: qsTr("Edit focused user message"),
               group: qsTr("Messages"), defaultShortcuts: ["e"],
               scope: "transcript", keywords: "resubmit prompt" }),
            ({ id: "regenerate-message", label: qsTr("Regenerate focused assistant message"),
               group: qsTr("Messages"), defaultShortcuts: ["r"],
               scope: "transcript", keywords: "retry response" }),
            ({ id: "previous-branch", label: qsTr("Select previous branch at the focused row"),
               group: qsTr("Messages"), defaultShortcuts: ["Left"],
               scope: "transcript", keywords: "alternate response" }),
            ({ id: "next-branch", label: qsTr("Select next branch at the focused row"),
               group: qsTr("Messages"), defaultShortcuts: ["Right"],
               scope: "transcript", keywords: "alternate response" }),
            ({ id: "scroll-line-up", label: qsTr("Scroll transcript up a line"),
               group: qsTr("Navigation"), defaultShortcuts: ["h"],
               scope: "transcript", keywords: "read long message up" }),
            ({ id: "scroll-line-down", label: qsTr("Scroll transcript down a line"),
               group: qsTr("Navigation"), defaultShortcuts: ["l"],
               scope: "transcript", keywords: "read long message down" }),
            ({ id: "scroll-half-page-up", label: qsTr("Scroll transcript up half a page"),
               group: qsTr("Navigation"), defaultShortcuts: ["Ctrl+U"],
               scope: "transcript", keywords: "read long message up" }),
            ({ id: "scroll-half-page-down", label: qsTr("Scroll transcript down half a page"),
               group: qsTr("Navigation"), defaultShortcuts: ["Ctrl+D"],
               scope: "transcript", keywords: "read long message down" }),
            ({ id: "scroll-page-up", label: qsTr("Scroll transcript up a page"),
               group: qsTr("Navigation"), defaultShortcuts: ["PageUp"],
               scope: "transcript", keywords: "read long message up" }),
            ({ id: "scroll-page-down", label: qsTr("Scroll transcript down a page"),
               group: qsTr("Navigation"), defaultShortcuts: ["PageDown"],
               scope: "transcript", keywords: "read long message down" }),
            ({ id: "show-palette", label: qsTr("Open searchable action palette"),
               group: qsTr("App"), defaultShortcuts: ["?"], keywords: "help actions" }),
            ({ id: "settings", label: qsTr("Open settings"),
               group: qsTr("App"), defaultShortcuts: ["Ctrl+,"], keywords: "preferences" }),
            ({ id: "toggle-presentation", label: qsTr("Toggle window presentation"),
               group: qsTr("App"), defaultShortcuts: ["Ctrl+Shift+Space"],
               keywords: "show hide floating" }),
            ({ id: "stop", label: qsTr("Stop active generation"),
               group: qsTr("Composer"), defaultShortcuts: ["Escape"], keywords: "cancel" })
        ]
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
            } else if (definition.id === "rename") {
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
            } else if (definition.id === "previous-branch") {
                enabled = !backend.busy && hasConversation
                    && backend.canNavigateBranchAtMessage(messageIndex, -1)
                reason = enabled ? "" : qsTr("No previous branch is available")
            } else if (definition.id === "next-branch") {
                enabled = !backend.busy && hasConversation
                    && backend.canNavigateBranchAtMessage(messageIndex, 1)
                reason = enabled ? "" : qsTr("No next branch is available")
            } else if (definition.id === "send") {
                enabled = !backend.busy && hasConversation && composer.text.trim().length > 0
                reason = enabled ? "" : qsTr("Enter a message and select a conversation")
            } else if (definition.id === "stop") {
                enabled = backend.busy && backend.can_cancel
                reason = enabled ? "" : qsTr("No cancellable generation is active")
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
        case "focus-search": localSearchField.forceActiveFocus(); break
        case "focus-list": root.focusConversationListOrResults(); break
        case "new-conversation": root.createNewConversation(); break
        case "rename": root.openRenameDialog(root.cursorConversationId()); break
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

    function focusConversationListOrResults() {
        if (localSearchField.text.trim().length > 0 && localSearchList.count > 0) {
            if (localSearchList.currentIndex < 0)
                localSearchList.currentIndex = 0
            localSearchList.forceActiveFocus()
        } else {
            conversationList.listView.forceActiveFocus()
        }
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
        else if (remoteDeletionRemovalConfirmation.visible)
            remoteDeletionRemovalConfirmation.reject()
        else if (conflictRecoveryConfirmation.visible)
            conflictRecoveryConfirmation.reject()
        else if (temporaryPolicyConfirmation.visible)
            temporaryPolicyConfirmation.reject()
        else if (renameConversationDialog.visible)
            renameConversationDialog.reject()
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
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && !keyboardShortcutHelp.editorFocused
        onActivated: localSearchField.forceActiveFocus()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-search")[1] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && (!keyboardShortcutHelp.editorFocused || root.isComposerOrSearchFocused())
        onActivated: localSearchField.forceActiveFocus()
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-list")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && root.isComposerOrSearchFocused()
        onActivated: {
            if (localSearchField.activeFocus && localSearchList.count > 0) {
                localSearchList.currentIndex = Math.max(0, localSearchList.currentIndex)
                localSearchList.forceActiveFocus()
            } else {
                conversationList.listView.forceActiveFocus()
            }
        }
    }

    Shortcut {
        sequence: actionRegistry.sequencesFor("focus-list")[1] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !root.settingsVisible
            && root.isComposerOrSearchFocused()
        onActivated: {
            if (localSearchField.activeFocus && localSearchList.count > 0) {
                localSearchList.currentIndex = Math.max(0, localSearchList.currentIndex)
                localSearchList.forceActiveFocus()
            } else {
                conversationList.listView.forceActiveFocus()
            }
        }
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
        sequence: actionRegistry.sequencesFor("settings")[0] || ""
        context: Qt.WindowShortcut
        enabled: !keyboardShortcutHelp.popup.visible && !keyboardShortcutHelp.editorFocused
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
                    root.focusConversationListOrResults()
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
            }
            const row = conversationList.listView.itemAtIndex(0)
            if (!row)
                return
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

    Dialog {
        id: renameConversationDialog
        title: qsTr("Rename conversation")
        modal: true
        standardButtons: Dialog.Save | Dialog.Cancel
        onOpened: {
            const index = root.backend.conversation_ids.indexOf(
                root.pendingRenameConversationId)
            renameTitle.text = index >= 0 ? root.backend.conversation_titles[index] : ""
            renameTitle.forceActiveFocus()
        }
        onAccepted: root.backend.renameConversation(
            root.pendingRenameConversationId, renameTitle.text)
        contentItem: TextField {
            id: renameTitle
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
        implicitWidth: 420
        title: qsTr("Make conversation temporary?")
        modal: true
        standardButtons: Dialog.Ok | Dialog.Cancel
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
        implicitWidth: 420
        title: qsTr("Upload a new remote copy?")
        modal: true
        standardButtons: Dialog.Ok | Dialog.Cancel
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
        implicitWidth: 420
        title: qsTr("Permanently remove local copy?")
        modal: true
        standardButtons: Dialog.Ok | Dialog.Cancel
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

    function createNewConversation() {
        root.persistActiveComposerDraft()
        searchToggle.checked = root.backend.prepareNewConversation()
        root.backend.createConversation(qsTr("New conversation"))
    }

    function selectConversation(conversationId) {
        root.persistActiveComposerDraft()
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
            Layout.preferredHeight: uiMetrics.spacing(56)
            color: root.themeSurface

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: uiMetrics.spacing(20)
                anchors.rightMargin: uiMetrics.spacing(20)
                Label {
                    text: qsTr("Omarchy Chat")
                    color: root.themeForeground
                    font.pixelSize: 18
                    font.weight: Font.DemiBold
                }
                Item { Layout.fillWidth: true }
                Label {
                    Layout.maximumWidth: 460
                    text: root.backend.presentation_error.length > 0
                        ? root.backend.presentation_error : root.backend.status
                    color: root.backend.presentation_error.length > 0
                        || root.backend.status.startsWith("Error:")
                        ? root.themeUrgent : root.themeMuted
                    elide: Text.ElideRight
                }
                Button {
                    id: settingsButton
                    text: root.settingsVisible ? qsTr("Back") : qsTr("⚙ Settings")
                    Accessible.name: root.settingsVisible
                        ? qsTr("Return to chat") : qsTr("Open settings")
                    onClicked: root.toggleSettingsView()
                }
                Button {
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
                Layout.preferredWidth: uiMetrics.spacing(300)
                Layout.fillHeight: true
                color: root.themeSurfaceAlt
                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: uiMetrics.spacing(16)
                    spacing: uiMetrics.spacing(8)
                    Label {
                        text: qsTr("Conversations")
                        color: root.themeForeground
                        font.weight: Font.DemiBold
                    }
                    Button {
                        Layout.fillWidth: true
                        text: qsTr("＋  New conversation")
                        enabled: !root.backend.busy && root.backend.openwebui_settings_loaded
                        onClicked: {
                            root.createNewConversation()
                        }
                    }
                    Button {
                        Layout.fillWidth: true
                        text: qsTr("Rename conversation…")
                        enabled: !root.backend.busy
                            && root.backend.active_conversation_id.length > 0
                        onClicked: root.openRenameDialog(root.backend.active_conversation_id)
                    }
                    TextField {
                        id: localSearchField
                        Layout.fillWidth: true
                        Accessible.name: qsTr("Search local history")
                        placeholderText: qsTr("Search local history")
                        onTextEdited: localSearchDebounce.restart()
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
                        upShortcuts: actionRegistry.sequencesFor("list-up")
                        downShortcuts: actionRegistry.sequencesFor("list-down")
                        activeConversationId: root.backend.active_conversation_id
                        composerTarget: composer
                        foreground: root.themeForeground
                        muted: root.themeMuted
                        accent: root.themeAccent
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
                                && localSearchField.activeFocus
                            width: localSearchList.width
                            highlighted: keyboardCurrent
                            Accessible.role: Accessible.ListItem
                            Accessible.name: qsTr("Conversation: %1").arg(modelData)
                            Accessible.description:
                                root.backend.local_search_excerpts[index]
                            background: Rectangle {
                                radius: uiMetrics.radius(6)
                                color: searchResultDelegate.keyboardCurrent
                                    ? Qt.rgba(root.themeAccent.r, root.themeAccent.g,
                                              root.themeAccent.b, 0.12)
                                    : (searchResultDelegate.hovered
                                        ? Qt.rgba(root.themeAccent.r, root.themeAccent.g,
                                                  root.themeAccent.b, 0.06)
                                        : "transparent")
                                border.width: searchResultDelegate.keyboardCurrent ? 2 : 0
                                border.color: root.themeAccent
                            }
                            contentItem: ColumnLayout {
                                spacing: 3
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
                                    font.pixelSize: 11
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
                        onLoadRequested: root.backend.loadMoreConversations(
                            root.backend.conversation_ids)
                    }
                    Label {
                        Layout.fillWidth: true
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
                visible: !root.settingsVisible
                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: uiMetrics.spacing(28)
                    spacing: uiMetrics.spacing(16)

                    Label {
                        Layout.alignment: Qt.AlignHCenter
                        text: qsTr("Direct inference · Local-first history")
                        color: root.themeMuted
                        font.pixelSize: 16
                    }

                    KeyboardTranscript {
                        id: messageTranscript
                        metrics: uiMetrics
                        reasoningExpandedByDefault: savedSettings.expandReasoningByDefault
                        Layout.fillWidth: true
                        Layout.fillHeight: true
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
                        Button {
                            text: qsTr("‹")
                            Accessible.name: qsTr("Previous response branch")
                            enabled: root.backend.can_navigate_previous_branch && !root.backend.busy
                            onClicked: root.backend.navigateActiveBranch(-1)
                        }
                        Label {
                            text: root.backend.branch_navigation_label
                            color: root.themeMuted
                        }
                        Button {
                            text: qsTr("›")
                            Accessible.name: qsTr("Next response branch")
                            enabled: root.backend.can_navigate_next_branch && !root.backend.busy
                            onClicked: root.backend.navigateActiveBranch(1)
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        text: root.backend.status
                        color: root.themeMuted
                        visible: root.backend.message_lines.length === 0
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        ComboBox {
                            id: inferenceRouteSelector
                            Layout.preferredWidth: 150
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
                            Layout.preferredWidth: 210
                            visible: root.backend.inference_route !== "Open WebUI"
                            enabled: !root.backend.busy && root.backend.model_names.length > 0
                            modelNames: root.backend.model_names
                            selectedModel: root.backend.selected_model
                            onModelSelected: function(modelId) {
                                root.backend.selected_model = modelId
                            }
                        }
                        ComboBox {
                            id: openWebUiModelSelector
                            Layout.preferredWidth: 210
                            Accessible.name: qsTr("Open WebUI model")
                            visible: root.backend.inference_route === "Open WebUI"
                            enabled: !root.backend.busy && root.backend.openwebui_model_names.length > 0
                            model: root.backend.openwebui_model_names
                            currentIndex: root.backend.openwebui_model_names.indexOf(
                                root.backend.selected_openwebui_model)
                            onActivated: root.backend.selected_openwebui_model = currentText
                        }
                        CheckBox {
                            id: searchToggle
                            text: qsTr("Search")
                            Accessible.name: qsTr("Use web search for this turn")
                            enabled: searchTogglePolicy.toggleEnabled
                            ToolTip.visible: hovered
                            ToolTip.text: searchTogglePolicy.tooltipText
                        }
                        Label {
                            Layout.fillWidth: true
                            text: inferenceRouteSelector.currentText === "Open WebUI"
                                ? qsTr("Open WebUI inference requires a Synced conversation and selected model.")
                                : qsTr("Search requires Synced policy and Open WebUI Web Search support.")
                            color: root.themeMuted
                            visible: root.backend.active_conversation_id.length > 0
                                && (inferenceRouteSelector.currentText === "Open WebUI"
                                    ? root.backend.sync_policy !== "Synced"
                                        || root.backend.selected_openwebui_model.length === 0
                                    : !searchToggle.enabled)
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        visible: root.backend.attachment_names.length > 0
                            || root.backend.attachment_status.length > 0
                        Label {
                            Layout.fillWidth: true
                            text: root.backend.attachment_names.length > 0
                                ? qsTr("Attachments: ") + root.backend.attachment_names.join(", ")
                                : root.backend.attachment_status
                            color: root.themeMuted
                            elide: Text.ElideMiddle
                        }
                        Button {
                            text: qsTr("Clear")
                            visible: root.backend.attachment_names.length > 0
                            enabled: !root.backend.busy
                            onClicked: root.backend.clearTextAttachments()
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        Button {
                            text: qsTr("Attach text")
                            enabled: !root.backend.busy
                                && root.backend.active_conversation_id.length > 0
                            onClicked: textAttachmentDialog.open()
                        }
                        AutoGrowingTextArea {
                            id: composer
                            Layout.fillWidth: true
                            enabled: !root.backend.busy
                            placeholderText: qsTr("Ask anything…")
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
                                } else if (event.key === Qt.Key_I
                                           && event.modifiers === Qt.ControlModifier) {
                                    event.accepted = false
                                }
                            }
                        }
                        Button {
                            text: qsTr("Cancel edit")
                            visible: root.backend.edit_source_message_id.length > 0
                            onClicked: {
                                root.backend.edit_source_message_id = ""
                                root.backend.edit_draft = ""
                                composer.clear()
                            }
                        }
                        Button {
                            text: qsTr("Stop")
                            visible: root.backend.busy && root.backend.can_cancel
                            onClicked: root.backend.cancelGeneration()
                        }
                        Button {
                            text: root.backend.edit_source_message_id.length > 0
                                ? qsTr("Resubmit")
                                : qsTr("Send")
                            enabled: !root.backend.busy
                                && root.backend.active_conversation_id.length > 0
                                && (searchToggle.checked
                                    ? searchTogglePolicy.toggleEnabled
                                    : inferenceRouteSelector.currentText === "Open WebUI"
                                        ? root.backend.sync_policy === "Synced"
                                            && root.backend.active_openwebui_instance_id.length > 0
                                            && root.backend.selected_openwebui_model.length > 0
                                        : root.backend.active_profile_id.length > 0)
                            onClicked: {
                                root.persistActiveComposerDraft()
                                root.backend.sendMessage(
                                    composer.text,
                                    searchToggle.checked,
                                    inferenceRouteSelector.currentText === "Open WebUI",
                                    false)
                            }
                        }
                    }
                    Label {
                        Layout.fillWidth: true
                        text: qsTr("%1 sends · Shift+Enter inserts a line")
                            .arg(actionRegistry.bindingText("send"))
                        color: root.themeMuted
                        font.pixelSize: 12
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

                        Label {
                            text: qsTr("Settings")
                            color: root.themeForeground
                            font.pixelSize: 22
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
                                    ComboBox {
                                        id: densitySelector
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
                                CheckBox {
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
                                        TextField {
                                            id: shortcutBindingField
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
                                        Button {
                                            text: root.recordingShortcutActionId === modelData.id
                                                ? qsTr("Press a key…") : qsTr("Record")
                                            Accessible.name: qsTr("Record shortcut for ") + modelData.label
                                            onClicked: {
                                                root.recordingShortcutActionId = modelData.id
                                                shortcutBindingField.forceActiveFocus()
                                            }
                                        }
                                        Button {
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
                                    Button {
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
                                CheckBox {
                                    id: barClickRestoresFloatingCheckBox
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
                                ComboBox {
                                    id: syncPolicySelector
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
                                Button {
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
                                Button {
                                    Layout.fillWidth: true
                                    visible: root.backend.sync_status === "Remote deleted"
                                        && root.backend.active_conversation_id.length > 0
                                    enabled: !root.backend.busy
                                    text: qsTr("Restore local copy")
                                    onClicked: root.backend.restoreRemoteDeletedConversation(
                                        root.backend.active_conversation_id)
                                }
                                Button {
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
                                TextField {
                                    id: providerNameInput
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Provider name")
                                    text: root.backend.provider_name
                                    onTextEdited: root.backend.provider_name = text
                                }
                                TextField {
                                    id: providerBaseUrlInput
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("OpenAI-compatible base URL")
                                    text: root.backend.provider_base_url
                                    onTextEdited: root.backend.provider_base_url = text
                                }
                                TextField {
                                    id: modelInput
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Default model ID")
                                    text: root.backend.selected_model
                                    onTextEdited: root.backend.selected_model = text
                                }
                                ComboBox {
                                    Layout.fillWidth: true
                                    visible: root.backend.model_names.length > 0
                                    model: root.backend.model_names
                                    onActivated: {
                                        modelInput.text = currentText
                                        root.backend.selected_model = currentText
                                    }
                                }
                                TextField {
                                    id: apiKeyInput
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("API key (stored in Secret Service)")
                                    echoMode: TextInput.Password
                                }
                                Button {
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
                                ComboBox {
                                    id: syncInstanceSelector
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
                                TextField {
                                    id: syncInstanceName
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Instance name")
                                    text: root.backend.openwebui_instance_name
                                    onTextEdited: root.backend.openwebui_instance_name = text
                                }
                                TextField {
                                    id: syncBaseUrl
                                    Layout.fillWidth: true
                                    placeholderText: qsTr("Open WebUI URL")
                                    text: root.backend.openwebui_base_url
                                    onTextEdited: root.backend.openwebui_base_url = text
                                }
                                ComboBox {
                                    id: syncAuthMode
                                    Layout.fillWidth: true
                                    model: [qsTr("API key"), qsTr("Password")]
                                }
                                TextField {
                                    id: syncEmail
                                    Layout.fillWidth: true
                                    visible: syncAuthMode.currentText === "Password"
                                    placeholderText: qsTr("Account email")
                                }
                                TextField {
                                    id: syncSecret
                                    Layout.fillWidth: true
                                    placeholderText: syncAuthMode.currentText === "Password"
                                        ? qsTr("Account password (stored in Secret Service)")
                                        : qsTr("API key (stored in Secret Service)")
                                    echoMode: TextInput.Password
                                }
                                Button {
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
        function onBusyChanged() { root.completeSmokeWhenReady() }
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
        if (Qt.application.arguments.includes("--smoke-test")) {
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
