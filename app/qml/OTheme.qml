import QtQuick

// Omarchy control-state tokens for the app's own controls.
//
// The Omarchy shell styles every interactive surface from `[controls]` in the
// theme's shell.toml (see /usr/share/omarchy/shell/Commons/Style.qml). This
// object resolves the same tokens against the live palette so the app's
// buttons, fields and dropdowns match the rest of the desktop: a faint
// foreground fill at rest, a stronger one on hover, a 1px border, and square
// corners. A missing shell.toml keeps Omarchy's defaults. Instantiate once
// (Main.qml) and hand it to the controls as their `theme`.
//
// State priority (as in the shell's Button): pressed > focus > hover >
// selected > idle.
QtObject {
    id: root

    // Raw shell.toml tokens as JSON text; parsed into `shell`.
    property string shellJson: "{}"

    property color background: "#17191f"
    property color foreground: "#f1f3f6"
    property color accent: "#8ab4ff"
    property color muted: "#aeb6c4"
    property color urgent: "#ff8b8b"

    // Parsed `[controls]`-and-friends JSON from the backend; `{}` when absent.
    readonly property var shell: {
        try {
            const parsed = JSON.parse(shellJson)
            return (parsed && typeof parsed === "object") ? parsed : {}
        } catch (error) {
            return {}
        }
    }

    readonly property string fontFamily: "monospace"
    readonly property int fontBaseSize: root.number("fontBaseSize", 12)
    readonly property int fontBody: Math.round(root.fontBaseSize)
    readonly property int fontSmall: Math.max(1, Math.round(root.fontBaseSize * 0.917))
    readonly property int fontTitle: Math.max(1, Math.round(root.fontBaseSize * 1.167))
    readonly property int fontHeading: Math.max(1, Math.round(root.fontBaseSize * 1.333))
    readonly property int fontDisplay: Math.max(1, Math.round(root.fontBaseSize * 2.0))

    // Spacing follows `[spacing] scale-with-font`: every token grows with the
    // base size so a larger desktop font yields a roomier app.
    readonly property real fontScale: Math.max(1 / 12, root.fontBaseSize / 12)
    readonly property int spaceXs: Math.max(1, Math.round(3 * root.fontScale))
    readonly property int spaceSm: Math.max(1, Math.round(4 * root.fontScale))
    readonly property int spaceMd: Math.max(1, Math.round(6 * root.fontScale))
    readonly property int spaceLg: Math.max(1, Math.round(8 * root.fontScale))
    readonly property int spaceXl: Math.max(1, Math.round(10 * root.fontScale))
    readonly property int spaceXxl: Math.max(1, Math.round(12 * root.fontScale))
    readonly property int controlPaddingX: Math.max(1, Math.round(10 * root.fontScale))
    readonly property int controlPaddingY: Math.max(1, Math.round(6 * root.fontScale))
    readonly property int controlHeight: Math.max(1, Math.round(28 * root.fontScale))
    readonly property int iconButtonSize: Math.round(Math.max(22, root.fontTitle + root.spaceSm * 2)) | 1

    // Hyprland's decoration:rounding; Omarchy themes are square (0).
    readonly property int cornerRadius: root.number("cornerRadius", 0)

    readonly property color surface: root.mix(root.background, root.foreground, 0.06)
    readonly property color surfaceAlt: root.mix(root.background, root.foreground, 0.03)
    readonly property color border: root.mix(root.background, root.foreground, 0.18)

    readonly property color popupBackground: root.color("popups.background", root.background)
    readonly property color popupBorder: root.color("popups.border", root.accent)
    readonly property color tooltipBackground: root.color("tooltip.background", root.background)
    readonly property color tooltipText: root.foreground
    readonly property color tooltipBorder: root.color("tooltip.border", root.foreground)
    readonly property color menuSelectedBackground: root.color(
        "menu.selected-background", root.foreground)
    readonly property color menuSelectedText: root.color("menu.selected-text", root.accent)

    // ---- helpers ----------------------------------------------------------

    function number(key, fallback) {
        const value = root.shell ? root.shell[key] : undefined
        return (typeof value === "number" && isFinite(value)) ? value : fallback
    }

    function stateValue(state, key, fallback) {
        const section = root.shell ? root.shell[state] : undefined
        if (!section || typeof section[key] !== "number" || !isFinite(section[key]))
            return fallback
        return Math.max(0, Math.min(1, section[key]))
    }

    function stateWidth(state, key, fallback) {
        const section = root.shell ? root.shell[state] : undefined
        if (!section || typeof section[key] !== "number" || !isFinite(section[key]))
            return fallback
        return Math.max(0, Math.round(section[key]))
    }

    function stateColor(state, key, fallback) {
        const section = root.shell ? root.shell[state] : undefined
        const value = section ? section[key] : undefined
        return root.parseColor(value, fallback)
    }

    function color(path, fallback) {
        const parts = path.split(".")
        let value = root.shell
        for (let i = 0; i < parts.length && value; i++)
            value = value[parts[i]]
        return root.parseColor(value, fallback)
    }

    function parseColor(value, fallback) {
        if (typeof value !== "string")
            return fallback
        const text = value.trim()
        const match = text.match(/^#([0-9A-Fa-f]{6})$/)
        if (!match)
            return fallback
        return Qt.rgba(parseInt(match[1].substring(0, 2), 16) / 255,
                       parseInt(match[1].substring(2, 4), 16) / 255,
                       parseInt(match[1].substring(4, 6), 16) / 255, 1)
    }

    function mix(from, to, amount) {
        return Qt.rgba(from.r + (to.r - from.r) * amount,
                       from.g + (to.g - from.g) * amount,
                       from.b + (to.b - from.b) * amount, 1)
    }

    function alpha(color, amount) {
        return Qt.rgba(color.r, color.g, color.b, amount)
    }

    // ---- control states ---------------------------------------------------

    readonly property color normalFill: root.alpha(
        root.stateColor("normal", "color", root.foreground),
        root.stateValue("normal", "fillAlpha", 0.04))
    readonly property color normalBorder: root.alpha(
        root.stateColor("normal", "border", root.foreground),
        root.stateValue("normal", "borderAlpha", 0.4))
    readonly property int normalBorderWidth: root.stateWidth("normal", "borderWidth", 1)

    readonly property color hoverFill: root.alpha(
        root.stateColor("hover", "color", root.foreground),
        root.stateValue("hover", "fillAlpha", 0.08))
    readonly property color hoverBorder: root.alpha(
        root.stateColor("hover", "border", root.foreground),
        root.stateValue("hover", "borderAlpha", 0.25))
    readonly property int hoverBorderWidth: root.stateWidth("hover", "borderWidth", root.normalBorderWidth)

    readonly property color focusFill: root.alpha(
        root.stateColor("focus", "color", root.foreground),
        root.stateValue("focus", "fillAlpha", 0.08))
    // Omarchy's generated shell.toml makes focus identical to hover (same
    // border, alpha 0.25), which is too faint to show keyboard focus in a
    // window. Like rusty-hermes' control_tokens, a focus border that matches
    // the hover border below 0.6 alpha becomes the accent at full alpha; a
    // theme that pins a distinct or strong focus border keeps it.
    readonly property color focusBorder: {
        const focusHex = root.shell && root.shell.focus ? root.shell.focus.border : null
        const hoverHex = root.shell && root.shell.hover ? root.shell.hover.border : null
        const focusAlpha = root.stateValue("focus", "borderAlpha", -1)
        const mirrorsHover = (focusHex === null || focusHex === hoverHex)
        if (mirrorsHover && focusAlpha < 0.6)
            return root.accent
        return root.alpha(root.stateColor("focus", "border", root.foreground),
                          Math.max(0, focusAlpha) >= 0 ? Math.max(0, focusAlpha) : 0.25)
    }
    readonly property int focusBorderWidth: root.stateWidth("focus", "borderWidth", root.hoverBorderWidth)

    readonly property color selectedFill: root.alpha(
        root.stateColor("selected", "color", root.foreground),
        root.stateValue("selected", "fillAlpha", 0.18))
    readonly property int selectedBorderWidth: root.stateWidth("selected", "borderWidth", 0)

    readonly property color pressedFill: root.alpha(
        root.stateColor("normal", "color", root.foreground),
        root.number("pressedFillAlpha", 0.22))
    readonly property color selectionFill: root.alpha(
        root.stateColor("normal", "color", root.foreground),
        root.number("selectionFillAlpha", 0.35))

    // ---- rich text (messages) ---------------------------------------------

    // Named palette hues as JSON from the backend (`{}` when absent).
    property string syntaxJson: "{}"

    readonly property var syntaxHues: {
        try {
            const parsed = JSON.parse(syntaxJson)
            return (parsed && typeof parsed === "object") ? parsed : {}
        } catch (error) {
            return {}
        }
    }

    // A named hue from the theme, else `fallback`.
    function hue(name, fallback) {
        return root.parseColor(root.syntaxHues[name], fallback)
    }

    function hex(c) {
        return "#" + [c.r, c.g, c.b].map(function(v) {
            return Math.round(v * 255).toString(16).padStart(2, "0")
        }).join("")
    }

    // Stylesheet for the HTML the backend renders from markdown. Qt's rich
    // text understands tag/class selectors in a leading <style> block, so a
    // theme change recolors every message (code included) without re-rendering.
    // Hues missing from a theme are derived from its foreground and accent.
    readonly property string richTextStyle: {
        const fg = root.foreground
        const inlineCode = root.hex(root.mix(root.background, fg, 0.10))
        const border = root.hex(root.mix(root.background, fg, 0.25))
        const keyword = root.hue("magenta", root.accent)
        const string = root.hue("green", root.mix(fg, root.accent, 0.5))
        const orange = root.hue("orange", root.hue("yellow", root.mix(fg, root.accent, 0.3)))
        const func = root.hue("blue", root.accent)
        const type = root.hue("yellow", root.hue("cyan", root.mix(fg, root.accent, 0.7)))
        const prop = root.hue("cyan", root.accent)
        const variable = root.hue("red", root.mix(fg, root.accent, 0.2))
        const attr = root.hue("bright_magenta", keyword)
        const h = root.hex
        return "<style>"
            + "a { color: " + h(root.accent) + "; }"
            + "code { background-color: " + inlineCode + "; }"
            + "blockquote { color: " + h(root.muted) + "; }"
            + "table.md { border-color: " + border + "; }"
            + "table.code { border-color: " + border + "; }"
            + "td.head { color: " + h(root.muted) + "; }"
            + ".k { color: " + h(keyword) + "; }"
            + ".s { color: " + h(string) + "; }"
            + ".n { color: " + h(orange) + "; }"
            + ".f { color: " + h(func) + "; }"
            + ".t { color: " + h(type) + "; }"
            + ".p { color: " + h(prop) + "; }"
            + ".v { color: " + h(variable) + "; }"
            + ".g { color: " + h(variable) + "; }"
            + ".a { color: " + h(attr) + "; }"
            + ".c { color: " + h(root.muted) + "; font-style: italic; }"
            + ".da { color: " + h(string) + "; }"
            + ".dd { color: " + h(variable) + "; }"
            + ".dh { color: " + h(prop) + "; }"
            + ".chk { color: " + h(root.accent) + "; }"
            + ".al-note { color: " + h(func) + "; }"
            + ".al-tip { color: " + h(string) + "; }"
            + ".al-important { color: " + h(keyword) + "; }"
            + ".al-warning { color: " + h(orange) + "; }"
            + ".al-caution { color: " + h(variable) + "; }"
            + "</style>"
    }

    // Qt paints CSS `background-color` (and cell `bgcolor`) only behind text
    // lines, leaving a box's padding unfilled; a table-level `bgcolor` fills the
    // whole code box. The renderer cannot know the theme, so it emits this fixed
    // placeholder and `paintCode` swaps in the live surface color.
    readonly property string codeFillToken: "#c0de01"

    function paintCode(html) {
        const text = String(html)
        if (text.indexOf(root.codeFillToken) < 0)
            return text
        return text.split(root.codeFillToken).join(root.hex(root.mix(root.background, root.foreground, 0.06)))
    }

    // Composite for the focus > hover > idle chain shared by every field.
    function fill(focused, hot) {
        if (focused) return root.focusFill
        if (hot) return root.hoverFill
        return root.normalFill
    }

    function borderColor(focused, hot) {
        if (focused) return root.focusBorder
        if (hot) return root.hoverBorder
        return root.normalBorder
    }

    function borderWidth(focused, hot) {
        if (focused) return root.focusBorderWidth
        if (hot) return root.hoverBorderWidth
        return root.normalBorderWidth
    }
}
