import QtQuick
import QtTest

Rectangle {
    id: testWindow
    width: 640
    height: 480
    color: "transparent"

    TestCase {
        name: "KeyboardTranscript"
        when: windowShown
        property var transcript
        property int editedIndex: -1
        property int regeneratedIndex: -1
        property int branchDirection: 0

        function initTestCase() {
            const component = Qt.createComponent(
                Qt.resolvedUrl("../../qml/KeyboardTranscript.qml"))
            verify(component.status === Component.Ready, component.errorString())
            transcript = component.createObject(testWindow, {
                width: testWindow.width,
                height: testWindow.height,
                messageLines: ["Question", "Answer", "Another question"],
                messageRoles: ["user", "assistant", "user"],
                canNavigatePreviousBranch: true,
                canNavigateNextBranch: true
            })
            verify(transcript !== null)
        }

        function cleanupTestCase() {
            transcript.destroy()
            transcript = null
        }

        function init() {
            editedIndex = -1
            regeneratedIndex = -1
            branchDirection = 0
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
    }
}
