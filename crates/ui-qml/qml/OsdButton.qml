// Botón de icono del OSD (como BarButton): recto, hover `surface`, activo
// `surfaceHigh` con el icono en `primary`.
import QtQuick
import org.antea.player

Item {
    id: button

    property string icon
    property int iconSize: Theme.iconOsd
    property bool active: false
    /// Color del icono activo (p. ej. `tertiary` para «silenciado», §4).
    property color activeColor: Theme.primary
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
}
