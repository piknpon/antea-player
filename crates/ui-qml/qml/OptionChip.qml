import QtQuick
import org.antea.player

// Copia de antea-shell/shell/components/OptionChip.qml (pieza base). Opción seleccionable en fila (frecuencias, escalas…): `active` = valor actual, `cursor` = el que mueve el teclado.
Rectangle {
    id: chip
    property string text
    property string sub
    property bool active: false
    property bool cursor: false
    property bool enabled2: true
    signal clicked()

    implicitWidth: Math.max(label.implicitWidth, subLabel.implicitWidth) + 24
    implicitHeight: sub !== "" ? 46 : 32
    color: active ? Theme.surfaceHigh : "transparent"
    border.width: active ? 2 : 1
    border.color: active ? Theme.primary : (cursor ? Theme.fgMuted : Theme.outline)
    opacity: enabled2 ? 1 : 0.35

    Column {
        anchors.centerIn: parent
        spacing: 1
        Label { id: label; anchors.horizontalCenter: parent.horizontalCenter; text: chip.text; font.pixelSize: Theme.fontValue; color: chip.active ? Theme.fg : Theme.fgMuted }
        Label { id: subLabel; visible: chip.sub !== ""; anchors.horizontalCenter: parent.horizontalCenter; text: chip.sub; font.pixelSize: Theme.fontSmall; color: Theme.fgMuted }
    }
    MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: if (chip.enabled2) chip.clicked() }
}
