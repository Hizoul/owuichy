import QtQuick
import QtQuick.Controls

Button {
    id: root

    property bool hasMore: false
    property bool loading: false

    signal loadRequested()

    visible: hasMore
    enabled: hasMore && !loading
    text: loading
        ? qsTr("Loading older conversations…")
        : qsTr("Load older conversations")

    onClicked: loadRequested()
}
