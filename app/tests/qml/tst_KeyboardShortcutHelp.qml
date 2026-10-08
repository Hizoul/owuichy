import QtQuick
import QtQuick.Controls
import QtTest

Rectangle {
    id: testWindow
    width: 640
    height: 480
    color: "transparent"

    TextField {
        id: editor
        objectName: "testEditor"
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
    }

    TestCase {
        name: "KeyboardShortcutHelp"
        when: windowShown

        property var help

        function createHelp() {
            const component = Qt.createComponent(Qt.resolvedUrl("../../qml/KeyboardShortcutHelp.qml"))
            verify(component.status === Component.Ready, component.errorString())
            help = component.createObject(testWindow, {
                width: testWindow.width,
                height: testWindow.height
            })
            verify(help !== null)
            wait(0)
        }

        function cleanup() {
            if (help) {
                help.popup.close()
                help.destroy()
                help = null
            }
            editor.clear()
        }

        function test_questionOpensFloatingHelpAndFocusesSearch() {
            createHelp()
            testWindow.forceActiveFocus()

            keyClick("?")

            tryVerify(function() { return help.popup.visible }, 500,
                      "? should open the floating shortcut help")
            tryVerify(function() { return help.searchField.activeFocus }, 500,
                      "opening help should focus its search field")
        }

        function test_searchFiltersShortcutRowsAsTyped() {
            createHelp()
            help.popup.open()
            tryVerify(function() { return help.searchField.activeFocus }, 500)

            help.searchField.text = "presentation"

            compare(help.filteredActions.length, 1)
            compare(help.filteredActions[0].id, "toggle-presentation")
        }

        function test_questionRemainsLiteralInsideTextEditor() {
            createHelp()
            editor.forceActiveFocus()

            keyClick(Qt.Key_Question, Qt.ShiftModifier)

            compare(editor.text, "?")
            verify(!help.popup.visible, "typing ? in a text editor must not open help")
        }

        function test_escapeClosesTheFloatingHelp() {
            createHelp()
            help.popup.open()
            tryVerify(function() { return help.popup.visible }, 500)

            keyClick(Qt.Key_Escape)

            tryVerify(function() { return !help.popup.visible }, 500,
                      "Escape should dismiss help without closing the application")
        }
    }
}
