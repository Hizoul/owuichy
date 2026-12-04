import QtQuick
import QtTest
import "../../qml"

Item {
    width: 200
    height: 100

    TimeFormat {
        id: format
        // Fixed clock: Wed 2026-03-04 15:00:00 UTC.
        now: Date.UTC(2026, 2, 4, 15, 0, 0)
    }

    TestCase {
        name: "TimeFormat"
        when: windowShown

        function test_underAMinuteIsNow() {
            compare(format.relative(format.now - 30 * 1000), "now")
            compare(format.relative(format.now), "now")
        }

        function test_minutesAndHours() {
            compare(format.relative(format.now - 5 * 60 * 1000), "5m")
            compare(format.relative(format.now - 3 * 60 * 60 * 1000), "3h")
        }

        function test_earlierTodayIsStillHoursAndYesterdayIsNamed() {
            // 02:00 same day is 13h ago but not "yesterday".
            compare(format.relative(Date.UTC(2026, 2, 4, 2, 0, 0)), "13h")
            compare(format.relative(Date.UTC(2026, 2, 3, 18, 0, 0)), "yesterday")
        }

        function test_olderDatesShowDayMonthThenYear() {
            compare(format.relative(Date.UTC(2026, 1, 12, 9, 0, 0)), "Feb 12")
            compare(format.relative(Date.UTC(2025, 11, 31, 9, 0, 0)), "Dec 31, 2025")
        }

        function test_invalidEmptyOrFutureYieldsNothing() {
            compare(format.relative(""), "")
            compare(format.relative("0"), "")
            compare(format.relative("not-a-number"), "")
            compare(format.relative(String(format.now + 60 * 1000)), "")
        }
    }
}
