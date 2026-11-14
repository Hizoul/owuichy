import QtQuick

// Derives the neutral surface tones from the resolved Omarchy background and
// foreground. Surfaces are foreground tints over the background (the same
// overlay approach rusty-bui uses), so they lift on dark themes and sink
// slightly on light themes. Darkening the background (the earlier approach)
// produced gray cards on light Omarchy themes.
QtObject {
    id: root

    property color background: "#17191f"
    property color foreground: "#f1f3f6"

    readonly property real surfaceTint: 0.06
    readonly property real surfaceAltTint: 0.03
    readonly property real borderTint: 0.18

    readonly property color surface: root.mix(root.background, root.foreground, root.surfaceTint)
    readonly property color surfaceAlt: root.mix(root.background, root.foreground, root.surfaceAltTint)
    readonly property color border: root.mix(root.background, root.foreground, root.borderTint)

    function mix(from, to, amount) {
        return Qt.rgba(
            from.r + (to.r - from.r) * amount,
            from.g + (to.g - from.g) * amount,
            from.b + (to.b - from.b) * amount,
            1.0)
    }
}
