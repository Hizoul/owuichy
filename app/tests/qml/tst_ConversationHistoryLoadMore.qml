import QtQuick
import QtTest
import "../../qml"

Rectangle {
    width: 480
    height: 240

    ConversationHistoryLoadMore {
        id: historyButton
        anchors.top: parent.top
        width: parent.width
        hasMore: true
    }

    TestCase {
        name: "ConversationHistoryLoadMore"
        when: windowShown
        property int requests: 0

        function init() {
            requests = 0
            historyButton.hasMore = true
            historyButton.loading = false
        }

        function test_loadActionRequestsAnotherPage() {
            historyButton.loadRequested.connect(function() { requests++ })
            mouseClick(historyButton)
            compare(requests, 1)
        }

        function test_buttonTracksMoreAndLoadingStates() {
            verify(historyButton.visible)
            historyButton.loading = true
            verify(!historyButton.enabled)
            verify(historyButton.text.includes("Loading"))
            historyButton.loading = false
            historyButton.hasMore = false
            verify(!historyButton.visible)
        }
    }
}
