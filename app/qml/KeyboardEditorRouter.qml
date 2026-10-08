import QtQuick

QtObject {
    function canPersistComposerDraft(editSourceMessageId) {
        return !editSourceMessageId || editSourceMessageId.length === 0
    }

    function route(key, modifiers, sendChord) {
        if (key === Qt.Key_Escape)
            return "leave-editor"
        if ((key === Qt.Key_Return || key === Qt.Key_Enter)
                && (modifiers & Qt.ShiftModifier))
            return "newline"
        if (sendChord) {
            const parts = []
            if (modifiers & Qt.ControlModifier) parts.push("Ctrl")
            if (modifiers & Qt.AltModifier) parts.push("Alt")
            if (modifiers & Qt.ShiftModifier) parts.push("Shift")
            if (modifiers & Qt.MetaModifier) parts.push("Meta")
            if (key === Qt.Key_Return || key === Qt.Key_Enter)
                parts.push("Enter")
            else if (key >= Qt.Key_A && key <= Qt.Key_Z)
                parts.push(String.fromCharCode(key))
            else if (key >= Qt.Key_F1 && key <= Qt.Key_F35)
                parts.push("F" + (key - Qt.Key_F1 + 1))
            if (parts.length > 0 && parts.join("+").toLowerCase() === sendChord.toLowerCase())
                return "send"
        }
        return "ignore"
    }
}
