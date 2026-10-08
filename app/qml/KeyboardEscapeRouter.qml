import QtQuick

Item {
    id: root
    property bool overlayOpen: false
    property bool editorFocused: false
    property bool busy: false
    property bool canStop: false

    signal actionRequested(string action)

    function dispatch() {
        if (overlayOpen)
            root.actionRequested("dismiss-overlay")
        else if (editorFocused)
            root.actionRequested("leave-editor")
        else if (busy && canStop)
            root.actionRequested("stop")
        else
            root.actionRequested("close")
    }
}
