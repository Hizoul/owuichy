import QtQuick

// Window layout mode for the conversation list and transcript.
//
// - rail: a conversation is selected, so the list collapses to a narrow icon rail and the
//   transcript/composer take most of the window.
// - full-screen history: the history/search view takes the whole window and the chat panel is
//   hidden. History and chat detail are never shown full-screen at the same time.
// - settings: opening settings always leaves full-screen history.
QtObject {
    id: root

    property string activeConversationId: ""
    property bool settingsVisible: false
    property bool historyFullScreen: false

    readonly property bool railMode: activeConversationId.length > 0 && !historyFullScreen
    readonly property bool chatVisible: !settingsVisible && !historyFullScreen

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
