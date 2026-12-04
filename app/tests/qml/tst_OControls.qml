import QtQuick
import QtTest
import "../../qml"

Item {
    id: rootItem
    width: 400
    height: 300

    OTheme {
        id: theme
        shellJson: JSON.stringify({
            normal: { fillAlpha: 0.04, borderAlpha: 0.4, borderWidth: 1 },
            hover: { fillAlpha: 0.08, borderAlpha: 0.25, borderWidth: 1 },
            focus: { borderAlpha: 0.25, borderWidth: 1 }
        })
        foreground: "#212121"
        accent: "#3264eb"
        background: "#fafafa"
    }

    OButton {
        id: flat
        theme: theme
        flat: true
        text: "Flat"
    }

    OButton {
        id: bordered
        theme: theme
        bordered: true
        text: "Bordered"
        y: 40
    }

    OIconButton {
        id: icon
        theme: theme
        glyph: "+"
        label: "New"
        y: 80
    }

    OTextField {
        id: field
        theme: theme
        y: 120
        width: 200
    }

    TestCase {
        name: "OControls"
        when: windowShown

        function findBackground(item) {
            return item.background
        }

        function test_buttonUsesThemeFontAndSquareCorners() {
            compare(flat.font.family, "monospace")
            compare(flat.font.pixelSize, theme.fontBody)
            compare(findBackground(flat).radius, theme.cornerRadius)
            compare(findBackground(flat).radius, 0)
        }

        function test_flatButtonHasNoIdleChrome() {
            const bg = findBackground(flat)
            compare(bg.color, "#00000000")
            compare(bg.border.width, 0)
        }

        function test_borderedButtonPaintsNormalFillAndBorder() {
            const bg = findBackground(bordered)
            compare(bg.color, theme.normalFill)
            compare(bg.border.width, theme.normalBorderWidth)
            compare(bg.border.color, theme.normalBorder)
        }

        function test_focusAndHoverComeFromThemeTokens() {
            bordered.forceActiveFocus()
            wait(10)
            const bg = findBackground(bordered)
            compare(bg.color, theme.focusFill)
            compare(bg.border.color, theme.focusBorder)
            compare(bg.border.color, theme.accent, "focus ring is the accent")

            // Hover is read-only; drive it with the real pointer.
            mouseMove(bordered, bordered.width / 2, bordered.height / 2)
            wait(20)
            verify(bordered.hovered)
            compare(findBackground(bordered).border.color, theme.focusBorder,
                    "focus wins over hover")

            bordered.focus = false
            wait(10)
            compare(findBackground(bordered).color, theme.hoverFill)
            compare(findBackground(bordered).border.color, theme.hoverBorder)

            mouseMove(rootItem, 1, 1)
            wait(20)
            compare(findBackground(bordered).color, theme.normalFill)
            compare(findBackground(bordered).border.color, theme.normalBorder)

            flat.forceActiveFocus()
            wait(10)
            compare(findBackground(flat).border.color, theme.accent)
        }

        function test_buttonSizesToAtLeastTheControlHeight() {
            verify(flat.implicitHeight >= theme.controlHeight)
            verify(bordered.implicitWidth > flat.implicitWidth * 0.5)
        }

        function test_iconButtonIsSquareAndLabelled() {
            compare(icon.implicitWidth, icon.implicitHeight)
            compare(icon.width, icon.height)
            compare(icon.Accessible.name, "New")
            compare(icon.contentItem.text, "+")
        }

        function test_textFieldFocusRingFollowsTheme() {
            compare(field.background.radius, theme.cornerRadius)
            field.forceActiveFocus()
            wait(10)
            compare(field.background.border.color, theme.focusBorder)
            compare(field.background.color, theme.focusFill)
            field.focus = false
            wait(10)
            compare(field.background.border.color, theme.normalBorder)
        }
    }
}
