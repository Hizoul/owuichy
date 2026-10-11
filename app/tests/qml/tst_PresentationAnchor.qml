import QtQuick
import QtTest
import "../../../integrations/omarchy-plugin/PresentationAnchor.js" as PresentationAnchor

Rectangle {
    width: 320
    height: 200
    color: "transparent"

    TestCase {
        name: "PresentationAnchor"
        when: windowShown

        function test_screenPointCentersWindowBelowBarWithSmallGap() {
            const origin = PresentationAnchor.windowOrigin({ x: 240, y: 44 }, 940, 2)
            compare(origin.x, -230)
            compare(origin.y, 46)
        }

        function test_screenPointCentersWiderOffsetOnOtherScreenPosition() {
            const origin = PresentationAnchor.windowOrigin({ x: 900, y: 44 }, 940, 2)
            compare(origin.x, 430)
            compare(origin.y, 46)
        }
    }
}
