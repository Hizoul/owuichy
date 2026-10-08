import QtQuick
import QtTest
import "../../qml"

Rectangle {
    width: 480
    height: 320

    TestCase {
        name: "KeyboardEditorRouter"
        when: windowShown
        property var router: editorRouter

        function test_enterRoutesToSend() {
            compare(router.route(Qt.Key_Return, Qt.NoModifier, "Enter"), "send")
            compare(router.route(Qt.Key_Enter, Qt.KeypadModifier, "Enter"), "send")
        }

        function test_customSendBindingControlsComposerSendChord() {
            compare(router.route(Qt.Key_Return, Qt.ControlModifier, "Ctrl+Enter"), "send")
            compare(router.route(Qt.Key_Return, Qt.NoModifier, "Ctrl+Enter"), "ignore")
        }

        function test_shiftEnterRoutesToNewline() {
            compare(router.route(Qt.Key_Return, Qt.ShiftModifier, "Enter"), "newline")
        }

        function test_editPromptIsNotStoredAsOrdinaryComposerDraft() {
            verify(!router.canPersistComposerDraft("source-message-id"))
            verify(router.canPersistComposerDraft(""))
        }

        function test_escapeLeavesEditorAndOtherKeysPassThrough() {
            compare(router.route(Qt.Key_Escape, Qt.NoModifier, "Enter"), "leave-editor")
            compare(router.route(Qt.Key_A, Qt.NoModifier, "Enter"), "ignore")
        }
    }

    KeyboardEditorRouter { id: editorRouter }
}
