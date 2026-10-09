import QtQuick

QtObject {
    id: root

    property var backend: null
    property var composer: null
    property string activeConversationId: ""
    property string editSourceMessageId: ""

    function persistActive() {
        if (activeConversationId.length > 0 && editSourceMessageId.length === 0
                && backend && composer)
            backend.saveComposerDraft(activeConversationId, composer.text)
    }

    function activateConversation(conversationId) {
        persistActive()
        activeConversationId = conversationId
        if (!composer)
            return
        composer.clear()
        if (conversationId.length > 0 && backend)
            composer.text = backend.loadComposerDraft(conversationId)
    }

    function clearAfterSuccessfulSend() {
        if (activeConversationId.length > 0 && backend)
            backend.clearComposerDraft(activeConversationId)
        if (composer)
            composer.clear()
    }
}
