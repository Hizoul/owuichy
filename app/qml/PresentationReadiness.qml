import QtQuick

QtObject {
    id: root

    property bool integrationEnabled: false
    property bool windowVisible: false
    property bool presentationPending: false

    readonly property real opacity: integrationEnabled && windowVisible
        && presentationPending ? 0 : 1
}
