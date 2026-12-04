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
    // Omarchy control tokens (OTheme). Null in the unit tests, where the
    // buttons fall back to their own defaults.
    property var theme: null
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
    property var toggleSourcesShortcuts: ["s"]
    property var scrollLineUpShortcuts: ["h"]
    property var scrollLineDownShortcuts: ["l"]
    property var scrollHalfPageUpShortcuts: ["Ctrl+U"]
    property var scrollHalfPageDownShortcuts: ["Ctrl+D"]
    property var scrollPageUpShortcuts: ["PageUp"]
    property var scrollPageDownShortcuts: ["PageDown"]
    readonly property alias listView: messageList

    signal editRequested(int messageIndex)
    signal regenerateRequested(int messageIndex)
    signal branchRequested(int direction, int messageIndex)

    Component.onCompleted: observedContentHeight = messageList.contentHeight

    readonly property int lineStepPixels: 60

    // Chords match shortcut-registry spelling: "j", "Up", "Ctrl+D", "PageUp".
    // Ctrl/Alt/Meta are part of the chord so Ctrl+J never triggers plain "j".
    // Shift is kept only for non-letter keys, so Shift+letter still behaves
    // as the letter did before.
    function chordFromEvent(event) {
        let prefix = ""
        if (event.modifiers & Qt.ControlModifier) prefix += "Ctrl+"
        if (event.modifiers & Qt.AltModifier) prefix += "Alt+"
        if (event.modifiers & Qt.MetaModifier) prefix += "Meta+"
        const key = event.key
        if (key >= Qt.Key_A && key <= Qt.Key_Z)
            return prefix + String.fromCharCode(key).toLowerCase()
        const names = {
            [Qt.Key_Up]: "Up", [Qt.Key_Down]: "Down", [Qt.Key_Left]: "Left",
            [Qt.Key_Right]: "Right", [Qt.Key_PageUp]: "PageUp",
            [Qt.Key_PageDown]: "PageDown"
        }
        if (!(key in names))
            return ""
        if (event.modifiers & Qt.ShiftModifier) prefix += "Shift+"
        return prefix + names[key]
    }

    function matches(shortcuts, chord) {
        if (chord.length === 0)
            return false
        const wanted = chord.toLowerCase()
        return shortcuts.some(function(sequence) {
            return String(sequence).toLowerCase() === wanted
        })
    }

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

    // Prefixes the theme's stylesheet (syntax colors, code boxes, links) to
    // message HTML. Without a theme (unit tests) the HTML passes through.
    function styled(html) {
        return root.theme ? root.theme.richTextStyle + root.theme.paintCode(html) : String(html)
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

    // Lifts the marker-delimited sources block out of the rendered message so it can be
    // shown behind a button. Items are { link, detail }: a one-line link and an
    // expandable detail (URL and excerpt).
    function splitSources(html) {
        const value = String(html || "")
        const startToken = "<!--owuichy-sources:"
        const itemToken = "<!--owuichy-source-->"
        const detailToken = "<!--owuichy-source-detail-->"
        const endToken = "<!--owuichy-sources-end-->"
        const empty = { answer: value, count: 0, items: [] }
        const start = value.indexOf(startToken)
        if (start < 0)
            return empty
        const headerEnd = value.indexOf("-->", start)
        const end = value.indexOf(endToken, headerEnd)
        if (headerEnd < 0 || end < 0)
            return empty
        const items = value.slice(headerEnd + 3, end).split(itemToken).slice(1).map(function(item) {
            const at = item.indexOf(detailToken)
            return at < 0 ? { link: item, detail: "" }
                : { link: item.slice(0, at), detail: item.slice(at + detailToken.length) }
        })
        return {
            answer: value.slice(0, start) + value.slice(end + endToken.length),
            count: items.length,
            items: items
        }
    }

    function hasSources(messageIndex) {
        return messageIndex >= 0 && messageIndex < messageLines.length
            && splitSources(splitReasoning(messageLines[messageIndex]).answer).count > 0
    }

    function toggleSources(messageIndex) {
        const row = messageList.itemAtIndex(messageIndex)
        if (row && row.sourceParts.count > 0)
            row.sourcesExpanded = !row.sourcesExpanded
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
            const chord = root.chordFromEvent(event)
            if (root.matches(root.upShortcuts, chord)) {
                currentIndex = Math.max(0, currentIndex - 1)
                positionViewAtIndex(currentIndex, ListView.Contain)
                event.accepted = true
            } else if (root.matches(root.downShortcuts, chord)) {
                currentIndex = Math.min(count - 1, currentIndex + 1)
                positionViewAtIndex(currentIndex, ListView.Contain)
                event.accepted = true
            } else if (root.matches(root.scrollLineUpShortcuts, chord)) {
                wheelScroll.scrollBy(-root.lineStepPixels)
                event.accepted = true
            } else if (root.matches(root.scrollLineDownShortcuts, chord)) {
                wheelScroll.scrollBy(root.lineStepPixels)
                event.accepted = true
            } else if (root.matches(root.scrollHalfPageUpShortcuts, chord)) {
                wheelScroll.scrollBy(-height / 2)
                event.accepted = true
            } else if (root.matches(root.scrollHalfPageDownShortcuts, chord)) {
                wheelScroll.scrollBy(height / 2)
                event.accepted = true
            } else if (root.matches(root.scrollPageUpShortcuts, chord)) {
                wheelScroll.scrollBy(-height * 0.9)
                event.accepted = true
            } else if (root.matches(root.scrollPageDownShortcuts, chord)) {
                wheelScroll.scrollBy(height * 0.9)
                event.accepted = true
            } else if (root.matches(root.leftShortcuts, chord)
                       && root.branchAvailability(currentIndex, -1)) {
                root.branchRequested(-1, currentIndex)
                event.accepted = true
            } else if (root.matches(root.rightShortcuts, chord)
                       && root.branchAvailability(currentIndex, 1)) {
                root.branchRequested(1, currentIndex)
                event.accepted = true
            } else if (root.matches(root.editShortcuts, chord)
                       && root.messageRoles[currentIndex] === "user" && !root.busy) {
                root.editRequested(currentIndex)
                event.accepted = true
            } else if (root.matches(root.toggleSourcesShortcuts, chord)
                       && root.hasSources(currentIndex)) {
                root.toggleSources(currentIndex)
                event.accepted = true
            } else if (root.matches(root.regenerateShortcuts, chord)
                       && root.messageRoles[currentIndex] === "assistant" && !root.busy) {
                root.regenerateRequested(currentIndex)
                event.accepted = true
            }
        }

        SmoothWheelHandler {
            id: wheelScroll
            flickable: messageList
        }

        delegate: ItemDelegate {
            id: messageRow
            // Hover reveals the row's actions and outline; do not depend on
            // the platform style's default for hover effects.
            hoverEnabled: true
            required property int index
            required property string modelData
            readonly property var reasoningParts: root.splitReasoning(modelData)
            readonly property var sourceParts: root.splitSources(reasoningParts.answer)
            readonly property var renderedParts: ({
                answer: sourceParts.answer,
                reasoning: reasoningParts.reasoning
            })
            property bool sourcesExpanded: false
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
            onModelDataChanged: {
                reasoningExpansionOverridden = false
                sourcesExpanded = false
            }
            onClicked: messageList.currentIndex = index
            background: Rectangle {
                radius: root.theme ? root.theme.cornerRadius : 0
                // No hover fill: a grey wash behind prose reads as a selection.
                // Hover is a thin accent outline instead (theme-driven).
                color: "transparent"
                border.width: messageRow.hovered && !messageRow.isStreamingMessage ? 1 : 0
                border.color: root.accent
                // Keyboard cursor: an accent bar on the left edge rather than a
                // full frame, so a focused message reads as a cursor not a card.
                Rectangle {
                    width: 3
                    height: parent.height
                    visible: messageRow.highlighted
                    color: root.accent
                }
            }
            contentItem: ColumnLayout {
                id: messageContent
                spacing: 4
                TextEdit {
                    id: messageBody
                    objectName: "messageBody"
                    Layout.fillWidth: true
                    visible: !messageRow.isStreamingMessage
                    text: root.styled(messageRow.renderedParts.answer)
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
                    OButton {
                        objectName: "reasoningToggleButton"
                        theme: root.theme
                        flat: true
                        padX: root.theme ? root.theme.spaceSm : 4
                        padY: root.theme ? root.theme.spaceXs : 2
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
                        text: root.styled(messageRow.renderedParts.reasoning)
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
                ColumnLayout {
                    objectName: "sourcesDisclosure"
                    Layout.fillWidth: true
                    visible: !messageRow.isStreamingMessage && messageRow.sourceParts.count > 0
                    spacing: root.metrics ? root.metrics.spacing(4) : 4
                    OButton {
                        objectName: "sourcesToggleButton"
                        theme: root.theme
                        flat: true
                        padX: root.theme ? root.theme.spaceSm : 4
                        padY: root.theme ? root.theme.spaceXs : 2
                        Layout.alignment: Qt.AlignLeft
                        text: messageRow.sourcesExpanded
                            ? qsTr("Hide sources") : qsTr("Sources (%1)").arg(messageRow.sourceParts.count)
                        Accessible.name: text
                        onClicked: messageRow.sourcesExpanded = !messageRow.sourcesExpanded
                    }
                    Repeater {
                        model: messageRow.sourcesExpanded ? messageRow.sourceParts.items : []
                        delegate: ColumnLayout {
                            id: sourceEntry
                            required property var modelData
                            property bool detailExpanded: false
                            Layout.fillWidth: true
                            spacing: 0
                            RowLayout {
                                Layout.fillWidth: true
                                TextEdit {
                                    objectName: "sourceLink"
                                    Layout.fillWidth: true
                                    text: root.styled(sourceEntry.modelData.link)
                                    textFormat: TextEdit.RichText
                                    color: root.foreground
                                    wrapMode: TextEdit.Wrap
                                    readOnly: true
                                    selectByMouse: true
                                    activeFocusOnTab: false
                                    onLinkActivated: function(link) {
                                        if (link.startsWith("https://") || link.startsWith("http://"))
                                            Qt.openUrlExternally(link)
                                    }
                                    leftPadding: root.metrics ? root.metrics.spacing(12) : 12
                                }
                                OButton {
                                    objectName: "sourceDetailButton"
                                    theme: root.theme
                                    flat: true
                                    padX: root.theme ? root.theme.spaceSm : 4
                                    padY: root.theme ? root.theme.spaceXs : 2
                                    visible: sourceEntry.modelData.detail.length > 0
                                    activeFocusOnTab: false
                                    text: sourceEntry.detailExpanded ? qsTr("Less") : qsTr("More")
                                    Accessible.name: sourceEntry.detailExpanded
                                        ? qsTr("Hide source details") : qsTr("Show source details")
                                    onClicked: sourceEntry.detailExpanded = !sourceEntry.detailExpanded
                                }
                            }
                            TextEdit {
                                objectName: "sourceDetail"
                                Layout.fillWidth: true
                                visible: sourceEntry.detailExpanded
                                text: root.styled(sourceEntry.modelData.detail)
                                textFormat: TextEdit.RichText
                                color: root.foreground
                                wrapMode: TextEdit.Wrap
                                readOnly: true
                                selectByMouse: true
                                activeFocusOnTab: false
                                leftPadding: root.metrics ? root.metrics.spacing(24) : 24
                                rightPadding: root.metrics ? root.metrics.spacing(12) : 12
                            }
                        }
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
                OButton {
                    objectName: "editMessageButton"
                    theme: root.theme
                    flat: true
                    bordered: true
                    padX: root.theme ? root.theme.spaceSm : 4
                    padY: root.theme ? root.theme.spaceXs : 2
                    Layout.alignment: Qt.AlignRight
                    activeFocusOnTab: false
                    visible: root.messageRoles[messageRow.index] === "user"
                        && (messageRow.hovered || messageRow.highlighted)
                    enabled: visible && !root.busy
                    text: qsTr("Edit & Resubmit")
                    onClicked: root.editRequested(messageRow.index)
                }
                OButton {
                    objectName: "regenerateMessageButton"
                    theme: root.theme
                    flat: true
                    bordered: true
                    padX: root.theme ? root.theme.spaceSm : 4
                    padY: root.theme ? root.theme.spaceXs : 2
                    Layout.alignment: Qt.AlignRight
                    activeFocusOnTab: false
                    visible: root.messageRoles[messageRow.index] === "assistant"
                        && (messageRow.hovered || messageRow.highlighted)
                    enabled: visible && !root.busy
                    text: qsTr("Regenerate")
                    onClicked: root.regenerateRequested(messageRow.index)
                }
                OButton {
                    objectName: "copyAnswerButton"
                    theme: root.theme
                    flat: true
                    bordered: true
                    padX: root.theme ? root.theme.spaceSm : 4
                    padY: root.theme ? root.theme.spaceXs : 2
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
