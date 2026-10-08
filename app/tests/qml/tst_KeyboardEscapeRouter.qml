import QtQuick
import QtTest

Rectangle {
    id: testWindow
    width: 480
    height: 320
    color: "transparent"

    TestCase {
        name: "KeyboardEscapeRouter"
        when: windowShown
        property var router
        property string lastAction

        function init() {
            router.overlayOpen = false
            router.editorFocused = false
            router.busy = false
            router.canStop = false
            lastAction = ""
        }

        function initTestCase() {
            const component = Qt.createComponent(
                Qt.resolvedUrl("../../qml/KeyboardEscapeRouter.qml"))
            verify(component.status === Component.Ready, component.errorString())
            router = component.createObject(testWindow)
            verify(router !== null)
            router.actionRequested.connect(function(action) { lastAction = action })
        }

        function cleanupTestCase() {
            router.destroy()
            router = null
        }

        function test_overlayDismissesBeforeEditorOrGeneration() {
            router.overlayOpen = true
            router.editorFocused = true
            router.busy = true
            router.canStop = true
            router.dispatch()
            compare(lastAction, "dismiss-overlay")
        }

        function test_editorIsLeftBeforeActiveGenerationStops() {
            router.overlayOpen = false
            router.editorFocused = true
            router.busy = true
            router.canStop = true
            router.dispatch()
            compare(lastAction, "leave-editor")
        }

        function test_cancellableGenerationStopsBeforeWindowCloses() {
            router.editorFocused = false
            router.busy = true
            router.canStop = true
            router.dispatch()
            compare(lastAction, "stop")
        }

        function test_laterEscapeClosesWindowWhenNoOtherLayerExists() {
            router.busy = false
            router.canStop = false
            router.dispatch()
            compare(lastAction, "close")
        }
    }
}
