// Texto de Antea: única familia y color por defecto del tema (§4).
import QtQuick
import org.antea.player

Text {
    color: Theme.fg
    font.family: Theme.font
    font.pixelSize: Theme.fontSize
    renderType: Text.NativeRendering
}
