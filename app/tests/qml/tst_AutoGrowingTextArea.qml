import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtTest
import "../../qml"

Rectangle {
    width: 420
    height: 360

    ColumnLayout {
        anchors.fill: parent
        AutoGrowingTextArea {
            id: editor
            Layout.fillWidth: true
        }
    }

    TestCase {
        name: "AutoGrowingTextArea"
        when: windowShown

        function test_inputStartsSmallAndGrowsWithMultilineContent() {
            editor.text = ""
            wait(30)
            compare(editor.height, editor.minimumInputHeight,
                    "height=" + editor.height + " content=" + editor.contentHeight
                        + " padding=" + editor.topPadding + "+" + editor.bottomPadding)

            editor.text = "one\ntwo\nthree\nfour\nfive\nsix"
            wait(30)
            verify(editor.height > editor.minimumInputHeight,
                   "height=" + editor.height + " content=" + editor.contentHeight
                       + " text=" + editor.text)
            verify(editor.height < editor.maximumInputHeight)
        }

        function test_inputCapsHeightAndKeepsOverflowScrollable() {
            editor.text = Array(40).fill("line").join("\n")
            wait(30)
            compare(editor.height, editor.maximumInputHeight,
                    "height=" + editor.height + " content=" + editor.contentHeight)
            verify(editor.contentHeight > editor.height - editor.topPadding - editor.bottomPadding)
        }
    }
}
