// Fila de lista de Antea (como ThemeWindow): elegida = `surfaceHigh` + barra
// izquierda de 3 px `primary`; el estado actual se marca en `success`.
import QtQuick
import QtQuick.Layouts
import org.antea.player

Rectangle {
    id: row

    property string text
    /// Elemento en uso (se marca con `badge` en `success`).
    property bool current: false
    /// Fila con el cursor de teclado.
    property bool highlighted: false
    property string badge: qsTr("EN USO")
    /// Icono opcional a la izquierda (acciones).
    property string icon
    /// Contenido opcional a la izquierda (p. ej. una miniatura).
    property Component leading: null
    /// Dato secundario a la derecha (duración, nº de entradas).
    property string detail
    /// Recorte del texto (las URL sin título, por el medio).
    property int elideMode: Text.ElideRight
    signal activated()
    signal doubleActivated()

    implicitHeight: Theme.row
    color: highlighted ? Theme.surfaceHigh : (mouse.containsMouse ? Theme.surface : "transparent")

    Rectangle {
        visible: row.highlighted
        width: 3
        anchors.left: parent.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        color: Theme.primary
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 18
        anchors.rightMargin: 12
        spacing: 12

        Loader {
            active: row.leading !== null
            visible: active
            sourceComponent: row.leading
        }

        Icon {
            visible: row.icon.length > 0
            name: row.icon
            size: 16
            color: row.highlighted ? Theme.fg : Theme.fgMuted
        }

        Label {
            Layout.fillWidth: true
            text: row.text
            elide: row.elideMode
            font.pixelSize: Theme.fontRow
            color: row.highlighted || row.current ? Theme.fg : Theme.fgMuted
        }

        Label {
            visible: row.current
            text: row.badge
            color: Theme.success
            font.pixelSize: Theme.fontSmall - 1
            font.letterSpacing: 1
        }

        Label {
            visible: row.detail.length > 0
            text: row.detail
            color: Theme.fgMuted
            font.pixelSize: Theme.fontSmall
        }
    }

    MouseArea {
        id: mouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: row.activated()
        onDoubleClicked: row.doubleActivated()
    }
}
