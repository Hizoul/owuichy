import QtQuick
import QtTest
import "../../qml"

Item {
    width: 320
    height: 120

    ThemeSurfaces {
        id: dark
        background: "#101010"
        foreground: "#eeeeee"
    }

    ThemeSurfaces {
        id: light
        background: "#fafafa"
        foreground: "#1a1a1a"
    }

    TestCase {
        name: "ThemeSurfaces"
        when: windowShown

        function test_darkThemeSurfaceLiftsAboveBackground() {
            verify(dark.surface.r > dark.background.r)
            verify(dark.surface.r < 0.9)
            verify(dark.surfaceAlt.r > dark.background.r)
            verify(dark.surface.r > dark.surfaceAlt.r)
        }

        function test_lightThemeSurfaceStaysNearBackground() {
            // A 6% foreground tint over #fafafa stays light; the old Qt.darker(1.18)
            // would have produced roughly #d4d4d4 here.
            verify(light.surface.r > 0.85)
            verify(light.surface.r < light.background.r)
            verify(light.surfaceAlt.r > light.surface.r)
        }

        function test_surfaceMatchesTintFormula() {
            var expected = 0x10 / 255 + (0xee - 0x10) / 255 * 0.06
            fuzzyCompare(dark.surface.r, expected, 0.002)
            compare(dark.surface.a, 1.0)
        }

        function test_borderIsStrongerTintThanSurface() {
            verify(Math.abs(dark.border.r - dark.background.r) > Math.abs(dark.surface.r - dark.background.r))
        }
    }
}
