import QtQuick
import QtQuick.Controls

// Slim, theme-adaptive scrollbar matching Omarchy's surfaces and Hyprland corner rounding.
ScrollBar {
    id: control
    padding: 2
    minimumSize: 0.12
    hoverEnabled: true

    contentItem: Rectangle {
        visible: control.size < 1.0 && control.policy !== ScrollBar.AlwaysOff
        implicitWidth: control.orientation === Qt.Vertical ? 6 : 100
        implicitHeight: control.orientation === Qt.Vertical ? 100 : 6
        radius: Theme.r(3)
        color: control.pressed ? Theme.accent
             : control.hovered ? Theme.textMuted
             : Theme.withAlpha(Theme.textDim, 0.55)
        opacity: (control.policy === ScrollBar.AlwaysOn || control.active || control.hovered || control.pressed) ? 1.0 : 0.35

        Behavior on color { ColorAnimation { duration: Theme.duration(100) } }
        Behavior on opacity { NumberAnimation { duration: Theme.duration(150) } }
    }

    background: Item {}
}
