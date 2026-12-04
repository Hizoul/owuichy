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
    // Epoch-ms strings parallel to `conversationIds`; shown as relative time.
    property var updatedAt: []
    property var timeFormat: null
    property var upShortcuts: ["Up", "k"]
    property var downShortcuts: ["Down", "j"]
    property string activeConversationId: ""
    property Item composerTarget: null
    property var metrics: null
    property color foreground: "white"
    property color muted: "#aeb6c4"
    property color accent: "#8ab4ff"
    // Omarchy control-state tokens (OTheme); fall back to accent tints so the
    // component also renders standalone in the QML tests.
    property color surface: Qt.rgba(accent.r, accent.g, accent.b, 0.03)
    property color selectedFill: Qt.rgba(accent.r, accent.g, accent.b, 0.18)
    property color hoverFill: Qt.rgba(accent.r, accent.g, accent.b, 0.08)
    property color focusBorder: accent
    property var theme: null
    readonly property alias listView: listView

    signal activated(string conversationId)
    signal renameRequested(string conversationId)
    signal deleteRequested(string conversationId)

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
        // Rows share one height so a long list stays a predictable grid.
        readonly property int rowHeight: Math.max(
            root.metrics ? root.metrics.spacing(56) : 56, 48)
        boundsBehavior: Flickable.StopAtBounds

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
            } else if (event.key === Qt.Key_F2) {
                root.renameRequested(root.conversationIds[currentIndex])
                event.accepted = true
            } else if (event.key === Qt.Key_Delete && currentIndex >= 0) {
                // The list is not a text editor, so plain Delete is safe here.
                root.deleteRequested(root.conversationIds[currentIndex])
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
            readonly property bool current:
                root.activeConversationId === root.conversationIds[index]
            readonly property string syncState:
                root.syncStates.length > index ? root.syncStates[index] : ""
            readonly property string time: root.timeFormat && root.updatedAt.length > index
                ? root.timeFormat.relative(root.updatedAt[index]) : ""
            Accessible.role: Accessible.ListItem
            Accessible.name: qsTr("Conversation: %1").arg(modelData)
                + (syncState.length > 0 ? qsTr(". Sync status: %1").arg(syncState) : "")
            width: listView.width
            // Grow with the content (a two-line title plus a snippet needs
            // more than one row); never shorter than the base row height.
            height: Math.max(listView.rowHeight,
                             contentItem.implicitHeight + topPadding + bottomPadding)
            leftPadding: root.metrics ? root.metrics.spacing(12) : 12
            rightPadding: root.metrics ? root.metrics.spacing(8) : 8
            topPadding: root.metrics ? root.metrics.spacing(6) : 6
            bottomPadding: root.metrics ? root.metrics.spacing(6) : 6
            hoverEnabled: true
            // Pointer-over-row state that stays true while the pointer is over
            // the row's own action buttons (a child button would otherwise
            // take the delegate's `hovered`).
            HoverHandler { id: rowHover }
            highlighted: delegateRoot.current || delegateRoot.keyboardCurrent
            onClicked: root.activate(index, false)
            onDoubleClicked: root.renameRequested(root.conversationIds[index])
            background: Rectangle {
                radius: 0
                color: delegateRoot.current ? root.selectedFill
                       : delegateRoot.keyboardCurrent || delegateRoot.hovered ? root.hoverFill
                       : (delegateRoot.index % 2 === 1 ? root.surface : "transparent")
                // A 2px accent bar marks the open conversation; the keyboard
                // cursor gets a focus ring so both are visible at once.
                Rectangle {
                    width: 3
                    height: parent.height
                    visible: delegateRoot.current
                    color: root.accent
                }
                border.width: delegateRoot.keyboardCurrent ? 2 : 0
                border.color: root.focusBorder
            }
            Keys.priority: Keys.BeforeItem
            Keys.onPressed: function(event) {
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    root.activate(index, true)
                    event.accepted = true
                }
            }
            contentItem: RowLayout {
                spacing: root.metrics ? root.metrics.spacing(10) : 10
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6
                        Label {
                            id: titleTextLabel
                            Layout.fillWidth: true
                            text: modelData
                            color: root.foreground
                            // Long titles wrap to a second line before eliding
                            // (the --smoke-title-wrap scenario pins this).
                            wrapMode: Text.Wrap
                            maximumLineCount: 2
                            elide: Text.ElideRight
                            font.weight: delegateRoot.current ? Font.DemiBold : Font.Normal
                        }
                        Label {
                            // Relative time first (scannable), then the sync
                            // tag only when something needs attention (not plain Synced).
                            visible: delegateRoot.time.length > 0
                            text: delegateRoot.time
                            color: root.muted
                            font.pixelSize: root.metrics ? 10 : 10
                        }
                        Label {
                            visible: delegateRoot.syncState.length > 0
                                   && delegateRoot.syncState !== "Synced"
                            text: delegateRoot.syncState
                            color: root.muted
                            font.pixelSize: root.metrics ? 10 : 10
                        }
                        // Rename is F2 / double-click; the button makes it
                        // discoverable and only shows on the hovered row.
                        OIconButton {
                            visible: (rowHover.hovered || delegateRoot.keyboardCurrent) && root.theme !== null
                            width: visible ? implicitWidth : 0
                            theme: root.theme
                            glyph: "\uF040"
                            label: qsTr("Rename conversation (F2)")
                            activeFocusOnTab: false
                            onClicked: root.renameRequested(root.conversationIds[delegateRoot.index])
                        }
                        OIconButton {
                            visible: (rowHover.hovered || delegateRoot.keyboardCurrent) && root.theme !== null
                            width: visible ? implicitWidth : 0
                            theme: root.theme
                            glyph: "\uF1F8"
                            label: qsTr("Delete conversation (Delete)")
                            activeFocusOnTab: false
                            onClicked: root.deleteRequested(root.conversationIds[delegateRoot.index])
                        }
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
            }
        }
    }
}
