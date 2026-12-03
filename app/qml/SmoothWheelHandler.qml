import QtQuick

// Browser-style wheel scrolling for a Flickable. Touchpads apply their pixel
// deltas directly. Mouse notches move a fixed distance that grows when notches
// arrive in quick succession, and the view glides to the target position.
// Place it as a child of the Flickable so it receives wheel events over it.
WheelHandler {
    id: root

    required property Flickable flickable
    property real notchPixels: 100
    property real maxAccelerationFactor: 4
    property int accelerationWindowMs: 120
    property real targetY: 0
    property real accelerationFactor: 1
    property real lastNotchMs: 0
    // Touchpad tuning: raw pixel deltas are scaled by touchpadGain, and when the
    // gesture ends the view keeps moving by the recent velocity over momentumMs.
    property real touchpadGain: 2.5
    property real touchpadVelocity: 0 // px per ms, positive toward the end
    property real lastTouchpadMs: 0
    property real momentumMs: 350

    readonly property real minContentY: flickable.originY
    readonly property real maxContentY: flickable.originY
        + Math.max(0, flickable.contentHeight - flickable.height)

    acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
    acceptedModifiers: Qt.NoModifier

    function clampContentY(y) {
        return Math.max(minContentY, Math.min(maxContentY, y))
    }

    // Positive pixels scroll toward the end of the content.
    function scrollBy(pixels) {
        momentum.stop()
        const base = glide.running ? root.targetY : flickable.contentY
        root.targetY = clampContentY(base + pixels)
        glide.stop()
        glide.from = flickable.contentY
        glide.to = root.targetY
        glide.start()
    }

    function scrollDirectly(pixels) {
        glide.stop()
        momentum.stop()
        flickable.contentY = clampContentY(flickable.contentY + pixels)
        root.targetY = flickable.contentY
    }

    function scrollTouchpad(pixels) {
        const now = Date.now()
        const dt = Math.max(1, now - lastTouchpadMs)
        const scaled = pixels * touchpadGain
        // A pause longer than 100 ms starts a new gesture; otherwise smooth the velocity.
        touchpadVelocity = dt > 100 ? scaled / dt
            : 0.6 * touchpadVelocity + 0.4 * (scaled / dt)
        lastTouchpadMs = now
        scrollDirectly(scaled)
    }

    function startMomentum() {
        const v = touchpadVelocity
        touchpadVelocity = 0
        if (Math.abs(v) < 0.05)
            return
        momentum.stop()
        momentum.from = flickable.contentY
        momentum.to = clampContentY(flickable.contentY + v * momentumMs)
        momentum.start()
    }

    onWheel: function(event) {
        // A mouse notch reports angleDelta in multiples of 120 (and a pixelDelta
        // estimate that must not be used). Touchpads send small, uneven angles
        // with real pixel deltas.
        const angle = event.angleDelta.y
        const mouseNotch = angle !== 0 && angle % 120 === 0
        if (!mouseNotch && event.pixelDelta.y !== 0) {
            // Wheel angle is positive when scrolling up (toward the start).
            scrollTouchpad(-event.pixelDelta.y)
        } else if (angle !== 0) {
            const now = Date.now()
            if (now - lastNotchMs < accelerationWindowMs)
                accelerationFactor = Math.min(maxAccelerationFactor, accelerationFactor * 1.5)
            else
                accelerationFactor = 1
            lastNotchMs = now
            scrollBy(-(angle / 120) * notchPixels * accelerationFactor)
        }
        // Phase 3 is ScrollEnd: fingers lifted, so continue with momentum.
        if (event.phase === 3)
            startMomentum()
        event.accepted = true
    }

    // Pointer handlers take no child objects, so these are typed property
    // values rather than children.
    property NumberAnimation glide: NumberAnimation {
        target: root.flickable
        property: "contentY"
        duration: 160
        easing.type: Easing.OutCubic
    }

    property NumberAnimation momentum: NumberAnimation {
        target: root.flickable
        property: "contentY"
        duration: 500
        easing.type: Easing.OutCubic
    }

    property Connections movementWatch: Connections {
        target: root.flickable
        function onMovementStarted() { root.glide.stop() }
    }
}
