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

        function test_emptyWindowOpensOnADraftChat() {
            verify(mode.draft, "no conversation selected is the draft state")
            verify(mode.chatVisible, "the draft shows the chat panel with the composer")
            verify(!mode.historyFullScreen)
        }

        function test_selectedConversationKeepsChatFullScreen() {
            mode.activeConversationId = "conversation-1"

            verify(mode.chatVisible, "the transcript takes the window")
            verify(!mode.draft)
        }

        function test_openingHistoryHidesChatDetail() {
            mode.activeConversationId = "conversation-1"

            mode.openHistory()

            verify(mode.historyFullScreen)
            verify(!mode.chatVisible, "full-screen history must hide the chat panel")
        }

        function test_closingHistoryRestoresChat() {
            mode.activeConversationId = "conversation-1"
            mode.openHistory()

            mode.closeHistory()

            verify(!mode.historyFullScreen)
            verify(mode.chatVisible)
        }

        function test_closingHistoryOnADraftStillShowsChat() {
            mode.openHistory()

            mode.closeHistory()

            verify(mode.chatVisible)
            verify(mode.draft)
        }

        function test_openingAConversationLeavesFullScreenHistory() {
            mode.activeConversationId = "conversation-1"
            mode.openHistory()

            mode.activeConversationId = "conversation-2"
            mode.openConversation()

            verify(!mode.historyFullScreen)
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
