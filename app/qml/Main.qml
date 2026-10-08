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
    minimumWidth: 760
    minimumHeight: 520
    visible: root.backend.presentation_visible
    title: qsTr("Omarchy Chat")
    color: root.themeBackground
    property int presentationActivationCount: 0
    property bool settingsVisible: false
    property string pendingRemoteDeletionConversationId: ""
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

    Shortcut {
        sequence: "Ctrl+Shift+Space"
        onActivated: root.backend.toggleWindowPresentation()
    }
    property bool smokeProviderRequested: false
    property bool smokeMessageRequested: false
    property bool smokeRenameRequested: false
    property bool smokeSearchRequested: false
    property bool smokeTitleSeeded: false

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
            const row = conversationList.itemAtIndex(0)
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
                root.backend.reportSettingsSmoke(settingsPanel.visible && !chatPanel.visible)
            } else if (Qt.application.arguments.includes("--smoke-settings-read")) {
                root.backend.reportSettingsSmoke(false)
            } else {
                const initialSerial = root.backend.presentation_serial
                const initialActivations = root.presentationActivationCount
                root.backend.presentWindow()
                root.backend.presentWindow()
                if (root.visible && root.backend.presentation_serial === initialSerial + 2
                        && root.presentationActivationCount === initialActivations + 2)
                    root.backend.reportPresentationSmoke()
            }
            Qt.quit()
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
                root.backend.active_conversation_id)
            renameTitle.text = index >= 0 ? root.backend.conversation_titles[index] : ""
            renameTitle.forceActiveFocus()
        }
        onAccepted: root.backend.renameConversation(
            root.backend.active_conversation_id, renameTitle.text)
        contentItem: TextField {
            id: renameTitle
            placeholderText: qsTr("Conversation title")
            text: {
                const index = root.backend.conversation_ids.indexOf(
                    root.backend.active_conversation_id)
                return index >= 0 ? root.backend.conversation_titles[index] : ""
            }
            onAccepted: renameConversationDialog.accept()
        }
    }

    Dialog {
        id: temporaryPolicyConfirmation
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

    function toggleSettingsView() {
        settingsVisible = !settingsVisible
    }

    function setBarClickRestoresFloating(enabled) {
        savedSettings.barClickRestoresFloating = enabled
        backend.bar_click_restores_floating = enabled
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 56
            color: root.themeSurface

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 20
                anchors.rightMargin: 20
                Label {
                    text: qsTr("Omarchy Chat")
                    color: root.themeForeground
                    font.pixelSize: 18
                    font.weight: Font.DemiBold
                }
                Item { Layout.fillWidth: true }
                Label {
                    Layout.maximumWidth: 460
                    text: root.backend.status
                    color: root.backend.status.startsWith("Error:")
                        ? root.themeUrgent : root.themeMuted
                    elide: Text.ElideRight
                }
                Button {
                    id: settingsButton
                    text: root.settingsVisible ? qsTr("Back") : qsTr("⚙ Settings")
                    onClicked: root.toggleSettingsView()
                }
                Button {
                    visible: root.backend.omarchy_integration_enabled
                        && root.backend.presentation_mode === "anchored"
                    text: qsTr("Pop out")
                    onClicked: root.backend.popOutWindow()
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            Rectangle {
                Layout.preferredWidth: 300
                Layout.fillHeight: true
                color: root.themeSurfaceAlt
                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 16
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
                            searchToggle.checked = root.backend.prepareNewConversation()
                            root.backend.createConversation(qsTr("New conversation"))
                        }
                    }
                    Button {
                        Layout.fillWidth: true
                        text: qsTr("Rename conversation…")
                        enabled: !root.backend.busy
                            && root.backend.active_conversation_id.length > 0
                        onClicked: renameConversationDialog.open()
                    }
                    TextField {
                        id: localSearchField
                        Layout.fillWidth: true
                        placeholderText: qsTr("Search local history")
                        onTextEdited: localSearchDebounce.restart()
                    }
                    Timer {
                        id: localSearchDebounce
                        interval: 250
                        repeat: false
                        onTriggered: root.backend.searchConversations(localSearchField.text)
                    }
                    ListView {
                        id: conversationList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        visible: localSearchField.text.trim().length === 0
                        model: root.backend.conversation_titles
                        delegate: ItemDelegate {
                            required property int index
                            required property string modelData
                            property bool titleTextTruncated: titleTextLabel.truncated
                            property int titleLineCount: titleTextLabel.lineCount
                            width: conversationList.width
                            contentItem: RowLayout {
                                Label {
                                    id: titleTextLabel
                                    Layout.fillWidth: true
                                    text: modelData
                                    color: root.themeForeground
                                    wrapMode: Text.Wrap
                                    maximumLineCount: 2
                                }
                                Label {
                                    text: root.backend.conversation_sync_states.length > index
                                        ? root.backend.conversation_sync_states[index] : ""
                                    color: root.themeMuted
                                    font.pixelSize: 10
                                }
                            }
                            highlighted: root.backend.active_conversation_id === root.backend.conversation_ids[index]
                            onClicked: root.backend.selectConversation(root.backend.conversation_ids[index])
                        }
                    }
                    ListView {
                        id: localSearchList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        visible: localSearchField.text.trim().length > 0
                            && root.backend.local_search_query === localSearchField.text
                        model: root.backend.local_search_titles
                        delegate: ItemDelegate {
                            required property int index
                            required property string modelData
                            width: localSearchList.width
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
                                root.backend.selectConversation(root.backend.local_search_ids[index])
                                localSearchField.clear()
                            }
                        }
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
                    anchors.margins: 28
                    spacing: 16

                    Label {
                        Layout.alignment: Qt.AlignHCenter
                        text: qsTr("Direct inference · Local-first history")
                        color: root.themeMuted
                        font.pixelSize: 16
                    }

                    ListView {
                        id: messageList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        spacing: 12
                        model: root.backend.message_lines
                        delegate: ColumnLayout {
                            required property int index
                            required property string modelData
                            width: messageList.width
                            spacing: 4
                            Label {
                                Layout.fillWidth: true
                                text: modelData
                                textFormat: Text.RichText
                                color: root.themeForeground
                                wrapMode: Text.Wrap
                                linkColor: root.themeAccent
                                onLinkActivated: function(link) {
                                    if (link.startsWith("https://") || link.startsWith("http://"))
                                        Qt.openUrlExternally(link)
                                }
                                padding: 12
                                background: Rectangle {
                                    radius: 8
                                    color: index % 2 === 0 ? root.themeSurface
                                        : root.themeSurfaceAlt
                                }
                            }
                            Button {
                                Layout.alignment: Qt.AlignRight
                                visible: root.backend.message_roles[index] === "user"
                                enabled: visible && !root.backend.busy
                                text: qsTr("Edit & Resubmit")
                                onClicked: root.backend.prepareUserEdit(index)
                            }
                            Button {
                                Layout.alignment: Qt.AlignRight
                                visible: root.backend.message_roles[index] === "assistant"
                                enabled: visible && !root.backend.busy
                                text: qsTr("Regenerate")
                                onClicked: {
                                    root.backend.prepareAssistantRegeneration(
                                        index,
                                        searchToggle.checked,
                                        inferenceRouteSelector.currentText === "Open WebUI")
                                }
                            }
                        }
                    }

                    RowLayout {
                        Layout.alignment: Qt.AlignHCenter
                        visible: root.backend.branch_navigation_label.length > 0
                        Button {
                            text: qsTr("‹")
                            enabled: root.backend.can_navigate_previous_branch && !root.backend.busy
                            onClicked: root.backend.navigateActiveBranch(-1)
                        }
                        Label {
                            text: root.backend.branch_navigation_label
                            color: root.themeMuted
                        }
                        Button {
                            text: qsTr("›")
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

                    Label {
                        Layout.fillWidth: true
                        text: root.backend.streaming_text
                        color: root.themeForeground
                        wrapMode: Text.Wrap
                        visible: root.backend.streaming_text.length > 0
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        ComboBox {
                            id: inferenceRouteSelector
                            Layout.preferredWidth: 150
                            model: ["Direct", "Open WebUI"]
                            currentIndex: root.backend.inference_route === "Open WebUI" ? 1 : 0
                            enabled: !root.backend.busy
                            onActivated: {
                                root.backend.inference_route = currentText
                                searchToggle.checked = false
                            }
                        }
                        ComboBox {
                            id: openWebUiModelSelector
                            Layout.preferredWidth: 210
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
                            enabled: !root.backend.busy
                                && root.backend.sync_policy === "Synced"
                                && root.backend.web_search_available
                                && root.backend.active_openwebui_instance_id.length > 0
                            ToolTip.visible: hovered
                            ToolTip.text: qsTr("Search uses the selected Open WebUI instance and requires this conversation to be Synced.")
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
                        TextArea {
                            id: composer
                            Layout.fillWidth: true
                            Layout.preferredHeight: 74
                            enabled: !root.backend.busy
                            placeholderText: qsTr("Ask anything…")
                            wrapMode: TextEdit.Wrap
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
                                    ? root.backend.sync_policy === "Synced"
                                        && root.backend.web_search_available
                                        && root.backend.active_openwebui_instance_id.length > 0
                                    : inferenceRouteSelector.currentText === "Open WebUI"
                                        ? root.backend.sync_policy === "Synced"
                                            && root.backend.active_openwebui_instance_id.length > 0
                                            && root.backend.selected_openwebui_model.length > 0
                                        : root.backend.active_profile_id.length > 0)
                            onClicked: {
                                root.backend.sendMessage(
                                    composer.text,
                                    searchToggle.checked,
                                    inferenceRouteSelector.currentText === "Open WebUI",
                                    false)
                            }
                        }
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
                    anchors.margins: 28
                    clip: true

                    ColumnLayout {
                        width: settingsScroll.availableWidth
                        spacing: 16

                        Label {
                            text: qsTr("Settings")
                            color: root.themeForeground
                            font.pixelSize: 22
                            font.weight: Font.DemiBold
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
            root.backend.edit_source_message_id = ""
            root.backend.edit_draft = ""
            root.backend.failed_draft = ""
            root.backend.regeneration_source_message_id = ""
            composer.clear()
            root.completeSmokeWhenReady()
        }
        function onActive_profile_idChanged() { root.completeSmokeWhenReady() }
        function onModel_namesChanged() { root.completeSmokeWhenReady() }
        function onMessage_linesChanged() { root.completeSmokeWhenReady() }
        function onBusyChanged() { root.completeSmokeWhenReady() }
        function onSync_policyChanged() { if (root.backend.sync_policy !== "Synced") searchToggle.checked = false }
        function onWeb_search_availableChanged() { if (!root.backend.web_search_available) searchToggle.checked = false }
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
            composer.clear()
            searchToggle.checked = false
        }
    }

    Component.onCompleted: {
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
}
