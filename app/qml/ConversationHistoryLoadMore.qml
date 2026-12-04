import QtQuick
import QtQuick.Controls

// "Older conversations" affordance at the end of the history list. Paints
// as a flat Omarchy button (no stock chrome).
OButton {
    id: root

    property bool hasMore: false
    property bool loading: false

    signal loadRequested()

    flat: true
    visible: hasMore
    enabled: hasMore && !loading
    text: loading
        ? qsTr("Loading older conversations…")
        : qsTr("Load older conversations")
    Accessible.name: text

    onClicked: loadRequested()
}
