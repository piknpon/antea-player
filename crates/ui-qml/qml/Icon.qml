// Icono SVG de qml/icons teñido con un rol del tema (§6). `icon.color` de
// Controls colorea la imagen una vez y la guarda en caché (sin shader por
// fotograma). Deshabilitado: no captura clics, que llegan al padre.
import QtQuick
import QtQuick.Controls.Basic as C
import org.antea.player

C.Button {
    property string name
    property int size: 16
    property color color: Theme.fg

    enabled: false
    flat: true
    padding: 0
    background: null
    focusPolicy: Qt.NoFocus
    display: C.AbstractButton.IconOnly
    icon.source: name.length > 0 ? Qt.resolvedUrl("icons/" + name + ".svg") : ""
    icon.width: size
    icon.height: size
    icon.color: color
    implicitWidth: size
    implicitHeight: size
}
