import QtQuick
import QtTest

Rectangle {
    id: testWindow
    width: 500
    height: 360
    color: "transparent"

    TestCase {
        name: "ShortcutRegistry"
        when: windowShown
        property var registry

        function init() {
            registry.resetAll()
        }

        function initTestCase() {
            const component = Qt.createComponent(
                Qt.resolvedUrl("../../qml/ShortcutRegistry.qml"))
            verify(component.status === Component.Ready, component.errorString())
            registry = component.createObject(testWindow, {
                definitions: [
                    { id: "focus", scope: "composer", defaultShortcuts: ["i", "Ctrl+I"] },
                    { id: "new-chat", scope: "global", defaultShortcuts: ["Ctrl+N"] }
                ]
            })
            verify(registry !== null)
        }

        function cleanupTestCase() {
            registry.destroy()
            registry = null
        }

        function test_textualBindingOverridesAndResetRestoresDefaults() {
            verify(registry.setBinding("focus", "Alt+Q"))
            compare(registry.bindingText("focus"), "Alt+Q")
            registry.resetBinding("focus")
            compare(registry.bindingText("focus"), "i / Ctrl+I")
        }

        function test_conflictsAreRejectedWithoutChangingBinding() {
            verify(!registry.setBinding("new-chat", "Ctrl+I"))
            verify(registry.errorMessage.indexOf("already assigned") >= 0)
            compare(registry.bindingText("new-chat"), "Ctrl+N")
        }

        function test_conflictIncludesDifferentButOverlappingScopes() {
            verify(registry.setBinding("focus", "Alt+R"))
            verify(!registry.setBinding("new-chat", "Alt+R"))
        }

        function test_resetIsRejectedWhenItsDefaultWasReassignedElsewhere() {
            verify(registry.setBinding("focus", "Alt+R"))
            verify(registry.setBinding("new-chat", "Ctrl+I"))

            verify(!registry.resetBinding("focus"))
            compare(registry.bindingText("focus"), "Alt+R")
            verify(registry.errorMessage.indexOf("conflict") >= 0)
        }

        function test_unsupportedKeyNamesAreRejected() {
            verify(!registry.setBinding("new-chat", "Ctrl+made-up-key"))
        }

        function test_unmodifiedPrintableKeysCannotBeAssignedToGlobalActions() {
            verify(!registry.setBinding("new-chat", "q"))
        }

        function test_reservedEditingKeysAreRejected() {
            verify(!registry.setBinding("new-chat", "Ctrl+C"))
            verify(registry.errorMessage.indexOf("reserved") >= 0)
        }

        function test_recordedChordIncludesModifiersAndKeyName() {
            const event = { modifiers: Qt.ControlModifier | Qt.ShiftModifier, key: Qt.Key_P,
                            text: "p" }
            compare(registry.chordFromEvent(event), "Ctrl+Shift+P")
        }
    }
}
