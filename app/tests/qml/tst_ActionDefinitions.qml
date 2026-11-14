import QtQuick
import QtTest
import "../../qml"

Rectangle {
    id: testWindow
    width: 480
    height: 320
    color: "transparent"

    ActionDefinitions {
        id: actions
    }

    ShortcutRegistry {
        id: registry
        definitions: actions.definitions
    }

    TestCase {
        name: "ActionDefinitions"
        when: windowShown

        function init() {
            registry.resetAll()
        }

        function definitionFor(actionId) {
            return actions.definitions.find(function(item) { return item.id === actionId })
        }

        function test_actionIdsAreUnique() {
            const ids = actions.definitions.map(function(item) { return item.id })
            compare(ids.filter(function(id, index) { return ids.indexOf(id) !== index }).length, 0)
        }

        function test_focusSearchOpensFullScreenHistoryWithSlashAndCtrlF() {
            compare(registry.sequencesFor("focus-search").join(" "), "/ Ctrl+F")
            verify(definitionFor("focus-search").label.indexOf("full screen") >= 0)
        }

        function test_listAndComposerFocusKeepCtrlAliases() {
            compare(registry.sequencesFor("focus-list").join(" "), "Ctrl+J Ctrl+K")
            compare(registry.sequencesFor("focus-composer").join(" "), "i Ctrl+I")
        }

        function test_openConversationAndPaletteKeysAreUnchanged() {
            compare(registry.sequencesFor("open-conversation").join(" "), "Enter")
            compare(registry.sequencesFor("show-palette").join(" "), "?")
        }

        function test_closeHistoryIsRegisteredForThePaletteWithoutADirectChord() {
            const definition = definitionFor("close-history")
            verify(definition !== undefined, "close-history must be a registered action")
            compare(definition.group, "Navigation")
            compare(registry.sequencesFor("close-history").length, 0,
                    "Escape is routed through the layered overlay, not a direct chord")
        }

        function test_closeHistoryAcceptsAUserChordWithoutConflicts() {
            verify(registry.setBinding("close-history", "Ctrl+Shift+H"))
            compare(registry.bindingText("close-history"), "Ctrl+Shift+H")
        }

        function test_closeHistoryRejectsEscapeBecauseStopOwnsIt() {
            verify(!registry.setBinding("close-history", "Escape"))
            verify(registry.errorMessage.indexOf("already assigned") >= 0)
        }
    }
}
