import QtQuick
import QtQuick.Controls
import QtTest
import "../../qml"

Rectangle {
    id: testWindow
    width: 640
    height: 480
    color: "transparent"

    TextField {
        id: beforeTranscript
        objectName: "beforeTranscript"
        anchors.left: parent.left
        anchors.top: parent.top
        width: 120
    }

    KeyboardTranscript {
        id: transcriptView
        anchors.left: parent.left
        y: beforeTranscript.height
        width: parent.width
        height: parent.height - beforeTranscript.height - afterTranscript.height
        messageLines: ["Question", "Answer", "Another question"]
        messageRoles: ["user", "assistant", "user"]
        canNavigatePreviousBranch: true
        canNavigateNextBranch: true
    }

    TextField {
        id: afterTranscript
        objectName: "afterTranscript"
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        width: 120
    }

    TestCase {
        name: "KeyboardTranscript"
        when: windowShown
        property var transcript
        property int editedIndex: -1
        property int regeneratedIndex: -1
        property int branchDirection: 0

        function initTestCase() {
            transcript = transcriptView
        }

        function cleanupTestCase() { transcript = null }

        function init() {
            editedIndex = -1
            regeneratedIndex = -1
            branchDirection = 0
            transcript.messageLines = ["Question", "Answer", "Another question"]
            transcript.messageRoles = ["user", "assistant", "user"]
            transcript.listView.currentIndex = 0
        }

        function test_vimAndArrowKeysMoveTranscriptCursor() {
            transcript.listView.forceActiveFocus()
            keyClick("j")
            compare(transcript.listView.currentIndex, 1)
            keyClick(Qt.Key_Up)
            compare(transcript.listView.currentIndex, 0)
        }

        function test_editAndRegenerateTargetOnlyEligibleFocusedRoles() {
            transcript.editRequested.connect(function(index) { editedIndex = index })
            transcript.regenerateRequested.connect(function(index) { regeneratedIndex = index })
            transcript.listView.forceActiveFocus()

            keyClick("e")
            compare(editedIndex, 0)
            transcript.listView.currentIndex = 1
            keyClick("r")
            compare(regeneratedIndex, 1)
            transcript.listView.currentIndex = 2
            keyClick("r")
            compare(regeneratedIndex, 1)
        }

        function test_leftRightEmitBranchNavigation() {
            transcript.branchRequested.connect(function(direction, index) {
                branchDirection = direction
                editedIndex = index
            })
            transcript.canNavigatePreviousBranch = true
            transcript.canNavigateNextBranch = true
            transcript.branchAvailability = function(index, direction) { return true }
            transcript.listView.forceActiveFocus()
            transcript.listView.currentIndex = 1
            keyClick(Qt.Key_Left)
            compare(branchDirection, -1)
            compare(editedIndex, 1)
            keyClick(Qt.Key_Right)
            compare(branchDirection, 1)
        }

        function test_leftRightDoNotRequestUnavailableBranch() {
            transcript.canNavigatePreviousBranch = false
            transcript.canNavigateNextBranch = false
            transcript.branchAvailability = function(index, direction) { return false }
            transcript.branchRequested.connect(function(direction) {
                branchDirection = direction
            })
            transcript.listView.forceActiveFocus()
            branchDirection = 0

            keyClick(Qt.Key_Left)
            keyClick(Qt.Key_Right)

            compare(branchDirection, 0)
        }

        function test_transcriptIsOneTabStopBetweenAdjacentRegions() {
            beforeTranscript.forceActiveFocus()
            keyClick(Qt.Key_Tab)
            verify(transcript.listView.activeFocus,
                   "Tab should focus the transcript list rather than a message action")

            keyClick(Qt.Key_Tab)
            verify(afterTranscript.activeFocus,
                   "the next Tab should leave the transcript as one focus stop")

            keyClick(Qt.Key_Tab, Qt.ShiftModifier)
            verify(transcript.listView.activeFocus,
                   "Shift+Tab should return to the transcript's single focus stop")

            keyClick(Qt.Key_Tab, Qt.ShiftModifier)
            verify(beforeTranscript.activeFocus,
                   "the previous Tab should leave the transcript")
        }

        function test_messageTextCanBeSelectedAndCopied() {
            const row = transcript.listView.itemAtIndex(0)
            const body = findChild(row, "messageBody")
            verify(body !== null, "message rows should expose selectable text")

            body.selectAll()
            compare(body.selectedText, "Question")
            body.forceActiveFocus()
            keyClick(Qt.Key_C, Qt.ControlModifier)
            compare(body.selectedText, "Question")
        }

        function test_codeBlockTextCanBeSelectedAndCopied() {
            transcript.messageLines = ["<pre><code>let answer = 42;</code></pre>"]
            transcript.messageRoles = ["assistant"]
            wait(0)
            const body = findChild(transcript.listView.itemAtIndex(0), "messageBody")
            verify(body !== null)

            body.selectAll()
            verify(body.selectedText.includes("let answer = 42;"),
                   "formatted code should remain selectable as text")
            body.forceActiveFocus()
            keyClick(Qt.Key_C, Qt.ControlModifier)
            verify(body.selectedText.includes("let answer = 42;"))
        }

        function test_liveAssistantOutputRendersInItsTranscriptRow() {
            transcript.messageLines = ["Question", ""]
            transcript.messageRoles = ["user", "assistant"]
            verify("streamingText" in transcript,
                   "transcript should accept live assistant output")
            transcript.streamingText = "partial response"
            wait(0)
            const body = findChild(transcript.listView.itemAtIndex(1), "streamingBody")
            verify(body !== null)
            compare(body.textFormat, TextEdit.PlainText)
            body.selectAll()
            compare(body.selectedText, "partial response")
        }
    }
}
