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
    Accessible.name: "Toggle Omarchy Chat"
    onPressed: function(mouseButton) {
      const anchor = button.mapToGlobal(Qt.point(button.width / 2, button.height))
      const x = Math.round(anchor.x - 470)
      const y = Math.round(anchor.y + 8)
      Quickshell.execDetached([
        "busctl", "--user", "--", "call",
        "org.omarchy.OmarchyChat",
        "/org/omarchy/OmarchyChat",
        "org.omarchy.OmarchyChat1",
        "ToggleAt", "ii", String(x), String(y)
      ])
    }
  }
}
