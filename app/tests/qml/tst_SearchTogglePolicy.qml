import QtQuick
import QtTest
import "../../qml"

Item {
    SearchTogglePolicy {
        id: policy
    }

    TestCase {
        name: "SearchTogglePolicy"

        function init() {
            policy.busy = false
            policy.hasSelectedInstance = true
            policy.capabilityKnown = false
            policy.webSearchAvailable = false
        }

        function test_unknownCapabilityAllowsAnExplicitAttemptButIsNotDefaultedOn() {
            verify(policy.toggleEnabled)
            verify(!policy.defaultEnabled)
        }

        function test_explicitlyUnavailableCapabilityDisablesToggle() {
            policy.capabilityKnown = true
            policy.webSearchAvailable = false
            verify(!policy.toggleEnabled)
        }

        function test_searchRequiresAConfiguredInstance() {
            policy.hasSelectedInstance = false
            verify(!policy.toggleEnabled)
        }

        function test_busyStateDisablesSearch() {
            policy.busy = true
            verify(!policy.toggleEnabled)
        }
    }
}
