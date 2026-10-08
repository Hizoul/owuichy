import QtQuick

QtObject {
    id: root

    property var definitions: []
    property var overrides: ({})
    property string errorMessage: ""
    readonly property var reserved: [
        "enter", "shift+enter", "tab", "shift+tab", "ctrl+a", "ctrl+c", "ctrl+v",
        "ctrl+x", "ctrl+z", "ctrl+y", "backspace", "delete"
    ]

    function normalizeChord(text) {
        let parts = String(text).trim().split("+").map(function(part) {
            return part.trim()
        })
        if (parts.length === 0 || parts.some(function(part) { return part.length === 0 }))
            return ""
        let modifiers = []
        let key = ""
        for (let i = 0; i < parts.length; ++i) {
            const token = parts[i].toLowerCase()
            if (["ctrl", "control"].includes(token)) modifiers.push("Ctrl")
            else if (token === "alt") modifiers.push("Alt")
            else if (token === "shift") modifiers.push("Shift")
            else if (["meta", "super", "win"].includes(token)) modifiers.push("Meta")
            else if (!key) key = parts[i].length === 1 ? parts[i].toUpperCase() : parts[i]
            else return ""
        }
        if (!key || new Set(modifiers).size !== modifiers.length)
            return ""
        const namedKeys = [
            "Enter", "Tab", "Backspace", "Delete", "Escape", "Space", "Up", "Down",
            "Left", "Right", "Home", "End", "PageUp", "PageDown", "Insert", ",", "/", "?"
        ]
        const functionKey = /^F([1-9]|[12][0-9]|3[0-5])$/i.test(key)
        const characterKey = /^[A-Z0-9]$/i.test(key)
        const namedKey = namedKeys.find(function(name) {
            return name.toLowerCase() === key.toLowerCase()
        })
        if (!functionKey && !characterKey && !namedKey)
            return ""
        if (namedKey)
            key = namedKey
        else if (functionKey)
            key = key.toUpperCase()
        else
            key = key.toUpperCase()
        const order = ["Ctrl", "Alt", "Shift", "Meta"]
        modifiers.sort(function(a, b) { return order.indexOf(a) - order.indexOf(b) })
        return modifiers.concat([key]).join("+")
    }

    function sequencesFor(actionId) {
        const definition = definitions.find(function(item) { return item.id === actionId })
        if (!definition)
            return []
        if (Object.prototype.hasOwnProperty.call(overrides, actionId))
            return overrides[actionId] ? [overrides[actionId]] : []
        return definition.defaultShortcuts || []
    }

    function bindingText(actionId) {
        return sequencesFor(actionId).join(" / ")
    }

    function setBinding(actionId, text) {
        errorMessage = ""
        if (!definitions.some(function(item) { return item.id === actionId })) {
            errorMessage = qsTr("Unknown action")
            return false
        }
        const candidate = normalizeChord(text)
        if (!candidate) {
            errorMessage = qsTr("Enter a key chord such as Ctrl+Shift+P")
            return false
        }
        if (reserved.indexOf(candidate.toLowerCase()) >= 0) {
            errorMessage = qsTr("That key is reserved for text editing")
            return false
        }
        const currentDefinition = definitions.find(function(item) {
            return item.id === actionId
        })
        const scope = currentDefinition.scope || "global"
        if (/^[A-Z0-9]$/i.test(candidate) && !["list", "transcript", "focus"].includes(scope)) {
            errorMessage = qsTr("Unmodified letters and numbers are reserved for text entry")
            return false
        }
        if (sequencesFor(actionId).some(function(sequence) {
            return normalizeChord(sequence).toLowerCase() === candidate.toLowerCase()
        }))
            return true
        for (let i = 0; i < definitions.length; ++i) {
            const other = definitions[i]
            if (other.id === actionId)
                continue
            const existing = sequencesFor(other.id)
            if (existing.some(function(sequence) {
                return normalizeChord(sequence).toLowerCase() === candidate.toLowerCase()
            })) {
                errorMessage = qsTr("That shortcut is already assigned to ") + other.label
                return false
            }
        }
        const updated = Object.assign({}, overrides)
        updated[actionId] = candidate
        overrides = updated
        return true
    }

    function resetBinding(actionId) {
        errorMessage = ""
        const definition = definitions.find(function(item) { return item.id === actionId })
        if (!definition) {
            errorMessage = qsTr("Unknown action")
            return false
        }
        if (!Object.prototype.hasOwnProperty.call(overrides, actionId))
            return true
        const defaults = definition.defaultShortcuts || []
        for (let i = 0; i < definitions.length; ++i) {
            const other = definitions[i]
            if (other.id === actionId
                    || !Object.prototype.hasOwnProperty.call(overrides, other.id))
                continue
            const effective = sequencesFor(other.id)
            const conflict = defaults.some(function(sequence) {
                const normalized = normalizeChord(sequence).toLowerCase()
                return effective.some(function(otherSequence) {
                    return normalizeChord(otherSequence).toLowerCase() === normalized
                })
            })
            if (conflict) {
                errorMessage = qsTr("Reset would conflict with ") + other.label
                return false
            }
        }
        const updated = Object.assign({}, overrides)
        delete updated[actionId]
        overrides = updated
        return true
    }

    function resetAll() {
        overrides = ({})
        errorMessage = ""
    }

    function chordFromEvent(event) {
        let parts = []
        if (event.modifiers & Qt.ControlModifier) parts.push("Ctrl")
        if (event.modifiers & Qt.AltModifier) parts.push("Alt")
        if (event.modifiers & Qt.ShiftModifier) parts.push("Shift")
        if (event.modifiers & Qt.MetaModifier) parts.push("Meta")
        let key = ""
        if (event.key >= Qt.Key_A && event.key <= Qt.Key_Z)
            key = String.fromCharCode(event.key)
        else if (event.key >= Qt.Key_0 && event.key <= Qt.Key_9)
            key = String.fromCharCode(event.key)
        else if (event.key >= Qt.Key_F1 && event.key <= Qt.Key_F35)
            key = "F" + (event.key - Qt.Key_F1 + 1)
        else {
            const names = {
                [Qt.Key_Space]: "Space", [Qt.Key_Comma]: ",", [Qt.Key_Slash]: "/",
                [Qt.Key_Question]: "?", [Qt.Key_Up]: "Up", [Qt.Key_Down]: "Down",
                [Qt.Key_Left]: "Left", [Qt.Key_Right]: "Right", [Qt.Key_Escape]: "Escape"
            }
            key = names[event.key] || ""
        }
        if (!key || ["Ctrl", "Alt", "Shift", "Meta"].includes(key))
            return ""
        parts.push(key)
        return normalizeChord(parts.join("+"))
    }
}
