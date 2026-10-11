import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

FocusScope {
    id: root
    property var messageLines: []
    property var messageRoles: []
    property string streamingText: ""
    property bool reasoningExpandedByDefault: false
    property string conversationId: ""
    property bool followingTail: true
    property bool adjustingTail: false
    property bool resettingConversation: false
    property bool tailFollowPending: false
    property real observedContentHeight: 0
    readonly property int tailFollowThreshold: 36
    property color foreground: "white"
    property color surface: "#20242b"
    property color surfaceAlt: "#292e37"
    property color accent: "#8ab4ff"
    property var metrics: null
    property bool busy: false
    property bool canNavigatePreviousBranch: false
    property bool canNavigateNextBranch: false
    property var upShortcuts: ["Up", "k"]
    property var downShortcuts: ["Down", "j"]
    property var leftShortcuts: ["Left"]
    property var rightShortcuts: ["Right"]
    property var branchAvailability: function(messageIndex, direction) { return false }
    property var editShortcuts: ["e"]
    property var regenerateShortcuts: ["r"]
    readonly property alias listView: messageList

    signal editRequested(int messageIndex)
    signal regenerateRequested(int messageIndex)
    signal branchRequested(int direction, int messageIndex)

    Component.onCompleted: observedContentHeight = messageList.contentHeight

    function followTailIfNeeded() {
        if (!followingTail || messageList.count === 0)
            return
        adjustingTail = true
        messageList.positionViewAtEnd()
        Qt.callLater(function() { root.adjustingTail = false })
    }

    function scheduleTailFollow() {
        if (!followingTail || tailFollowPending)
            return
        tailFollowPending = true
        Qt.callLater(function() {
            root.tailFollowPending = false
            root.followTailIfNeeded()
        })
    }

    function splitReasoning(html) {
        const value = String(html || "")
        const opening = "<blockquote><p><strong>Reasoning</strong></p>"
        const closing = "</blockquote>"
        const start = value.indexOf(opening)
        if (start < 0)
            return { answer: value, reasoning: "" }
        const contentStart = start + opening.length
        const end = value.indexOf(closing, contentStart)
        if (end < 0)
            return { answer: value, reasoning: "" }
        return {
            answer: value.slice(0, start) + value.slice(end + closing.length),
            reasoning: value.slice(contentStart, end)
        }
    }

    onConversationIdChanged: {
        resettingConversation = true
        followingTail = true
        Qt.callLater(function() {
            root.followTailIfNeeded()
            Qt.callLater(function() { root.resettingConversation = false })
        })
    }
    onMessageLinesChanged: scheduleTailFollow()
    onStreamingTextChanged: scheduleTailFollow()

    ListView {
        id: messageList
        anchors.fill: parent
        clip: true
        focus: true
        spacing: root.metrics ? root.metrics.spacing(12) : 12
        model: root.messageLines
        currentIndex: count > 0 ? count - 1 : -1
        activeFocusOnTab: true
        keyNavigationEnabled: false
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Conversation transcript")
        onCountChanged: root.scheduleTailFollow()
        onContentHeightChanged: {
            root.observedContentHeight = contentHeight
            // A fitting transcript has no earlier reading position to preserve.
            // Shrinking it may not emit contentYChanged (notably on Qt 6.8).
            if (contentHeight <= height)
                root.followingTail = true
            root.scheduleTailFollow()
        }
        onContentYChanged: {
            if (root.adjustingTail || root.resettingConversation
                    || Math.abs(contentHeight - root.observedContentHeight) > 0.5)
                return
            const tail = originY + contentHeight - height
            root.followingTail = tail - contentY <= root.tailFollowThreshold
        }

        Keys.onPressed: function(event) {
            const keyName = event.key === Qt.Key_Up ? "Up"
                : event.key === Qt.Key_Down ? "Down"
                : event.key === Qt.Key_Left ? "Left"
                : event.key === Qt.Key_Right ? "Right"
                : event.key >= Qt.Key_A && event.key <= Qt.Key_Z
                    ? String.fromCharCode(event.key).toLowerCase() : ""
            if (root.upShortcuts.indexOf(keyName) >= 0) {
                currentIndex = Math.max(0, currentIndex - 1)
                positionViewAtIndex(currentIndex, ListView.Contain)
                event.accepted = true
            } else if (root.downShortcuts.indexOf(keyName) >= 0) {
                currentIndex = Math.min(count - 1, currentIndex + 1)
                positionViewAtIndex(currentIndex, ListView.Contain)
                event.accepted = true
            } else if (root.leftShortcuts.indexOf(keyName) >= 0
                       && root.branchAvailability(currentIndex, -1)) {
                root.branchRequested(-1, currentIndex)
                event.accepted = true
            } else if (root.rightShortcuts.indexOf(keyName) >= 0
                       && root.branchAvailability(currentIndex, 1)) {
                root.branchRequested(1, currentIndex)
                event.accepted = true
            } else if (root.editShortcuts.indexOf(keyName) >= 0
                       && root.messageRoles[currentIndex] === "user" && !root.busy) {
                root.editRequested(currentIndex)
                event.accepted = true
            } else if (root.regenerateShortcuts.indexOf(keyName) >= 0
                       && root.messageRoles[currentIndex] === "assistant" && !root.busy) {
                root.regenerateRequested(currentIndex)
                event.accepted = true
            }
        }

        delegate: ItemDelegate {
            id: messageRow
            required property int index
            required property string modelData
            readonly property var renderedParts: root.splitReasoning(modelData)
            property bool reasoningExpansionOverridden: false
            property bool reasoningExpandedOverride: false
            readonly property bool reasoningExpanded: reasoningExpansionOverridden
                ? reasoningExpandedOverride : root.reasoningExpandedByDefault
            readonly property bool isStreamingMessage:
                index === messageList.count - 1
                    && root.messageRoles[index] === "assistant"
                    && root.streamingText.length > 0
            width: messageList.width
            height: messageContent.implicitHeight
                + (root.metrics ? root.metrics.spacing(24) : 24)
            highlighted: index === messageList.currentIndex && messageList.activeFocus
            Accessible.name: (root.messageRoles[index] || "message") + ": " + modelData
            Accessible.role: Accessible.ListItem
            onModelDataChanged: reasoningExpansionOverridden = false
            onClicked: messageList.currentIndex = index
            background: Rectangle {
                radius: 0
                color: "transparent"
                border.width: messageRow.highlighted ? 2 : 0
                border.color: root.accent
            }
            contentItem: ColumnLayout {
                id: messageContent
                spacing: 4
                TextEdit {
                    id: messageBody
                    objectName: "messageBody"
                    Layout.fillWidth: true
                    visible: !messageRow.isStreamingMessage
                    text: messageRow.renderedParts.answer
                    textFormat: TextEdit.RichText
                    color: root.foreground
                    wrapMode: TextEdit.Wrap
                    readOnly: true
                    selectByMouse: true
                    persistentSelection: true
                    activeFocusOnTab: false
                    onLinkActivated: function(link) {
                        if (link.startsWith("https://") || link.startsWith("http://"))
                            Qt.openUrlExternally(link)
                    }
                    padding: root.metrics ? root.metrics.spacing(12) : 12
                }
                ColumnLayout {
                    objectName: "reasoningDisclosure"
                    Layout.fillWidth: true
                    visible: !messageRow.isStreamingMessage
                        && messageRow.renderedParts.reasoning.length > 0
                    spacing: root.metrics ? root.metrics.spacing(4) : 4
                    Button {
                        objectName: "reasoningToggleButton"
                        Layout.alignment: Qt.AlignLeft
                        text: messageRow.reasoningExpanded
                            ? qsTr("Hide reasoning") : qsTr("Show reasoning")
                        Accessible.name: messageRow.reasoningExpanded
                            ? qsTr("Hide reasoning") : qsTr("Show reasoning")
                        onClicked: {
                            messageRow.reasoningExpandedOverride = !messageRow.reasoningExpanded
                            messageRow.reasoningExpansionOverridden = true
                        }
                    }
                    TextEdit {
                        objectName: "reasoningBody"
                        Layout.fillWidth: true
                        visible: messageRow.reasoningExpanded
                        text: messageRow.renderedParts.reasoning
                        textFormat: TextEdit.RichText
                        color: root.foreground
                        wrapMode: TextEdit.Wrap
                        readOnly: true
                        selectByMouse: true
                        persistentSelection: true
                        activeFocusOnTab: false
                        padding: root.metrics ? root.metrics.spacing(12) : 12
                    }
                }
                TextEdit {
                    objectName: "streamingBody"
                    Layout.fillWidth: true
                    visible: messageRow.isStreamingMessage
                    text: root.streamingText
                    textFormat: TextEdit.PlainText
                    color: root.foreground
                    wrapMode: TextEdit.Wrap
                    readOnly: true
                    selectByMouse: true
                    persistentSelection: true
                    activeFocusOnTab: false
                    padding: root.metrics ? root.metrics.spacing(12) : 12
                }
                Button {
                    objectName: "editMessageButton"
                    Layout.alignment: Qt.AlignRight
                    activeFocusOnTab: false
                    visible: root.messageRoles[messageRow.index] === "user"
                        && (messageRow.hovered || messageRow.highlighted)
                    enabled: visible && !root.busy
                    text: qsTr("Edit & Resubmit")
                    onClicked: root.editRequested(messageRow.index)
                }
                Button {
                    objectName: "regenerateMessageButton"
                    Layout.alignment: Qt.AlignRight
                    activeFocusOnTab: false
                    visible: root.messageRoles[messageRow.index] === "assistant"
                        && (messageRow.hovered || messageRow.highlighted)
                    enabled: visible && !root.busy
                    text: qsTr("Regenerate")
                    onClicked: root.regenerateRequested(messageRow.index)
                }
                Button {
                    objectName: "copyAnswerButton"
                    Layout.alignment: Qt.AlignRight
                    activeFocusOnTab: false
                    visible: root.messageRoles[messageRow.index] === "assistant"
                        && !messageRow.isStreamingMessage
                        && (messageRow.hovered || messageRow.highlighted)
                    text: qsTr("Copy answer")
                    Accessible.name: qsTr("Copy assistant answer")
                    onClicked: {
                        messageBody.selectAll()
                        messageBody.copy()
                        messageBody.deselect()
                    }
                }
            }
        }
    }
}
