import QtQuick
import QtTest
import "../../qml"

Rectangle {
    id: testWindow
    width: 480
    height: 320
    color: "transparent"

    ChatDetailMode {
        id: mode
    }

    TestCase {
        name: "ChatDetailMode"
        when: windowShown

        function init() {
            mode.activeConversationId = ""
            mode.settingsVisible = false
            mode.historyFullScreen = false
        }

        function test_selectedConversationCollapsesListToRail() {
            mode.activeConversationId = "conversation-1"

            verify(mode.railMode, "a selected conversation should show the icon rail")
            verify(mode.chatVisible, "the transcript should stay visible with the rail")
        }

        function test_withoutSelectionTheFullListStaysExpanded() {
            verify(!mode.railMode)
            verify(mode.chatVisible)
        }

        function test_openingHistoryReplacesRailAndChatDetail() {
            mode.activeConversationId = "conversation-1"

            mode.openHistory()

            verify(mode.historyFullScreen)
            verify(!mode.railMode, "full-screen history must not also show the rail")
            verify(!mode.chatVisible, "full-screen history must hide the chat panel")
        }

        function test_closingHistoryRestoresRailAndChat() {
            mode.activeConversationId = "conversation-1"
            mode.openHistory()

            mode.closeHistory()

            verify(!mode.historyFullScreen)
            verify(mode.railMode)
            verify(mode.chatVisible)
        }

        function test_openingAConversationLeavesFullScreenHistory() {
            mode.activeConversationId = "conversation-1"
            mode.openHistory()

            mode.activeConversationId = "conversation-2"
            mode.openConversation()

            verify(!mode.historyFullScreen)
            verify(mode.railMode)
            compare(mode.activeConversationId, "conversation-2")
        }

        function test_settingsLeavesFullScreenHistory() {
            mode.activeConversationId = "conversation-1"
            mode.openHistory()

            mode.settingsVisible = true

            verify(!mode.historyFullScreen, "settings and full-screen history are exclusive")
            verify(!mode.chatVisible, "settings replaces the chat panel")
        }
    }
}
