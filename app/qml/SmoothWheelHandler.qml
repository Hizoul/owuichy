import QtQuick

// Browser-style wheel scrolling for a Flickable, modeled on Firefox's APZ
// (gfx/layers/apz). Touchpads move with their pixel deltas, scaled by
// touchpadGain, and when the gesture ends they fling with Firefox's friction
// curve. Mouse notches move a fixed distance that grows when notches arrive in
// quick succession, and the view glides to the target position. Place it as a
// child of the Flickable so it receives wheel events over it.
WheelHandler {
    id: root

    required property Flickable flickable
    property real notchPixels: 100
    property real maxAccelerationFactor: 4
    property int accelerationWindowMs: 120
    property real targetY: 0
    property real accelerationFactor: 1
    property real lastNotchMs: 0

    // Touchpad model. Values from Firefox's StaticPrefList.yaml:
    //   apz.fling_friction 0.002, apz.fling_min_velocity_threshold 0.5 (px/ms),
    //   apz.fling_stopped_threshold 0.01 (px/ms),
    //   apz.velocity_relevance_time_ms 100, apz.max_velocity_queue_size 5.
    // touchpadGain is a deliberate deviation from Firefox (which uses 1:1).
    property real touchpadGain: 2.5
    property real flingFriction: 0.002
    property real flingMinVelocity: 0.5
    property real flingStoppedVelocity: 0.01
    property int velocityRelevanceMs: 100
    property int maxVelocitySamples: 5
    property int minVelocitySampleMs: 5
    property var velocitySamples: [] // {t, v}, v in finger px/ms, positive toward end
    property real sampleAccumPx: 0
    property real sampleStartMs: 0
    property real lastFingerMs: 0
    property real flingV0: 0 // content px/ms
    property real flingStartY: 0
    property real flingElapsedMs: 0
    property real flingLastMs: 0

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
        fling.stop()
        const base = glide.running ? root.targetY : flickable.contentY
        root.targetY = clampContentY(base + pixels)
        glide.stop()
        glide.from = flickable.contentY
        glide.to = root.targetY
        glide.start()
    }

    function scrollDirectly(pixels) {
        glide.stop()
        fling.stop()
        flickable.contentY = clampContentY(flickable.contentY + pixels)
        root.targetY = flickable.contentY
    }

    // Records finger velocity the way Firefox's SimpleVelocityTracker does:
    // each sample is distance over time since the previous sample, and samples
    // closer than minVelocitySampleMs accumulate into the next one.
    function trackFinger(pixels) {
        const now = Date.now()
        if (now - lastFingerMs > velocityRelevanceMs) {
            velocitySamples = []
            sampleAccumPx = 0
            sampleStartMs = now
        }
        lastFingerMs = now
        sampleAccumPx += pixels
        const dt = now - sampleStartMs
        if (dt < minVelocitySampleMs)
            return
        let samples = velocitySamples.concat([{ t: now, v: sampleAccumPx / dt }])
        if (samples.length > maxVelocitySamples)
            samples = samples.slice(samples.length - maxVelocitySamples)
        velocitySamples = samples
        sampleAccumPx = 0
        sampleStartMs = now
    }

    // Mean of the samples inside the relevance window, as in ComputeVelocity.
    function fingerVelocity(now) {
        let sum = 0
        let count = 0
        for (const s of velocitySamples) {
            if (now - s.t < velocityRelevanceMs) {
                sum += s.v
                count++
            }
        }
        return count > 0 ? sum / count : 0
    }

    function scrollTouchpad(pixels) {
        trackFinger(pixels)
        scrollDirectly(pixels * touchpadGain)
    }

    function startFling() {
        const now = Date.now()
        const v = fingerVelocity(now)
        velocitySamples = []
        // Firefox starts no fling at or below the minimum (finger velocity).
        if (Math.abs(v) <= flingMinVelocity)
            return
        glide.stop()
        flingV0 = v * touchpadGain
        flingStartY = flickable.contentY
        flingElapsedMs = 0
        flingLastMs = now
        fling.start()
    }

    // Firefox friction: v(t) = v0 * (1 - f)^t per ms, so the distance travelled
    // is v0 * (1 - (1 - f)^t) / -ln(1 - f). Stops when velocity falls below the
    // stopped threshold or the view reaches the content edge.
    function stepFling() {
        const now = Date.now()
        flingElapsedMs += now - flingLastMs
        flingLastMs = now
        const keep = 1 - flingFriction
        const decay = Math.pow(keep, flingElapsedMs)
        const v = flingV0 * decay
        const target = flingStartY + flingV0 * (1 - decay) / -Math.log(keep)
        const y = clampContentY(target)
        flickable.contentY = y
        root.targetY = y
        if (Math.abs(v) < flingStoppedVelocity || y !== target)
            fling.stop()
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
        // Phase 3 is ScrollEnd: fingers lifted, so continue with the fling.
        if (event.phase === 3)
            startFling()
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

    property Timer fling: Timer {
        interval: 16
        repeat: true
        onTriggered: root.stepFling()
    }

    property Connections movementWatch: Connections {
        target: root.flickable
        function onMovementStarted() {
            root.glide.stop()
            root.fling.stop()
        }
    }
}
