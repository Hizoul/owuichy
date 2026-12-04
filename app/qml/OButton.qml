import QtQuick
import QtQuick.Templates as T

// Themed Button built on the unstyled QtQuick.Templates base, so no stock
// Fusion chrome (gradient, rounded corners, sans-serif) leaks through. Paints
// the Omarchy control states from `theme` (see OTheme.qml): borderless at
// rest, faint foreground fill on hover, accent keyboard-focus ring, square
// corners, the Omarchy monospace font.
//
//   flat:        no idle fill (toolbar and inline actions)
//   bordered:    keep the normal fill and border at rest (form-style buttons)
//   highlighted: the selected/current state
//   primary:     accent-filled call to action
T.Button {
    id: control

    property var theme: null
    property bool bordered: false
    property bool primary: false
    // Irreversible actions (delete): urgent-colored label and border.
    property bool destructive: false
    property real padX: control.theme ? control.theme.controlPaddingX : 10
    property real padY: control.theme ? control.theme.controlPaddingY : 6

    // `flat` is a stock Button property: no idle chrome.
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    font.family: control.theme ? control.theme.fontFamily : "monospace"
    font.pixelSize: control.theme ? control.theme.fontBody : 12
    leftPadding: padX + control.ringWidth
    rightPadding: padX + control.ringWidth
    topPadding: padY + control.ringWidth
    bottomPadding: padY + control.ringWidth
    // Qt 6.x templates report a zero implicit height for a Text content item,
    // so size from the content explicitly (same workaround as rusty-hermes).
    implicitWidth: Math.max(control.theme ? control.theme.controlHeight : 28,
                            contentItem.implicitWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(control.theme ? control.theme.controlHeight : 28,
                             contentItem.implicitHeight + topPadding + bottomPadding)

    readonly property var t: control.theme
    readonly property bool ringed: control.activeFocus
    // Reserve the focus ring on every side so a borderless idle button does
    // not grow by a pixel when focused (the shell's Button does the same).
    readonly property int ringWidth: control.t ? control.t.focusBorderWidth : 1

    Behavior on scale {
        NumberAnimation { duration: 120 }
    }
    scale: down ? 0.97 : 1

    contentItem: Text {
        text: control.text
        font: control.font
        color: !control.enabled
               ? (control.t ? control.t.alpha(control.t.foreground, 0.5) : "#808080")
               : control.primary ? (control.t ? control.t.background : "#000000")
               : control.destructive ? (control.t ? control.t.urgent : "#ff8b8b")
               : control.t ? control.t.foreground : "#ffffff"
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }

    background: Rectangle {
        radius: control.t ? control.t.cornerRadius : 0
        color: control.primary
               ? (control.down ? Qt.darker(control.t ? control.t.accent : "#8ab4ff", 1.25)
                               : (control.t ? control.t.accent : "#8ab4ff"))
               : control.down ? (control.t ? control.t.pressedFill : "#333333")
               : control.ringed ? (control.t ? control.t.focusFill : "transparent")
               : control.hovered ? (control.t ? control.t.hoverFill : "#222222")
               : control.highlighted ? (control.t ? control.t.selectedFill : "#222222")
               : control.flat ? "transparent"
               : control.t ? control.t.normalFill : "transparent"
        border.width: control.primary ? 0
                      : control.ringed ? control.ringWidth
                      : control.hovered ? (control.t ? control.t.hoverBorderWidth : 1)
                      : (control.bordered || control.highlighted)
                        && control.t && control.t.selectedBorderWidth > 0
                        ? control.t.selectedBorderWidth
                      : control.bordered ? (control.t ? control.t.normalBorderWidth : 1) : 0
        border.color: control.ringed ? (control.t ? control.t.focusBorder : "#8ab4ff")
                      : control.destructive ? (control.t ? control.t.urgent : "#ff8b8b")
                      : control.hovered ? (control.t ? control.t.hoverBorder : "#444444")
                      : control.t ? control.t.normalBorder : "#444444"
    }
}
