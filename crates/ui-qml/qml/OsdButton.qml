// Botón de icono del OSD (como BarButton): recto, hover `surface`, activo
// `surfaceHigh` con el icono en `primary`.
import QtQuick
import QtQuick.Controls.Basic as C
import org.antea.player

Item {
    id: button

    property string icon
    property int iconSize: Theme.iconOsd
    property bool active: false
    /// Color del icono activo (p. ej. `tertiary` para «silenciado», §4).
    property color activeColor: Theme.primary
    /// Tooltip: acción y su tecla (vacío = sin tooltip).
    property string tip
    signal clicked()

    implicitWidth: Theme.osdButton
    implicitHeight: Theme.osdButton

    Rectangle {
        anchors.fill: parent
        color: button.active ? Theme.surfaceHigh : (mouse.containsMouse ? Theme.surface : "transparent")
    }

    Icon {
        anchors.centerIn: parent
        name: button.icon
        size: button.iconSize
        color: button.active ? button.activeColor : Theme.fg
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: button.clicked()
    }

    C.ToolTip {
        visible: mouse.containsMouse && button.tip.length > 0
        delay: 600
        padding: 6
        leftPadding: 10
        rightPadding: 10
        contentItem: Label {
            text: button.tip
            font.pixelSize: Theme.fontSmall + 1
        }
        background: Rectangle {
            color: Theme.bg
            border.width: 1
            border.color: Theme.outline
        }
    }
}
