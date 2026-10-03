import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import org.omarchy.owui

ApplicationWindow {
    id: root
    width: 1160
    height: 760
    minimumWidth: 760
    minimumHeight: 520
    visible: true
    title: qsTr("Omarchy Chat")
    color: "#17191f"

    readonly property AppBackend backend: AppBackend {}
    property bool smokeProviderRequested: false
    property bool smokeMessageRequested: false

    function completeSmokeWhenReady() {
        if (!Qt.application.arguments.includes("--smoke-test")
                || root.backend.conversation_titles.indexOf("Smoke conversation") < 0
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
            root.backend.sendMessage("Reply with exactly Smoke response.")
            return
        }
        if (!root.backend.busy
                && root.backend.message_lines.indexOf("Assistant: Smoke response") >= 0) {
            Qt.quit()
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 56
            color: "#20232b"

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 20
                anchors.rightMargin: 20
                Label {
                    text: qsTr("Omarchy Chat")
                    color: "#f1f3f6"
                    font.pixelSize: 18
                    font.weight: Font.DemiBold
                }
                Item { Layout.fillWidth: true }
                Label {
                    text: root.backend.status
                    color: "#aeb6c4"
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
                color: "#1d2027"
                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 16
                    Label {
                        text: qsTr("Conversations")
                        color: "#f1f3f6"
                        font.weight: Font.DemiBold
                    }
                    Button {
                        Layout.fillWidth: true
                        text: qsTr("＋  New conversation")
                        enabled: !root.backend.busy
                        onClicked: root.backend.createConversation(qsTr("New conversation"))
                    }
                    ListView {
                        id: conversationList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        model: root.backend.conversation_titles
                        delegate: ItemDelegate {
                            required property int index
                            width: conversationList.width
                            text: modelData
                            highlighted: root.backend.active_conversation_id === root.backend.conversation_ids[index]
                            onClicked: root.backend.selectConversation(root.backend.conversation_ids[index])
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
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.fillHeight: true
                color: "#17191f"
                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 28
                    spacing: 16

                    Label {
                        Layout.alignment: Qt.AlignHCenter
                        text: qsTr("Direct inference · Local-first history")
                        color: "#aeb6c4"
                        font.pixelSize: 16
                    }

                    ListView {
                        id: messageList
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        clip: true
                        spacing: 12
                        model: root.backend.message_lines
                        delegate: Label {
                            required property int index
                            width: messageList.width
                            text: modelData
                            color: "#e7eaf0"
                            wrapMode: Text.Wrap
                            padding: 12
                            background: Rectangle {
                                radius: 8
                                color: index % 2 === 0 ? "#20232b" : "#1b1e24"
                            }
                        }
                    }

                    Label {
                        Layout.fillWidth: true
                        text: root.backend.status
                        color: "#aeb6c4"
                        visible: root.backend.message_lines.length === 0
                    }

                    Label {
                        Layout.fillWidth: true
                        text: root.backend.streaming_text
                        color: "#f1f3f6"
                        wrapMode: Text.Wrap
                        visible: root.backend.streaming_text.length > 0
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        TextArea {
                            id: composer
                            Layout.fillWidth: true
                            Layout.preferredHeight: 74
                            placeholderText: qsTr("Ask anything…")
                            wrapMode: TextEdit.Wrap
                        }
                        Button {
                            text: qsTr("Send")
                            enabled: !root.backend.busy
                                && root.backend.active_conversation_id.length > 0
                                && root.backend.active_profile_id.length > 0
                            onClicked: {
                                root.backend.sendMessage(composer.text)
                                composer.clear()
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
        function onActive_conversation_idChanged() { root.completeSmokeWhenReady() }
        function onActive_profile_idChanged() { root.completeSmokeWhenReady() }
        function onModel_namesChanged() { root.completeSmokeWhenReady() }
        function onMessage_linesChanged() { root.completeSmokeWhenReady() }
        function onBusyChanged() { root.completeSmokeWhenReady() }
    }

    Component.onCompleted: {
        if (Qt.application.arguments.includes("--smoke-test")) {
            root.backend.createConversation("Smoke conversation")
        } else {
            root.backend.loadConversations()
        }
    }
}
