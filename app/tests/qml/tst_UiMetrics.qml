import QtQuick
import QtTest
import "../../qml"

Rectangle {
    width: 320
    height: 120

    UiMetrics {
        id: metrics
        density: "comfortable"
    }

    TestCase {
        name: "UiMetrics"
        when: windowShown

        function test_comfortableDensityKeepsBaseSpacingAndRadius() {
            compare(metrics.spacing(16), 16)
            compare(metrics.radius(8), 8)
        }

        function test_compactDensityScalesSpacingAndRadiusConsistently() {
            metrics.density = "compact"
            compare(metrics.spacing(16), 14)
            compare(metrics.radius(8), 7)
        }

        function test_unknownDensityFallsBackToComfortable() {
            metrics.density = "unexpected"
            compare(metrics.spacing(16), 16)
            compare(metrics.radius(8), 8)
        }
    }
}
