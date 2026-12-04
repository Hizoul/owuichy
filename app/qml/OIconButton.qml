import QtQuick
import QtQuick.Controls
import QtQuick.Templates as T

// Square icon-only button for the header, modeled on the Omarchy shell's
// Ui/PanelActionButton.qml: transparent at rest, a faint foreground fill on
// hover, accent focus ring for keyboard users, the glyph in the monospace
// font. `glyph` is a Unicode character; `label` feeds the tooltip and the
// accessible name.
T.AbstractButton {
    id: control

    property var theme: null
    property string glyph: ""
    property string label: ""

    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    implicitWidth: control.theme ? control.theme.iconButtonSize : 23
    implicitHeight: implicitWidth

    readonly property var t: control.theme
    readonly property int ringWidth: control.t ? control.t.focusBorderWidth : 1
    readonly property bool hot: control.hovered

    Behavior on scale {
        NumberAnimation { duration: 120 }
    }
    scale: down ? 0.92 : 1

    Accessible.role: Accessible.Button
    Accessible.name: control.label

    contentItem: Text {
        text: control.glyph
        font.family: control.t ? control.t.fontFamily : "monospace"
        font.pixelSize: control.t ? control.t.fontTitle : 14
        color: !control.enabled
               ? (control.t ? control.t.alpha(control.t.foreground, 0.4) : "#666666")
               : control.hot ? (control.t ? control.t.accent : "#8ab4ff") : (control.t ? control.t.foreground : "#ffffff")
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
    }

    background: Rectangle {
        radius: control.t ? control.t.cornerRadius : 0
        color: control.down ? (control.t ? control.t.pressedFill : "#333333")
               : control.activeFocus ? (control.t ? control.t.focusFill : "transparent")
               : control.hot ? (control.t ? control.t.hoverFill : "#222222")
               : "transparent"
        border.width: control.activeFocus ? control.ringWidth : 0
        border.color: control.t ? control.t.focusBorder : "#8ab4ff"
    }

    ToolTip.visible: control.hovered && control.label.length > 0
    ToolTip.delay: 500
    ToolTip.text: control.label
}
