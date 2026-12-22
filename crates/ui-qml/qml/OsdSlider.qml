// Barra fina y plana (estilo TUI): pista `outline`, recorrido `fill` y tirador
// recto de 3 px que crece al pasar el cursor o al arrastrar.
import QtQuick
import QtQuick.Controls.Basic as C
import org.antea.player

C.Slider {
    id: slider

    property color fill: Theme.primary

    implicitHeight: 24
    padding: 0
    focusPolicy: Qt.NoFocus
    opacity: enabled ? 1 : 0.35

    background: Item {
        x: slider.leftPadding
        y: slider.topPadding + (slider.availableHeight - height) / 2
        width: slider.availableWidth
        height: 3

        Rectangle {
            anchors.fill: parent
            color: Theme.outline
        }
        Rectangle {
            width: slider.visualPosition * parent.width
            height: parent.height
            color: slider.fill
        }
    }

    handle: Rectangle {
        x: slider.leftPadding + slider.visualPosition * (slider.availableWidth - width)
        y: slider.topPadding + (slider.availableHeight - height) / 2
        width: 3
        height: slider.pressed || slider.hovered ? 16 : 12
        color: slider.pressed ? Theme.fg : slider.fill
    }
}
