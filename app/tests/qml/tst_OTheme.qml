import QtQuick
import QtTest
import "../../qml"

Item {
    width: 320
    height: 120

    // Omarchy 4.0.6 generated shell.toml (light theme): focus mirrors hover.
    readonly property string ownerShell: JSON.stringify({
        normal: { color: "#212121", fillAlpha: 0.04, border: "#212121",
                  borderAlpha: 0.4, borderWidth: 1 },
        hover: { color: "#212121", fillAlpha: 0.08, border: "#212121",
                 borderAlpha: 0.25, borderWidth: 1 },
        focus: { color: "#212121", fillAlpha: 0.08, border: "#212121",
                 borderAlpha: 0.25, borderWidth: 1 },
        selected: { color: "#212121", fillAlpha: 0.18, borderWidth: 0 },
        pressedFillAlpha: 0.22,
        selectionFillAlpha: 0.35,
        fontBaseSize: 12,
        popups: { background: "#fafafa", border: null },
        tooltip: { background: "#fafafa" }
    })

    OTheme {
        id: defaults
    }

    OTheme {
        id: owner
        shellJson: ownerShell
        background: "#fafafa"
        foreground: "#212121"
        accent: "#3264eb"
    }

    OTheme {
        id: bigFont
        shellJson: JSON.stringify({ fontBaseSize: 16 })
    }

    OTheme {
        id: pinnedFocus
        shellJson: JSON.stringify({
            hover: { border: "#212121", borderAlpha: 0.25 },
            focus: { border: "#ff0000", borderAlpha: 0.9 }
        })
        foreground: "#212121"
        accent: "#3264eb"
    }

    OTheme {
        id: broken
        shellJson: "not json"
    }

    TestCase {
        name: "OTheme"
        when: windowShown

        function test_missingShellKeepsOmarchyDefaults() {
            compare(defaults.shellJson, "{}")
            compare(defaults.fontBaseSize, 12)
            compare(defaults.fontBody, 12)
            compare(defaults.fontSmall, 11)
            compare(defaults.fontHeading, 16)
            compare(defaults.controlHeight, 28)
            compare(defaults.cornerRadius, 0)
            fuzzyCompare(defaults.normalFill.a, 0.04, 1e-4)
            fuzzyCompare(defaults.hoverFill.a, 0.08, 1e-4)
            fuzzyCompare(defaults.selectedFill.a, 0.18, 1e-4)
            fuzzyCompare(defaults.normalBorder.a, 0.4, 1e-4)
            fuzzyCompare(defaults.hoverBorder.a, 0.25, 1e-4)
            compare(defaults.normalBorderWidth, 1)
            compare(defaults.selectedBorderWidth, 0)
        }

        function test_shellTokensResolveAgainstThePalette() {
            compare(owner.fontBaseSize, 12)
            compare(owner.fontFamily, "monospace")
            // Fill colors come from the shell's hex; alphas from its keys.
            compare(owner.normalFill, Qt.rgba(0x21 / 255, 0x21 / 255, 0x21 / 255, 0.04))
            compare(owner.hoverFill, Qt.rgba(0x21 / 255, 0x21 / 255, 0x21 / 255, 0.08))
            compare(owner.selectedFill, Qt.rgba(0x21 / 255, 0x21 / 255, 0x21 / 255, 0.18))
            compare(owner.pressedFill.a, 0.22)
            compare(owner.selectionFill.a, 0.35)
            compare(owner.popupBackground, Qt.rgba(250 / 255, 250 / 255, 250 / 255, 1))
            // A null (non-hex) token falls back to the palette role.
            compare(owner.popupBorder, Qt.rgba(0x32 / 255, 0x64 / 255, 0xeb / 255, 1))
            compare(owner.tooltipBackground, Qt.rgba(250 / 255, 250 / 255, 250 / 255, 1))
        }

        function test_focusMirroringHoverBecomesTheAccentRing() {
            // The owner's focus == hover at 0.25 alpha is too faint for a window:
            // the ring becomes the accent at full alpha (rusty-hermes rule).
            compare(owner.focusBorder, Qt.rgba(0x32 / 255, 0x64 / 255, 0xeb / 255, 1))
            compare(defaults.focusBorder, Qt.rgba(0x8a / 255, 0xb4 / 255, 0xff / 255, 1))
        }

        function test_themePinnedFocusBorderIsKept() {
            compare(pinnedFocus.focusBorder.r, 1)
            fuzzyCompare(pinnedFocus.focusBorder.a, 0.9, 1e-4)
        }

        function test_fontBaseSizeScalesTypeAndSpacing() {
            compare(bigFont.fontBody, 16)
            compare(bigFont.fontSmall, Math.round(16 * 0.917))
            compare(bigFont.fontHeading, Math.round(16 * 1.333))
            compare(bigFont.controlHeight, Math.round(28 * 16 / 12))
            verify(bigFont.controlPaddingX > defaults.controlPaddingX)
        }

        function test_brokenShellJsonFallsBackToDefaults() {
            compare(broken.shellJson, "not json")
            compare(broken.fontBaseSize, 12)
            fuzzyCompare(broken.normalFill.a, 0.04, 1e-4)
        }

        function test_stateCompositesFollowFocusHoverIdle() {
            compare(owner.fill(true, false), owner.focusFill)
            compare(owner.fill(false, true), owner.hoverFill)
            compare(owner.fill(false, false), owner.normalFill)
            compare(owner.borderColor(true, false), owner.focusBorder)
            compare(owner.borderWidth(false, false), 1)
        }
    }
}
