import QtQuick
import QtQuick.Controls
import QtTest

Rectangle {
    width: 480
    height: 320

    QtObject {
        id: fakeBackend
        property var drafts: ({})

        function saveComposerDraft(id, text) {
            const next = Object.assign({}, drafts)
            if (text.length === 0)
                delete next[id]
            else
                next[id] = text
            drafts = next
        }

        function loadComposerDraft(id) { return drafts[id] || "" }
        function clearComposerDraft(id) {
            const next = Object.assign({}, drafts)
            delete next[id]
            drafts = next
        }
    }

    TextArea { id: composer }

    TestCase {
        name: "ComposerDraftLifecycle"
        when: windowShown
        property var lifecycle

        function init() {
            fakeBackend.drafts = ({ "second": "saved second" })
            composer.text = ""
            const component = Qt.createComponent(
                Qt.resolvedUrl("../../qml/ComposerDraftLifecycle.qml"))
            verify(component.status === Component.Ready, component.errorString())
            lifecycle = component.createObject(null, {
                backend: fakeBackend,
                composer: composer
            })
            verify(lifecycle !== null)
        }

        function cleanup() {
            if (lifecycle) {
                lifecycle.destroy()
                lifecycle = null
            }
        }

        function test_switchSavesPreviousDraftAndRestoresSelectedDraft() {
            lifecycle.activateConversation("first")
            composer.text = "unsent first"

            lifecycle.activateConversation("second")

            compare(fakeBackend.loadComposerDraft("first"), "unsent first")
            compare(composer.text, "saved second")

            lifecycle.activateConversation("first")
            compare(composer.text, "unsent first")
        }

        function test_successfulSendClearsOnlyActiveDraft() {
            lifecycle.activateConversation("first")
            composer.text = "sent prompt"
            lifecycle.persistActive()
            lifecycle.clearAfterSuccessfulSend()

            compare(fakeBackend.loadComposerDraft("first"), "")
            compare(fakeBackend.loadComposerDraft("second"), "saved second")
            compare(composer.text, "")
        }

        function test_editPromptIsNotPersistedAsComposerDraft() {
            lifecycle.activateConversation("first")
            lifecycle.editSourceMessageId = "source-message"
            composer.text = "edited prompt"
            lifecycle.persistActive()

            compare(fakeBackend.loadComposerDraft("first"), "")
        }

        function test_failureOrCancelDoesNotClearSavedDraft() {
            lifecycle.activateConversation("first")
            composer.text = "keep for retry"
            lifecycle.persistActive()

            compare(fakeBackend.loadComposerDraft("first"), "keep for retry")
        }
    }
}
