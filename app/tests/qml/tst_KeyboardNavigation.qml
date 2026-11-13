import QtQuick
import QtQuick.Controls
import QtTest

Rectangle {
    id: testWindow
    width: 640
    height: 480
    color: "transparent"

    TestCase {
        name: "KeyboardNavigation"
        when: windowShown

        property var conversationList
        property var activatedConversation

        function createConversationList() {
            const component = Qt.createComponent(Qt.resolvedUrl("../../qml/KeyboardConversationList.qml"))
            verify(component.status === Component.Ready, component.errorString())
            conversationList = component.createObject(testWindow, {
                width: testWindow.width,
                height: testWindow.height - composer.height,
                titles: ["First", "Retained conversation"],
                conversationIds: ["first-id", "retained-id"],
                activeConversationId: "retained-id",
                composerTarget: composer
            })
            verify(conversationList !== null)
            conversationList.activated.connect(function(id) { activatedConversation = id })
            wait(0)
        }

        function cleanup() {
            if (conversationList) {
                conversationList.destroy()
                conversationList = null
            }
            activatedConversation = ""
        }

        function test_opensWithRetainedConversationFocused() {
            createConversationList()

            compare(conversationList.listView.currentIndex, 1)
            tryVerify(function() { return conversationList.listView.activeFocus }, 500,
                      "the conversation list should receive initial keyboard focus")
        }

        function test_arrowNavigationShowsCursorWithoutChangingSelectedConversation() {
            createConversationList()
            conversationList.listView.forceActiveFocus()

            keyClick(Qt.Key_Up)

            compare(conversationList.listView.currentIndex, 0)
            verify(conversationList.listView.itemAtIndex(0).keyboardCurrent,
                   "the arrow-selected row should show the keyboard cursor")
            compare(conversationList.listView.itemAtIndex(0).background.border.width, 2)
            verify(conversationList.listView.itemAtIndex(1).highlighted,
                   "the active conversation remains selected before Enter")
            compare(conversationList.listView.itemAtIndex(1).background.border.width, 0)
        }

        function test_vimNavigationMovesCursorWithoutSwitchingConversation() {
            createConversationList()
            conversationList.listView.forceActiveFocus()

            keyClick("k")

            compare(conversationList.listView.currentIndex, 0)
            compare(activatedConversation, "")
            verify(conversationList.listView.itemAtIndex(1).highlighted,
                   "Vim navigation must not change the active conversation")
        }

        function test_enterActivatesRetainedConversationAndFocusesComposer() {
            createConversationList()
            conversationList.listView.forceActiveFocus()

            keyClick(Qt.Key_Return)

            compare(activatedConversation, "retained-id")
            verify(composer.activeFocus, "Enter should move focus to the composer")
        }

        function test_mouseSelectionDoesNotMoveFocusToComposer() {
            createConversationList()

            mouseClick(conversationList.listView, 20, 24)

            compare(activatedConversation, "first-id")
            verify(!composer.activeFocus, "mouse selection should retain its existing focus behavior")
        }

        function test_conversationListAndRowsExposeAccessibleNames() {
            createConversationList()
            conversationList.syncStates = ["Synced", "Temporary"]

            compare(conversationList.listView.Accessible.role, Accessible.List)
            compare(conversationList.listView.Accessible.name, "Conversations")
            compare(conversationList.listView.itemAtIndex(1).Accessible.role, Accessible.ListItem)
            compare(conversationList.listView.itemAtIndex(1).Accessible.name,
                    "Conversation: Retained conversation. Sync status: Temporary")
        }

        function test_tabMovesFromConversationListToComposerAndShiftTabReturns() {
            createConversationList()
            conversationList.listView.forceActiveFocus()

            keyClick(Qt.Key_Tab)
            verify(composer.activeFocus, "Tab should advance from the list to the composer")

            keyClick(Qt.Key_Tab, Qt.ShiftModifier)
            verify(conversationList.listView.activeFocus,
                   "Shift+Tab should return from the composer to the list")
        }
    }

    TextField {
        id: composer
        objectName: "testComposer"
        anchors.bottom: parent.bottom
        width: parent.width
    }
}
