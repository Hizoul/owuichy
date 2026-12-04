import QtQuick

// Relative timestamps for the conversation list, in the style of chat apps:
// "now", "5m", "3h", "yesterday", "Mar 4", "Mar 4, 2025". Pure string/number
// logic so it can be unit-tested; `now` is injectable for determinism.
QtObject {
    id: root

    property real now: 0

    readonly property var monthNames: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun",
        "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"
    ]

    // `updatedMs` is the stored epoch-milliseconds string; anything unparsable
    // or in the future yields "" so the row simply shows no timestamp.
    function relative(updatedMs) {
        const updated = Number(updatedMs)
        if (!isFinite(updated) || updated <= 0)
            return ""
        const now = root.now > 0 ? root.now : Date.now()
        const elapsed = now - updated
        if (elapsed < 0)
            return ""
        const minute = 60 * 1000
        const hour = 60 * minute
        const day = 24 * hour
        if (elapsed < minute)
            return qsTr("now")
        if (elapsed < hour)
            return qsTr("%1m").arg(Math.floor(elapsed / minute))
        if (elapsed < day && root.sameDay(updated, now))
            return qsTr("%1h").arg(Math.floor(elapsed / hour))
        const yesterday = new Date(now - day)
        if (root.sameDay(updated, yesterday.getTime()))
            return qsTr("yesterday")
        const date = new Date(updated)
        const nowDate = new Date(now)
        if (date.getFullYear() === nowDate.getFullYear())
            return qsTr("%1 %2").arg(root.monthNames[date.getMonth()]).arg(date.getDate())
        return qsTr("%1 %2, %3").arg(root.monthNames[date.getMonth()]).arg(date.getDate()).arg(date.getFullYear())
    }

    function sameDay(aMs, bMs) {
        const a = new Date(aMs)
        const b = new Date(bMs)
        return a.getFullYear() === b.getFullYear()
            && a.getMonth() === b.getMonth()
            && a.getDate() === b.getDate()
    }
}
