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
    // Omarchy control tokens (OTheme); the color properties above stay as
    // the standalone/test fallback.
    property var theme: null
    property bool shortcutEnabled: true
    property string shortcutSequence: "?"
    property var shortcuts: [
        ({ id: "conversation-navigation", label: qsTr("Move through conversations"),
           shortcut: "↑ / ↓, j / k", group: qsTr("Navigation"), enabled: true, reason: "",
           keywords: "arrow up down previous next list" }),
        ({ id: "activate-conversation", label: qsTr("Open selected conversation and focus composer"),
           shortcut: "Enter", group: qsTr("Navigation"), enabled: true, reason: "",
           keywords: "select open chat write message" }),
        ({ id: "show-shortcuts", label: qsTr("Show keyboard shortcuts"),
           shortcut: "?", group: qsTr("App"), enabled: true, reason: "",
           keywords: "help search actions" }),
        ({ id: "toggle-presentation", label: qsTr("Toggle window presentation"),
           shortcut: "Ctrl+Shift+Space", group: qsTr("App"), enabled: true, reason: "",
           keywords: "show hide window floating" })
    ]
    signal actionTriggered(string actionId)
    readonly property bool editorFocused: {
        let item = Window.window ? Window.window.activeFocusItem : null
        while (item) {
            if (item instanceof TextInput || item instanceof TextEdit)
                return true
            item = item.parent
        }
        return false
    }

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

    function activateSelected() {
        if (shortcutList.currentIndex < 0 || shortcutList.currentIndex >= filteredActions.length)
            return false
        const action = filteredActions[shortcutList.currentIndex]
        if (!action.enabled)
            return false
        root.actionTriggered(action.id)
        popup.close()
        return true
    }

    Shortcut {
        sequence: root.shortcutSequence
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
            radius: root.theme ? root.theme.cornerRadius : 0
            color: root.theme ? root.theme.popupBackground : root.surfaceColor
            border.width: 1
            border.color: root.theme ? root.theme.popupBorder : root.accentColor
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
                    font.family: root.theme ? root.theme.fontFamily : font.family
                    font.pixelSize: root.theme ? root.theme.fontHeading : 16
                    font.bold: true
                }
                Text {
                    text: qsTr("Esc to close")
                    color: root.mutedColor
                    font.pixelSize: root.theme ? root.theme.fontSmall : 12
                }
            }

            OTextField {
                id: searchField
                objectName: "keyboardShortcutSearch"
                theme: root.theme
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
                    } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                        event.accepted = root.activateSelected()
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

                SmoothWheelHandler {
                    flickable: shortcutList
                }

                delegate: ItemDelegate {
                    required property var modelData
                    required property int index
                    width: shortcutList.width
                    height: 56
                    enabled: modelData.enabled
                    Accessible.role: Accessible.ListItem
                    Accessible.name: modelData.label + ", " + modelData.shortcut
                    highlighted: index === shortcutList.currentIndex
                    onClicked: {
                        shortcutList.currentIndex = index
                        root.activateSelected()
                    }
                    background: Rectangle {
                        radius: root.theme ? root.theme.cornerRadius : 0
                        color: parent.highlighted || parent.activeFocus
                            ? (root.theme ? root.theme.selectedFill
                                          : Qt.rgba(root.accentColor.r, root.accentColor.g,
                                                    root.accentColor.b, 0.18))
                            : "transparent"
                    }
                    contentItem: ColumnLayout {
                        spacing: 2
                        ColumnLayout {
                            spacing: 1
                            Text {
                                Layout.fillWidth: true
                                visible: searchField.text.trim().length === 0
                                    && (index === 0
                                        || root.filteredActions[index - 1].group !== modelData.group)
                                text: modelData.group
                                color: root.mutedColor
                                font.pixelSize: root.theme ? root.theme.fontSmall : 11
                                font.bold: true
                            }
                            RowLayout {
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
                        Text {
                            Layout.fillWidth: true
                            visible: !modelData.enabled && modelData.reason.length > 0
                            text: modelData.reason
                            color: root.mutedColor
                            font.pixelSize: root.theme ? root.theme.fontSmall : 11
                            elide: Text.ElideRight
                        }
                    }
                }

                Keys.onPressed: function(event) {
                    if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                        event.accepted = root.activateSelected()
                    } else if (event.key === Qt.Key_Escape) {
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
