import QtQuick
import Quickshell
import qs.Commons
import qs.Ui

BarWidget {
  id: root
  moduleName: "omarchy-owui.chat"

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: "\uf086"
    slotSize: Style.bar.statusSlot
    fontSize: Style.font.caption
    tooltipText: "Omarchy Chat"
    Accessible.name: "Open Omarchy Chat controls"
    onPressed: Quickshell.execDetached([
      "omarchy-shell", "shell", "toggle", "omarchy-owui.chat", "{}"
    ])
  }
}
