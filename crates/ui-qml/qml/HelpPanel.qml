// Panel de ayuda (? o F1): los atajos reales de config.toml, agrupados, más
// las teclas fijas. Anatomía de TrackPanel/TimeoutPanel.
import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Layouts
import org.antea.player

C.Popup {
    id: panel

    /// acción → teclas legibles (lo construye main.qml desde KeymapModel).
    property var keyMap: ({})
    /// Segundos de los saltos (los de la ventana).
    property real seekStep: 5

    function keys(action) {
        return (keyMap[action] || []).join("  ");
    }

    // Grupos: [título, [[descripción, teclas], …]]. Las acciones sin tecla se omiten.
    readonly property var groups: {
        const row = (label, action) => [label, panel.keys(action)];
        const fixed = (label, keys) => [label, keys];
        const all = [
            [qsTr("REPRODUCCIÓN"), [
                row(qsTr("Reproducir / pausar"), "play-pause"),
                row(qsTr("Retroceder %1 s").arg(panel.seekStep), "seek-backward"),
                row(qsTr("Adelantar %1 s").arg(panel.seekStep), "seek-forward"),
                row(qsTr("Subir volumen"), "volume-up"),
                row(qsTr("Bajar volumen"), "volume-down"),
                row(qsTr("Silenciar"), "toggle-mute"),
                fixed(qsTr("Volver al inicio tras reanudar"), "R")
            ]],
            [qsTr("LISTA"), [
                row(qsTr("Lista de reproducción"), "toggle-playlist"),
                row(qsTr("Biblioteca de listas"), "toggle-library"),
                row(qsTr("Guardar la lista"), "save-playlist"),
                row(qsTr("Siguiente"), "next-item"),
                row(qsTr("Anterior"), "prev-item")
            ]],
            [qsTr("EN LA LISTA"), [
                fixed(qsTr("Reordenar"), "J  K"),
                fixed(qsTr("Quitar de la lista"), "d  supr"),
                fixed(qsTr("Añadir una URL"), "a"),
                fixed(qsTr("Añadir archivos"), "o"),
                fixed(qsTr("Cambiar de vista"), "tab  b")
            ]],
            [qsTr("EN LA BIBLIOTECA"), [
                fixed(qsTr("Abrir la lista"), "enter"),
                fixed(qsTr("Renombrar"), "r"),
                fixed(qsTr("Borrar (dos veces)"), "x")
            ]],
            [qsTr("PISTAS"), [
                row(qsTr("Panel de pistas"), "show-tracks"),
                row(qsTr("Siguiente pista de audio"), "next-track-audio"),
                row(qsTr("Siguiente subtítulo"), "next-track-sub"),
                row(qsTr("Siguiente pista de video"), "next-track-video")
            ]],
            [qsTr("VENTANA"), [
                fixed(qsTr("Abrir archivo"), "ctrl+o"),
                row(qsTr("Abrir URL"), "open-url"),
                row(qsTr("Pantalla completa"), "toggle-fullscreen"),
                fixed(qsTr("Salir de pantalla completa"), "esc"),
                fixed(qsTr("Esta ayuda"), "?  f1"),
                row(qsTr("Salir"), "quit")
            ]]
        ];
        return all.map(g => [g[0], g[1].filter(r => r[1].length > 0)]).filter(g => g[1].length > 0);
    }

    parent: C.Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(Theme.panelWidth, parent ? parent.width - 120 : Theme.panelWidth)
    height: Math.min(implicitHeight, parent ? parent.height - 2 * Theme.pad : implicitHeight)
    modal: true
    focus: true
    padding: Theme.panelPad
    closePolicy: C.Popup.CloseOnEscape | C.Popup.CloseOnPressOutside

    C.Overlay.modal: Rectangle { color: Theme.veil }
    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.fade } }
    exit: Transition { NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.fade } }
    background: Rectangle {
        color: Theme.bg
        border.width: Theme.border
        border.color: Theme.primary
    }

    onOpened: body.forceActiveFocus()

    contentItem: ColumnLayout {
        id: body
        spacing: 16
        focus: true

        Keys.onPressed: event => {
            const k = event.key, t = event.text;
            event.accepted = true;
            if (k === Qt.Key_Down || t === "j")
                flick.contentY = Math.min(Math.max(0, flick.contentHeight - flick.height), flick.contentY + 40);
            else if (k === Qt.Key_Up || t === "k")
                flick.contentY = Math.max(0, flick.contentY - 40);
            else if (t === "q" || t === "?" || k === Qt.Key_F1)
                panel.close();
            else
                event.accepted = false;
        }

        // Cabecera
        RowLayout {
            spacing: 12

            Icon {
                name: "help-circle"
                size: 20
                color: Theme.primary
            }
            Label {
                text: qsTr("ATAJOS")
                color: Theme.primary
                font.pixelSize: Theme.fontTitle
                font.letterSpacing: Theme.spacingTitle
                font.bold: true
            }
        }

        Rectangle {
            Layout.fillWidth: true
            implicitHeight: 1
            color: Theme.outline
        }

        Flickable {
            id: flick
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredHeight: sections.implicitHeight
            contentHeight: sections.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            ColumnLayout {
                id: sections
                width: flick.width
                spacing: 16

                Repeater {
                    model: panel.groups

                    delegate: ColumnLayout {
                        id: group
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 0

                        Label {
                            Layout.bottomMargin: 6
                            text: group.modelData[0]
                            color: Theme.fgMuted
                            font.pixelSize: Theme.fontSmall
                            font.letterSpacing: Theme.spacingLabel
                        }

                        Repeater {
                            model: group.modelData[1]

                            delegate: RowLayout {
                                id: entry
                                required property var modelData
                                Layout.fillWidth: true
                                Layout.preferredHeight: 30
                                spacing: 12

                                Label {
                                    Layout.fillWidth: true
                                    Layout.leftMargin: 18
                                    text: entry.modelData[0]
                                    font.pixelSize: Theme.fontRow
                                    color: Theme.fgMuted
                                    elide: Text.ElideRight
                                }
                                Label {
                                    Layout.rightMargin: 12
                                    text: entry.modelData[1]
                                    color: Theme.fg
                                    font.pixelSize: Theme.fontRow
                                    font.bold: true
                                }
                            }
                        }
                    }
                }
            }
        }

        Label {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            text: qsTr("Los atajos se cambian en [keybindings] de config.toml.")
            color: Theme.fgMuted
            font.pixelSize: Theme.fontRow
        }
        Label {
            Layout.alignment: Qt.AlignHCenter
            text: (flick.contentHeight > flick.height ? qsTr("j k desplazar · ") : "") + qsTr("q esc ? f1 cerrar")
            color: Theme.fgMuted
            font.pixelSize: Theme.fontSmall + 1
        }
    }
}
