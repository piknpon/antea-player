// Abrir una URL (acción `open-url`, ctrl+u): un campo de una línea, con el
// portapapeles si contiene una URL. Anatomía de TrackPanel/HelpPanel; el
// campo, la de §3 (40 px, `surface`, borde `primary` con foco). Mientras se
// escribe ninguna tecla se escapa a otros atajos (ni `q`); `Esc` borra y,
// con el campo vacío, cierra (§8).
import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Layouts
import org.antea.player

C.Popup {
    id: panel

    required property PlayerController player
    /// La lista actual tiene cambios sin guardar: abrir pide un segundo enter (§8).
    property bool unsaved: false
    property bool armed: false

    parent: C.Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(Theme.panelWidth, parent ? parent.width - 120 : Theme.panelWidth)
    modal: true
    focus: true
    padding: Theme.panelPad
    // `Esc` lo gestiona el campo por capas.
    closePolicy: C.Popup.CloseOnPressOutside

    C.Overlay.modal: Rectangle { color: Theme.veil }
    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.fade } }
    exit: Transition { NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.fade } }
    background: Rectangle {
        color: Theme.bg
        border.width: Theme.border
        border.color: Theme.primary
    }

    function submit() {
        const url = field.text.trim();
        if (url.length === 0)
            return;
        if (panel.unsaved && !panel.armed) {
            panel.armed = true;
            return;
        }
        panel.player.openUrl(url);
        panel.close();
    }

    onAboutToShow: {
        armed = false;
        // El portapapeles solo se usa si es una URL web.
        field.clear();
        field.paste();
        if (!/^https?:\/\/\S+$/i.test(field.text.trim()))
            field.clear();
    }
    onOpened: {
        field.forceActiveFocus();
        field.selectAll();
    }

    contentItem: ColumnLayout {
        spacing: 16

        // Cabecera
        RowLayout {
            spacing: 12

            Icon {
                name: "link"
                size: 20
                color: Theme.primary
            }
            Label {
                text: qsTr("ABRIR URL")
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

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 8

            Rectangle {
                Layout.fillWidth: true
                implicitHeight: Theme.row
                color: Theme.surface
                border.width: 1
                border.color: field.activeFocus ? Theme.primary : Theme.outline

                LineInput {
                    id: field
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    placeholder: qsTr("Pega o escribe una URL…")
                    inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                    onAccepted: panel.submit()
                    onTextChanged: panel.armed = false
                    onCancelled: panel.close()
                }
            }

            Label {
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                text: qsTr("YouTube y los demás sitios que admite yt-dlp.")
                color: Theme.fgMuted
                font.pixelSize: Theme.fontRow
            }
        }

        // Confirmación en `tertiary`, encima del pie (como los avisos de TimeoutPanel).
        Label {
            Layout.fillWidth: true
            visible: panel.armed
            wrapMode: Text.WordWrap
            text: qsTr("La lista actual no está guardada. Pulsa enter otra vez para reemplazarla.")
            color: Theme.tertiary
            font.pixelSize: Theme.fontRow
        }

        Label {
            Layout.alignment: Qt.AlignHCenter
            text: panel.armed ? qsTr("enter reemplazar · ctrl+u esc borrar")
                  : field.text.length > 0 ? qsTr("enter abrir · ctrl+u esc borrar") : qsTr("ctrl+v pegar · esc cerrar")
            color: Theme.fgMuted
            font.pixelSize: Theme.fontSmall + 1
        }
    }
}
