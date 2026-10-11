.pragma library

function windowOrigin(screenPoint, windowWidth, gap) {
    return {
        x: Math.round(screenPoint.x - windowWidth / 2),
        y: Math.round(screenPoint.y + gap)
    }
}
