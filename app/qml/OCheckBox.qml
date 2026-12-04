import QtQuick
import QtQuick.Templates as T

// Themed CheckBox on the unstyled template: a square indicator with the
// control fill/border, accent fill when checked, an accent focus ring on the
// box, monospace label. Mirrors rusty-hermes' HCheckBox with Omarchy tokens.
T.CheckBox {
    id: control

    property var theme: null

    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    font.family: control.theme ? control.theme.fontFamily : "monospace"
    font.pixelSize: control.theme ? control.theme.fontBody : 12
    spacing: control.theme ? control.theme.spaceSm : 4
    // Reserve the focus ring so the box does not grow when focused. The
    // content area starts past the indicator: the Templates base places
    // contentItem at leftPadding and ignores x set on the item itself.
    readonly property real ring: control.theme ? control.theme.focusBorderWidth : 1
    readonly property real boxSide: control.theme ? control.theme.fontTitle + 2 : 16
    leftPadding: ring + boxSide + spacing
    rightPadding: ring
    topPadding: ring
    bottomPadding: ring
    implicitWidth: indicator.width + spacing + contentItem.implicitWidth
                   + leftPadding + rightPadding
    implicitHeight: Math.max(indicator.height, contentItem.implicitHeight)
                    + topPadding + bottomPadding

    readonly property var t: control.theme

    indicator: Rectangle {
        x: control.ring
        y: control.topPadding + (control.availableHeight - height) / 2
        width: control.boxSide
        height: control.boxSide
        radius: control.t ? control.t.cornerRadius : 0
        color: control.checked
               ? (control.t ? control.t.accent : "#8ab4ff")
               : (control.t ? control.t.fill(false, control.hovered) : "#222222")
        border.width: control.t ? control.t.borderWidth(control.activeFocus, control.hovered) : 1
        border.color: control.activeFocus
                      ? (control.t ? control.t.focusBorder : "#8ab4ff")
                      : (control.t ? control.t.borderColor(false, control.hovered) : "#444444")

        // Checkmark drawn as two strokes so no icon font is required.
        Rectangle {
            visible: control.checked
            width: control.boxSide * 0.42
            height: Math.max(2, Math.round(control.boxSide * 0.14))
            radius: height / 2
            color: control.t ? control.t.background : "#000000"
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: control.boxSide * 0.08
            x: parent.width * 0.20
            rotation: 45
            transformOrigin: Item.Left
        }
        Rectangle {
            visible: control.checked
            width: control.boxSide * 0.70
            height: Math.max(2, Math.round(control.boxSide * 0.14))
            radius: height / 2
            color: control.t ? control.t.background : "#000000"
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: -control.boxSide * 0.10
            x: parent.width * 0.38
            rotation: -45
            transformOrigin: Item.Left
        }
    }

    contentItem: Text {
        text: control.text
        font: control.font
        color: control.enabled ? (control.t ? control.t.foreground : "#ffffff")
                               : (control.t ? control.t.alpha(control.t.foreground, 0.5) : "#808080")
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }
}
