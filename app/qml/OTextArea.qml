import QtQuick
import QtQuick.Templates as T

// Themed multi-line TextArea (the composer) on the unstyled template. Same
// chrome as OTextField: faint fill, 1px border, accent focus ring, square.
T.TextArea {
    id: control

    property var theme: null
    property real padX: control.theme ? control.theme.controlPaddingX : 10
    property real padY: control.theme ? control.theme.controlPaddingY : 6

    hoverEnabled: true
    selectByMouse: true
    // Break long lines at word boundaries (falling back to any character for
    // unbroken runs) so the whole message stays readable without horizontal
    // scrolling; the composer grows vertically to fit the wrapped lines.
    wrapMode: TextEdit.Wrap
    font.family: control.theme ? control.theme.fontFamily : "monospace"
    font.pixelSize: control.theme ? control.theme.fontBody : 12
    color: control.theme ? control.theme.foreground : "#ffffff"
    selectionColor: control.theme ? control.theme.selectionFill : "#668ab4ff"
    selectedTextColor: control.theme ? control.theme.foreground : "#ffffff"
    placeholderTextColor: control.theme ? control.theme.muted : "#aeb6c4"
    leftPadding: padX
                 + (control.theme ? control.theme.borderWidth(control.activeFocus, control.hovered) : 1)
    rightPadding: leftPadding
    topPadding: padY
    bottomPadding: padY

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
