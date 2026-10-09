import QtQuick
import QtQuick.Controls

ComboBox {
    id: root

    property var modelNames: []
    property string selectedModel: ""

    signal modelSelected(string modelId)

    model: modelNames
    currentIndex: modelNames.indexOf(selectedModel)
    displayText: selectedModel.length > 0 ? selectedModel : qsTr("Select Direct model")
    Accessible.name: qsTr("Direct inference model")

    onActivated: function(index) {
        if (index >= 0 && index < modelNames.length)
            modelSelected(modelNames[index])
    }
}
