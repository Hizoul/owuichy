import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

FocusScope {
    id: root
    focus: true

    property var titles: []
    property var conversationIds: []
    property var syncStates: []
    property var snippets: []
    property var upShortcuts: ["Up", "k"]
    property var downShortcuts: ["Down", "j"]
    property string activeConversationId: ""
    property Item composerTarget: null
    property var metrics: null
    property color foreground: "white"
    property color muted: "#aeb6c4"
    property color accent: "#8ab4ff"
    readonly property alias listView: listView

    signal activated(string conversationId)

    function activate(index, focusComposer) {
        if (index < 0 || index >= conversationIds.length)
            return
        root.activated(conversationIds[index])
        if (focusComposer && composerTarget)
            composerTarget.forceActiveFocus()
    }

    Component.onCompleted: {
        if (root.visible)
            listView.forceActiveFocus()
    }
    onVisibleChanged: {
        if (visible)
            listView.forceActiveFocus()
    }

    ListView {
        id: listView
        anchors.fill: parent
        model: root.titles
        focus: true
        activeFocusOnTab: true
        keyNavigationEnabled: false
        spacing: root.metrics ? root.metrics.spacing(4) : 4
        currentIndex: root.conversationIds.indexOf(root.activeConversationId)
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Conversations")

        Keys.priority: Keys.BeforeItem
        Keys.onPressed: function(event) {
            const keyName = event.key === Qt.Key_Up ? "Up"
                : event.key === Qt.Key_Down ? "Down"
                : event.key >= Qt.Key_A && event.key <= Qt.Key_Z
                    ? String.fromCharCode(event.key).toLowerCase() : ""
            if (root.upShortcuts.indexOf(keyName) >= 0
                    || root.downShortcuts.indexOf(keyName) >= 0) {
                const direction = root.downShortcuts.indexOf(keyName) >= 0 ? 1 : -1
                currentIndex = Math.max(0, Math.min(count - 1, currentIndex + direction))
                positionViewAtIndex(currentIndex, ListView.Contain)
                event.accepted = true
                return
            }
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                root.activate(currentIndex, true)
                event.accepted = true
            }
        }

        SmoothWheelHandler {
            flickable: listView
        }

        delegate: ItemDelegate {
            id: delegateRoot
            required property int index
            required property string modelData
            property bool titleTextTruncated: titleTextLabel.truncated
            property int titleLineCount: titleTextLabel.lineCount
            readonly property bool keyboardCurrent:
                index === listView.currentIndex && listView.activeFocus
            readonly property string syncState:
                root.syncStates.length > index ? root.syncStates[index] : ""
            Accessible.role: Accessible.ListItem
            Accessible.name: qsTr("Conversation: %1").arg(modelData)
                + (syncState.length > 0 ? qsTr(". Sync status: %1").arg(syncState) : "")
            width: listView.width
            height: Math.max(implicitHeight, root.metrics ? root.metrics.spacing(48) : 48)
            leftPadding: root.metrics ? root.metrics.spacing(8) : 8
            rightPadding: root.metrics ? root.metrics.spacing(8) : 8
            topPadding: root.metrics ? root.metrics.spacing(6) : 6
            bottomPadding: root.metrics ? root.metrics.spacing(6) : 6
            highlighted: root.activeConversationId === root.conversationIds[index]
            onClicked: root.activate(index, false)
            background: Rectangle {
                radius: root.metrics ? root.metrics.radius(6) : 6
                color: delegateRoot.highlighted
                    ? Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.22)
                    : (delegateRoot.keyboardCurrent
                        ? Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.12)
                        : "transparent")
                border.width: delegateRoot.keyboardCurrent && !delegateRoot.highlighted ? 2 : 0
                border.color: root.accent
            }
            Keys.priority: Keys.BeforeItem
            Keys.onPressed: function(event) {
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    root.activate(index, true)
                    event.accepted = true
                }
            }
            contentItem: RowLayout {
                spacing: root.metrics ? root.metrics.spacing(8) : 8
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Label {
                        id: titleTextLabel
                        Layout.fillWidth: true
                        text: modelData
                        color: root.foreground
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                    }
                    Label {
                        id: snippetLabel
                        objectName: "conversationSnippet"
                        Layout.fillWidth: true
                        visible: text.length > 0
                        text: root.snippets.length > index ? root.snippets[index] : ""
                        color: root.muted
                        font.pixelSize: 11
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                        elide: Text.ElideRight
                    }
                }
                Label {
                    text: root.syncStates.length > index ? root.syncStates[index] : ""
                    color: root.muted
                    font.pixelSize: 10
                }
            }
        }
    }
}
