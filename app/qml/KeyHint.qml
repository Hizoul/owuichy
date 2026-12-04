import QtQuick

// One keycap-and-label pair for the hint bar: a boxed chord followed by a
// quiet description, in the Omarchy control chrome (square, 1px border).
Row {
    id: root

    property var theme: null
    property string key: ""
    property string label: ""
    // Hints are secondary chrome; they never take focus.
    spacing: theme ? theme.spaceXs : 3

    Rectangle {
        width: keyText.implicitWidth + (root.theme ? root.theme.spaceSm * 2 : 8)
        height: keyText.implicitHeight + (root.theme ? root.theme.spaceXs : 2)
        anchors.verticalCenter: parent.verticalCenter
        radius: root.theme ? root.theme.cornerRadius : 0
        color: root.theme ? root.theme.normalFill : "transparent"
        border.width: 1
        border.color: root.theme ? root.theme.normalBorder : "#444444"

        Text {
            id: keyText
            anchors.centerIn: parent
            text: root.key
            color: root.theme ? root.theme.foreground : "#ffffff"
            font.family: root.theme ? root.theme.fontFamily : "monospace"
            font.pixelSize: root.theme ? root.theme.fontSmall : 11
        }
    }

    Text {
        anchors.verticalCenter: parent.verticalCenter
        text: root.label
        color: root.theme ? root.theme.muted : "#aeb6c4"
        font.family: root.theme ? root.theme.fontFamily : "monospace"
        font.pixelSize: root.theme ? root.theme.fontSmall : 11
    }
}
