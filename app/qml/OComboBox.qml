import QtQuick
import QtQuick.Templates as T

// Themed ComboBox on the unstyled template: the trigger reads like an
// OTextField (faint fill, 1px border, accent focus ring, square corners) and
// the popup is a menu-surface card, as in the Omarchy shell's Ui/Dropdown.qml.
// Keyboard: Enter/Space/Down opens, Up/Down walk, Enter selects, Esc closes.
T.ComboBox {
    id: control

    property var theme: null
    property real padX: control.theme ? control.theme.controlPaddingX : 10

    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    font.family: control.theme ? control.theme.fontFamily : "monospace"
    font.pixelSize: control.theme ? control.theme.fontBody : 12
    leftPadding: padX
                 + (control.theme ? control.theme.borderWidth(control.activeFocus, control.hovered) : 1)
    rightPadding: leftPadding + (control.theme ? control.theme.fontTitle : 14)
    topPadding: (control.theme ? control.theme.controlPaddingY : 6)
                + (control.theme ? control.theme.borderWidth(control.activeFocus, control.hovered) : 1)
    bottomPadding: topPadding
    implicitHeight: Math.max(control.theme ? control.theme.controlHeight : 28,
                             contentItem.implicitHeight + topPadding + bottomPadding)
    implicitWidth: Math.max(120, contentItem.implicitWidth + leftPadding + rightPadding)

    readonly property var t: control.theme

    contentItem: Text {
        text: control.displayText
        font: control.font
        color: control.enabled ? (control.t ? control.t.foreground : "#ffffff")
                               : (control.t ? control.t.alpha(control.t.foreground, 0.5) : "#808080")
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }

    indicator: Text {
        x: control.width - width - control.rightPadding / 2
        y: control.topPadding + (control.availableHeight - height) / 2
        text: "▾"
        font: control.font
        color: control.t ? control.t.muted : "#aeb6c4"
    }

    background: Rectangle {
        radius: control.t ? control.t.cornerRadius : 0
        color: control.t ? control.t.fill(control.activeFocus, control.hovered) : "transparent"
        border.width: control.t ? control.t.borderWidth(control.activeFocus, control.hovered) : 1
        border.color: control.t ? control.t.borderColor(control.activeFocus, control.hovered) : "#444444"
    }

    delegate: T.ItemDelegate {
        id: row
        required property int index

        width: ListView.view ? ListView.view.width : control.width
        height: control.t ? control.t.controlHeight : 28
        highlighted: control.highlightedIndex === index
        hoverEnabled: true
        leftPadding: control.t ? control.t.controlPaddingX : 10
        rightPadding: leftPadding

        contentItem: Text {
            text: control.textAt(row.index)
            font: control.font
            color: row.highlighted
                   ? (control.t ? control.t.menuSelectedText : "#8ab4ff")
                   : (control.t ? control.t.foreground : "#ffffff")
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
        }

        background: Rectangle {
            color: row.highlighted
                   ? (control.t ? control.t.menuSelectedBackground : "#222222")
                   : "transparent"
        }
    }

    popup: T.Popup {
        y: control.height + (control.t ? control.t.spaceXs : 3)
        width: Math.max(control.width, 160)
        implicitHeight: Math.min(list.contentHeight + 2, 360)
        padding: 1

        enter: Transition {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 120 }
        }
        exit: Transition {
            NumberAnimation { property: "opacity"; from: 1; to: 0; duration: 100 }
        }

        background: Rectangle {
            radius: control.t ? control.t.cornerRadius : 0
            color: control.t ? control.t.popupBackground : "#20242b"
            border.width: 1
            border.color: control.t ? control.t.popupBorder : "#8ab4ff"
        }

        contentItem: ListView {
            id: list
            clip: true
            implicitHeight: contentHeight
            model: control.delegateModel
            currentIndex: control.highlightedIndex
        }
    }
}
