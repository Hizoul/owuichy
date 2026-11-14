import QtQuick
import QtTest
import "../../qml"

Rectangle {
    id: testWindow
    width: 240
    height: 400
    color: "transparent"

    KeyboardConversationList {
        id: list
        width: 220
        height: 360
        titles: ["First chat", "Second chat", "Third chat"]
        conversationIds: ["a", "b", "c"]
        syncStates: ["Synced", "Local Only", "Local Only"]
        snippets: ["Plain answer text", "", "x"]
    }

    TestCase {
        name: "ConversationListSnippets"
        when: windowShown

        function rowAt(index) {
            return list.listView.itemAtIndex(index)
        }

        function snippetAt(index) {
            return findChild(rowAt(index), "conversationSnippet")
        }

        function init() {
            list.snippets = ["Plain answer text", "", "x"]
            tryVerify(function() { return rowAt(0) !== null }, 1000,
                      "the first conversation row should be instantiated")
        }

        function test_rowShowsTheSnippetBelowTheTitle() {
            const snippet = snippetAt(0)
            verify(snippet !== null, "each row should expose its snippet label")
            compare(snippet.text, "Plain answer text")
            verify(snippet.visible)
        }

        function test_snippetIsLimitedToTwoEllipsisedLines() {
            const snippet = snippetAt(0)
            compare(snippet.maximumLineCount, 2)
            compare(snippet.elide, Text.ElideRight)
            compare(snippet.wrapMode, Text.Wrap)
        }

        function test_rowWithoutSnippetHidesTheLabel() {
            const snippet = snippetAt(1)
            compare(snippet.text, "")
            verify(!snippet.visible, "an empty snippet should not take space in the row")
        }

        function test_missingSnippetEntriesDoNotBreakRows() {
            list.snippets = []
            tryVerify(function() { return snippetAt(2) !== null }, 500)
            compare(snippetAt(2).text, "")
            compare(findChild(rowAt(2), "conversationSnippet").visible, false)
        }

        function test_longSnippetIsEllipsisedWithinItsRow() {
            list.snippets = ["word ".repeat(120), "", ""]
            const snippet = snippetAt(0)
            tryVerify(function() { return snippet.truncated }, 1000,
                      "a long snippet should be elided rather than grow the row")
            verify(snippet.lineCount <= 2)
        }
    }
}
