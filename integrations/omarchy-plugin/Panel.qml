import QtQuick
import QtQuick.Controls
import Quickshell
import qs.Commons
import qs.Ui

Item {
  id: root

  property var shell: null
  property var manifest: null
  property bool closingFromHost: false

  function open(payloadJson) {
    closingFromHost = false
    window.visible = true
    Qt.callLater(function() { popOutButton.forceActiveFocus() })
  }

  function close() {
    closingFromHost = true
    window.visible = false
    closingFromHost = false
  }

  function requestClose() {
    if (shell && typeof shell.hide === "function")
      shell.hide("omarchy-owui.chat")
    else
      window.visible = false
  }

  FloatingWindow {
    id: window
    title: "Omarchy Chat"
    color: Color.menu.background
    implicitWidth: 360
    implicitHeight: 190
    minimumSize: Qt.size(320, 160)

    onVisibleChanged: {
      if (!visible && !root.closingFromHost)
        root.requestClose()
    }

    Column {
      anchors.fill: parent
      anchors.margins: Style.spacing.panelPadding
      spacing: Style.spacing.controlPaddingY

      Label {
        width: parent.width
        text: "Omarchy Chat"
        color: Color.menu.text
        font.family: Style.font.menuFamily
        font.pixelSize: Style.font.title
        wrapMode: Text.Wrap
      }

      Label {
        width: parent.width
        text: "The native app owns conversations, providers, credentials, and sync."
        color: Color.menu.text
        font.family: Style.font.menuFamily
        wrapMode: Text.Wrap
      }

      Row {
        spacing: Style.spacing.controlPaddingX

        Button {
          id: popOutButton
          text: "Pop out to app window"
          onClicked: Quickshell.execDetached([
            "busctl", "--user", "call",
            "org.omarchy.OmarchyChat",
            "/org/omarchy/OmarchyChat",
            "org.omarchy.OmarchyChat1",
            "Present"
          ])
        }

        Button {
          text: "Hide app window"
          onClicked: Quickshell.execDetached([
            "busctl", "--user", "call",
            "org.omarchy.OmarchyChat",
            "/org/omarchy/OmarchyChat",
            "org.omarchy.OmarchyChat1",
            "Hide"
          ])
        }
      }
    }
  }
}
