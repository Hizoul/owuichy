import QtQuick

// Window layout mode for the conversation history and the chat.
//
// - chat: the transcript/composer fill the window. With no conversation
//   selected this is the "draft" an empty window opens on: the composer is
//   focused and the first send creates the conversation.
// - full-screen history: the history/search view takes the whole window and
//   the chat panel is hidden. History and chat detail are never shown
//   full-screen at the same time.
// - settings: opening settings always leaves full-screen history.
QtObject {
    id: root

    property string activeConversationId: ""
    property bool settingsVisible: false
    property bool historyFullScreen: false

    readonly property bool railMode: false
    readonly property bool chatVisible: !settingsVisible && !historyFullScreen
    readonly property bool draft: activeConversationId.length === 0 && !historyFullScreen

    function openHistory() {
        historyFullScreen = true
    }

    function closeHistory() {
        historyFullScreen = false
    }

    // Selecting a conversation always returns from full-screen history to chat detail.
    function openConversation() {
        historyFullScreen = false
    }

    onSettingsVisibleChanged: {
        if (settingsVisible)
            historyFullScreen = false
    }
}
