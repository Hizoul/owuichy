import QtQuick
import QtQuick.Templates as T

// Themed single-line TextField on the unstyled template: faint foreground
// fill, 1px border, accent focus ring, square corners, monospace. Mirrors
// the Omarchy shell's Ui/TextField.qml (focus > hover > normal).
T.TextField {
    id: control

    property var theme: null
    property real padX: control.theme ? control.theme.controlPaddingX : 10
    property real padY: control.theme ? control.theme.controlPaddingY + 1 : 7

    hoverEnabled: true
    selectByMouse: true
    font.family: control.theme ? control.theme.fontFamily : "monospace"
    font.pixelSize: control.theme ? control.theme.fontBody : 12
    color: control.enabled
           ? (control.theme ? control.theme.foreground : "#ffffff")
           : (control.theme ? control.theme.alpha(control.theme.foreground, 0.5) : "#808080")
    selectionColor: control.theme ? control.theme.selectionFill : "#668ab4ff"
    selectedTextColor: control.theme ? control.theme.foreground : "#ffffff"
    placeholderTextColor: control.theme ? control.theme.muted : "#aeb6c4"
    leftPadding: padX
                 + (control.theme ? control.theme.borderWidth(control.activeFocus, control.hovered) : 1)
    rightPadding: leftPadding
    topPadding: padY
    bottomPadding: padY
    implicitHeight: Math.max(control.theme ? control.theme.controlHeight : 28,
                             contentHeight + topPadding + bottomPadding)

    readonly property var t: control.theme

    // The unstyled template does not draw the placeholder (the stock style
    // does), so paint it here over the empty field.
    Text {
        x: control.leftPadding
        y: control.topPadding
        width: control.availableWidth
        height: control.availableHeight
        text: control.placeholderText
        font: control.font
        color: control.placeholderTextColor
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        visible: control.text.length === 0 && !control.preeditText
    }

    background: Rectangle {
        radius: control.t ? control.t.cornerRadius : 0
        color: control.t ? control.t.fill(control.activeFocus, control.hovered) : "transparent"
        border.width: control.t ? control.t.borderWidth(control.activeFocus, control.hovered) : 1
        border.color: control.t ? control.t.borderColor(control.activeFocus, control.hovered) : "#444444"
    }
}
