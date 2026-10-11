import QtQuick
import QtTest

Rectangle {
    id: testWindow
    width: 320
    height: 200
    color: "transparent"

    TestCase {
        name: "PresentationReadiness"
        when: windowShown
        property var readiness

        function initTestCase() {
            const component = Qt.createComponent(
                Qt.resolvedUrl("../../qml/PresentationReadiness.qml"))
            verify(component.status === Component.Ready, component.errorString())
            readiness = component.createObject(testWindow)
            verify(readiness !== null)
        }

        function cleanupTestCase() {
            readiness.destroy()
            readiness = null
        }

        function init() {
            readiness.integrationEnabled = true
            readiness.windowVisible = true
            readiness.presentationPending = true
        }

        function test_anchoredWindowStaysHiddenUntilItsPresentationIsApplied() {
            compare(readiness.opacity, 0)
            readiness.presentationPending = false
            compare(readiness.opacity, 1)
        }

        function test_normalModeRemapStaysHiddenUntilItsTilingRequestCompletes() {
            compare(readiness.opacity, 0)
            readiness.presentationPending = false
            compare(readiness.opacity, 1)
        }

        function test_nativeAndPopoutWindowsRemainVisibleWhileApplying() {
            readiness.integrationEnabled = false
            compare(readiness.opacity, 1)
            readiness.integrationEnabled = true
            readiness.presentationPending = false
            compare(readiness.opacity, 1)
        }
    }
}
