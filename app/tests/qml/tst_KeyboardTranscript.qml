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
            transcript.followingTail = true
            transcript.streamingText = ""
            transcript.reasoningExpandedByDefault = false
            transcript.conversationId = "test-conversation"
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

        function test_messageRowsUseDocumentFlowInsteadOfAlternatingCards() {
            wait(0)
            const background = transcript.listView.itemAtIndex(0).background
            compare(background.color.a, 0,
                    "messages should sit on the transcript surface without alternating cards")
        }

        function test_messageActionsAreQuietUntilTheRowIsHoveredOrFocused() {
            afterTranscript.forceActiveFocus()
            wait(0)
            const row = transcript.listView.itemAtIndex(0)
            const editAction = findChild(row, "editMessageButton")
            verify(editAction !== null, "user messages should expose their edit action")
            verify(!editAction.visible,
                   "message actions should not occupy the transcript until interaction")

            transcript.listView.forceActiveFocus()
            verify(editAction.visible,
                   "keyboard focus on a message row should reveal its actions")
        }

        function test_hoveringAMessageDrawsAnAccentOutlineAndNeverAFill() {
            transcript.listView.currentIndex = 0
            afterTranscript.forceActiveFocus()
            wait(0)
            const row = transcript.listView.itemAtIndex(1)
            compare(row.background.border.width, 0, "no outline while the pointer is elsewhere")

            mouseMove(row, row.width / 2, row.height / 2)
            wait(30)
            verify(row.hovered, "the pointer is over the row")
            compare(row.background.border.width, 1)
            compare(row.background.border.color, transcript.accent,
                    "the outline follows the theme accent")
            compare(row.background.color.a, 0,
                    "hover must not paint a grey wash behind the message")

            mouseMove(afterTranscript, 5, 5)
            wait(30)
            verify(!row.hovered)
            compare(row.background.border.width, 0, "the outline goes away on leave")
        }

        function test_copyAnswerActionIsAvailableOnlyOnAnInteractiveAssistantRow() {
            transcript.messageRoles = ["assistant"]
            transcript.messageLines = ["<p>Complete answer</p>"]
            afterTranscript.forceActiveFocus()
            wait(0)
            const row = transcript.listView.itemAtIndex(0)
            const copyAction = findChild(row, "copyAnswerButton")
            verify(copyAction !== null)
            verify(!copyAction.visible,
                   "copy should remain quiet until the assistant row is active")

            transcript.listView.forceActiveFocus()
            verify(copyAction.visible)
            mouseClick(copyAction)
            compare(findChild(row, "messageBody").selectedText, "",
                    "copying should not leave the whole answer selected")
        }

        function test_reasoningMarkupSplitsOutOfTheAnswerForDisclosure() {
            const parts = transcript.splitReasoning(
                "<p>Answer</p><blockquote><p><strong>Reasoning</strong></p>"
                    + "<p>Private thought</p></blockquote><hr /><p>Sources</p>")
            compare(parts.answer, "<p>Answer</p><hr /><p>Sources</p>")
            compare(parts.reasoning, "<p>Private thought</p>")
        }

        function test_reasoningDisclosureStartsCollapsedAndHonorsTheDefault() {
            transcript.messageRoles = ["assistant"]
            transcript.messageLines = [
                "<p>Answer</p><blockquote><p><strong>Reasoning</strong></p>"
                    + "<p>Private thought</p></blockquote>"]
            wait(0)
            let row = transcript.listView.itemAtIndex(0)
            let toggle = findChild(row, "reasoningToggleButton")
            let body = findChild(row, "reasoningBody")
            verify(toggle !== null)
            verify(!body.visible, "reasoning should start collapsed")
            verify(!findChild(row, "messageBody").text.includes("Private thought"),
                   "reasoning should not remain in the answer body")

            mouseClick(toggle)
            verify(body.visible, "the disclosure button should reveal reasoning")

            transcript.reasoningExpandedByDefault = true
            transcript.messageLines = [
                "<p>Next answer</p><blockquote><p><strong>Reasoning</strong></p>"
                    + "<p>Another thought</p></blockquote>"]
            wait(0)
            row = transcript.listView.itemAtIndex(0)
            body = findChild(row, "reasoningBody")
            verify(body.visible, "the saved preference should expand new reasoning")
        }

        function test_sourcesAreLinksBehindAButtonWithPerSourceDetail() {
            const block = "<!--owuichy-sources:2-->"
                + "<!--owuichy-source--><a href=\"https://a.test\">A</a> <small>a.test</small>"
                + "<!--owuichy-source-detail--><p>A excerpt</p>"
                + "<!--owuichy-source--><a href=\"https://b.test\">B</a>"
                + "<!--owuichy-source-detail--><p>B excerpt</p>"
                + "<!--owuichy-sources-end-->"
            const parts = transcript.splitSources("<p>Answer</p>" + block)
            compare(parts.answer, "<p>Answer</p>")
            compare(parts.count, 2)
            verify(parts.items[0].link.includes("a.test"))
            compare(parts.items[1].detail, "<p>B excerpt</p>")

            transcript.messageRoles = ["assistant"]
            transcript.messageLines = ["<p>Answer</p>" + block]
            wait(0)
            const row = transcript.listView.itemAtIndex(0)
            const toggle = findChild(row, "sourcesToggleButton")
            compare(toggle.text, "Sources (2)")
            verify(findChild(row, "sourceLink") === null, "sources should start collapsed")
            verify(!findChild(row, "messageBody").text.includes("owuichy"))
            mouseClick(toggle)
            wait(0)
            verify(findChild(row, "sourceLink") !== null, "expanding shows the links")
            verify(findChild(row, "sourceDetail") !== null)
            verify(!findChild(row, "sourceDetail").visible, "details stay collapsed")
            mouseClick(findChild(row, "sourceDetailButton"))
            verify(findChild(row, "sourceDetail").visible)
            verify(findChild(row, "sourceDetail").text.includes("A excerpt"))
        }

        function test_sourcesShortcutTogglesTheFocusedMessage() {
            transcript.messageRoles = ["assistant"]
            transcript.messageLines = ["<p>Answer</p><!--owuichy-sources:1-->"
                + "<!--owuichy-source-->L<!--owuichy-source-detail-->D<!--owuichy-sources-end-->"]
            wait(0)
            transcript.listView.forceActiveFocus()
            const row = transcript.listView.itemAtIndex(0)
            keyClick(Qt.Key_S)
            verify(row.sourcesExpanded)
            keyClick(Qt.Key_S)
            verify(!row.sourcesExpanded)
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

        function test_liveOutputFollowsTailWhenAlreadyAtTail() {
            transcript.messageLines = [""]
            transcript.messageRoles = ["assistant"]
            transcript.streamingText = Array(20).fill("initial response").join("\n")
            wait(100)
            transcript.listView.positionViewAtEnd()
            wait(0)
            verify(transcript.followingTail,
                   "moving to the tail should enable automatic following")
            const before = transcript.listView.contentY

            transcript.streamingText = Array(80).fill("live output line").join("\n")
            wait(100)

            const tail = transcript.listView.originY
                + transcript.listView.contentHeight - transcript.listView.height

            verify(transcript.listView.contentY > before,
                   "growing live output should scroll when the reader was at the tail")
            verify(tail - transcript.listView.contentY <= 2,
                   "the viewport should remain at the transcript tail")
        }

        function test_liveOutputDoesNotMoveReaderAwayFromEarlierMessages() {
            transcript.messageLines = Array(12).fill("Earlier message").concat([""])
            transcript.messageRoles = Array(12).fill("user").concat(["assistant"])
            transcript.streamingText = "first line"
            wait(0)
            transcript.listView.positionViewAtEnd()
            wait(0)
            transcript.listView.contentY = Math.max(
                transcript.listView.originY,
                transcript.listView.contentY - 100)
            wait(0)
            verify(!transcript.followingTail,
                   "scrolling upward should disable automatic tail following")
            const readerPosition = transcript.listView.contentY

            transcript.streamingText = Array(80).fill("live output line").join("\n")
            wait(100)

            compare(transcript.listView.contentY, readerPosition,
                    "live output should not pull a reader back to the tail")
        }

        function test_shrinkingContentToFitRestoresTailFollowing() {
            transcript.messageLines = [""]
            transcript.messageRoles = ["assistant"]
            transcript.streamingText = Array(80).fill("long output line").join("\n")
            wait(100)
            transcript.listView.contentY = transcript.listView.originY
            wait(0)
            verify(!transcript.followingTail)

            transcript.streamingText = "short output"
            wait(100)
            verify(transcript.listView.contentHeight <= transcript.listView.height)
            verify(transcript.followingTail,
                   "fully visible content is at the tail even without a scroll event")
        }

        function test_switchingConversationResetsTailFollowing() {
            transcript.messageLines = Array(12).fill("Earlier message").concat([""])
            transcript.messageRoles = Array(12).fill("user").concat(["assistant"])
            transcript.streamingText = Array(20).fill("old response").join("\n")
            wait(100)
            transcript.listView.contentY = transcript.listView.originY
            wait(0)
            verify(!transcript.followingTail)

            transcript.conversationId = "next-conversation"
            transcript.messageLines = [""]
            transcript.messageRoles = ["assistant"]
            transcript.streamingText = Array(80).fill("new response").join("\n")
            wait(100)

            verify(transcript.followingTail)
            const tail = transcript.listView.originY
                + transcript.listView.contentHeight - transcript.listView.height
            verify(tail - transcript.listView.contentY <= 2,
                   "a newly selected conversation should open at its newest output")
        }

        function longMessages() {
            const paragraph = Array(60).fill("Long answer paragraph text.").join(" ")
            transcript.messageLines = [paragraph, paragraph, paragraph]
            transcript.messageRoles = ["user", "assistant", "user"]
            transcript.followingTail = false
            transcript.listView.contentY = 0
            wait(50)
        }

        function test_chordsDoNotLeakIntoPlainLetterBindings() {
            transcript.listView.forceActiveFocus()
            transcript.listView.currentIndex = 0
            keyClick("j", Qt.ControlModifier)
            compare(transcript.listView.currentIndex, 0,
                    "Ctrl+J is the list-focus chord and must not move the transcript cursor")
        }

        function test_hAndLScrollWithinTheCurrentLongMessage() {
            longMessages()
            transcript.listView.forceActiveFocus()
            transcript.listView.currentIndex = 0
            keyClick("l")
            wait(300)
            verify(transcript.listView.contentY > 0, "l should scroll down inside the message")
            const afterDown = transcript.listView.contentY
            keyClick("h")
            wait(300)
            verify(transcript.listView.contentY < afterDown, "h should scroll back up")
            compare(transcript.listView.currentIndex, 0, "h and l must not move the message cursor")
        }

        function test_halfPageAndPageKeysScrollTheTranscript() {
            longMessages()
            transcript.listView.forceActiveFocus()
            keyClick("d", Qt.ControlModifier)
            wait(300)
            const afterHalf = transcript.listView.contentY
            verify(afterHalf > 0, "Ctrl+D should scroll down half a page")
            keyClick("u", Qt.ControlModifier)
            wait(300)
            verify(transcript.listView.contentY < afterHalf, "Ctrl+U should scroll up half a page")
            keyClick(Qt.Key_PageDown)
            wait(300)
            verify(transcript.listView.contentY > afterHalf, "PageDown should scroll down a page")
            keyClick(Qt.Key_PageUp)
            wait(300)
            compare(transcript.listView.currentIndex, 0)
        }

        function test_jAndKStillMoveBetweenMessages() {
            longMessages()
            transcript.listView.forceActiveFocus()
            transcript.listView.currentIndex = 0
            keyClick("j")
            compare(transcript.listView.currentIndex, 1)
            keyClick("k")
            compare(transcript.listView.currentIndex, 0)
        }
    }
}
