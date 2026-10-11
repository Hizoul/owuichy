import QtQuick

QtObject {
    id: root

    property string density: "comfortable"

    readonly property real scale: density === "compact" ? 0.875 : 1.0

    function spacing(base) {
        return Math.round(base * scale)
    }

    function radius(base) {
        return Math.round(base * scale)
    }
}
