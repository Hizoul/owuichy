import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

TextArea {
    id: root

    property real minimumInputHeight: 74
    property real maximumInputHeight: 180

    wrapMode: TextEdit.Wrap
    Layout.fillHeight: false
    Layout.preferredHeight: Math.min(maximumInputHeight,
        Math.max(minimumInputHeight, contentHeight + topPadding + bottomPadding))
}
