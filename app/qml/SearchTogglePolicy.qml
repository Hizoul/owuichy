import QtQuick

QtObject {
    id: root

    property bool busy: false
    property bool hasSelectedInstance: false
    property bool capabilityKnown: false
    property bool webSearchAvailable: false

    readonly property bool toggleEnabled: !busy
        && hasSelectedInstance
        && (!capabilityKnown || webSearchAvailable)
    readonly property bool defaultEnabled: webSearchAvailable
    readonly property string tooltipText: busy
        ? qsTr("Search is unavailable while a response is active.")
        : !hasSelectedInstance
            ? qsTr("Configure and select an Open WebUI instance to use Search.")
            : capabilityKnown && !webSearchAvailable
                ? qsTr("Search is disabled for this Open WebUI account or instance.")
                : !capabilityKnown
                    ? qsTr("Open WebUI does not report Search availability here; the server will validate your request.")
                    : qsTr("Search uses the selected Open WebUI instance.")
}
