import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window

Item {
    id: root
    objectName: "keyboardShortcutHelp"
    property color foreground: "white"
    property color mutedColor: "#aeb6c4"
    property color accentColor: "#8ab4ff"
    property color surfaceColor: "#20242b"
    property bool shortcutEnabled: true
    readonly property bool editorFocused: {
        let item = Window.window ? Window.window.activeFocusItem : null
        while (item) {
            if (item instanceof TextInput || item instanceof TextEdit)
                return true
            item = item.parent
        }
        return false
    }
    property var shortcuts: [
        ({ id: "conversation-navigation", label: qsTr("Move through conversations"),
           shortcut: "↑ / ↓", keywords: "arrow up down previous next list" }),
        ({ id: "activate-conversation", label: qsTr("Open selected conversation and focus composer"),
           shortcut: "Enter", keywords: "select open chat write message" }),
        ({ id: "show-shortcuts", label: qsTr("Show keyboard shortcuts"),
           shortcut: "?", keywords: "help search actions" }),
        ({ id: "toggle-presentation", label: qsTr("Toggle window presentation"),
           shortcut: "Ctrl+Shift+Space", keywords: "show hide window floating" })
    ]
    readonly property var filteredActions: {
        const query = searchField.text.trim().toLowerCase()
        return shortcuts.filter(function(action) {
            const haystack = (action.label + " " + action.shortcut + " " + action.keywords)
                .toLowerCase()
            return !query || haystack.indexOf(query) >= 0
        })
    }
    readonly property alias popup: popup
    readonly property alias searchField: searchField
    readonly property alias shortcutList: shortcutList

    Shortcut {
        sequence: "?"
        context: Qt.WindowShortcut
        enabled: root.shortcutEnabled && !root.editorFocused && !popup.visible
        onActivated: popup.open()
    }

    Popup {
        id: popup
        modal: true
        focus: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
        anchors.centerIn: Overlay.overlay
        width: Math.min(520, Math.max(320,
            Overlay.overlay ? Overlay.overlay.width - 32 : 520))
        height: Math.min(560, Math.max(250,
            Overlay.overlay ? Overlay.overlay.height - 48 : 560))
        padding: 14
        background: Rectangle {
            radius: 12
            color: root.surfaceColor
            border.width: 1
            border.color: root.accentColor
        }

        onOpened: Qt.callLater(function() { searchField.forceActiveFocus() })
        onClosed: searchField.text = ""

        contentItem: ColumnLayout {
            spacing: 10

            RowLayout {
                Layout.fillWidth: true
                Text {
                    Layout.fillWidth: true
                    text: qsTr("Keyboard shortcuts")
                    color: root.foreground
                    font.pixelSize: 16
                    font.bold: true
                }
                Text {
                    text: qsTr("Esc to close")
                    color: root.mutedColor
                    font.pixelSize: 12
                }
            }

            TextField {
                id: searchField
                objectName: "keyboardShortcutSearch"
                Layout.fillWidth: true
                placeholderText: qsTr("Search shortcuts…")
                Accessible.name: qsTr("Search keyboard shortcuts")
                color: root.foreground
                placeholderTextColor: root.mutedColor
                selectByMouse: true
                Keys.onPressed: function(event) {
                    if (event.key === Qt.Key_Down && shortcutList.count > 0) {
                        shortcutList.currentIndex = Math.max(0, shortcutList.currentIndex)
                        shortcutList.forceActiveFocus()
                        event.accepted = true
                    } else if (event.key === Qt.Key_Escape) {
                        popup.close()
                        event.accepted = true
                    }
                }
                background: Rectangle {
                    radius: 8
                    color: root.surfaceColor
                    border.width: searchField.activeFocus ? 2 : 1
                    border.color: searchField.activeFocus ? root.accentColor : root.mutedColor
                }
            }

            ListView {
                id: shortcutList
                objectName: "keyboardShortcutList"
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                model: root.filteredActions
                currentIndex: count > 0 ? 0 : -1
                keyNavigationEnabled: true
                Accessible.role: Accessible.List
                Accessible.name: qsTr("Available keyboard shortcuts")

                delegate: ItemDelegate {
                    required property var modelData
                    width: shortcutList.width
                    height: 48
                    Accessible.role: Accessible.ListItem
                    Accessible.name: modelData.label + ", " + modelData.shortcut
                    background: Rectangle {
                        radius: 6
                        color: parent.highlighted || parent.activeFocus
                            ? Qt.rgba(root.accentColor.r, root.accentColor.g,
                                      root.accentColor.b, 0.18)
                            : "transparent"
                    }
                    contentItem: RowLayout {
                        spacing: 10
                        Text {
                            Layout.fillWidth: true
                            text: modelData.label
                            color: root.foreground
                            elide: Text.ElideRight
                        }
                        Text {
                            text: modelData.shortcut
                            color: root.accentColor
                        }
                    }
                }

                Keys.onPressed: function(event) {
                    if (event.key === Qt.Key_Escape) {
                        popup.close()
                        event.accepted = true
                    } else if (event.key === Qt.Key_Up && currentIndex <= 0) {
                        searchField.forceActiveFocus()
                        event.accepted = true
                    }
                }
            }

            Text {
                Layout.fillWidth: true
                visible: shortcutList.count === 0
                text: qsTr("No shortcuts match your search.")
                color: root.mutedColor
                horizontalAlignment: Text.AlignHCenter
            }
        }
    }
}
