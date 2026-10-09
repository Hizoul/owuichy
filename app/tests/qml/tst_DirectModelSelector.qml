import QtQuick
import QtQuick.Controls
import QtTest
import "../../qml"

Rectangle {
    width: 480
    height: 240

    DirectModelSelector {
        id: selector
        anchors.top: parent.top
        width: parent.width
        modelNames: ["local-model", "cloud-model"]
        selectedModel: "local-model"
    }

    TestCase {
        name: "DirectModelSelector"
        when: windowShown
        property string chosenModel: ""

        function init() {
            chosenModel = ""
            selector.selectedModel = "local-model"
            selector.modelSelected.connect(function(modelId) { chosenModel = modelId })
        }

        function test_showsCurrentDirectModel() {
            compare(selector.currentIndex, 0)
            compare(selector.displayText, "local-model")
        }

        function test_selectsOnlyTheChosenDirectModel() {
            selector.activated(1)

            compare(chosenModel, "cloud-model")
            compare(selector.selectedModel, "local-model",
                    "the selector emits a choice without mutating its owner")
        }

        function test_unlistedCurrentModelRemainsVisibleUntilAChoiceIsMade() {
            selector.selectedModel = "custom-model"
            compare(selector.currentIndex, -1)
            compare(selector.displayText, "custom-model")
        }
    }
}
