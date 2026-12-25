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
        panel.player.openUrl(url);
        panel.close();
    }

    onAboutToShow: {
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

                TextInput {
                    id: field
                    anchors.fill: parent
                    anchors.leftMargin: 12
                    anchors.rightMargin: 12
                    verticalAlignment: TextInput.AlignVCenter
                    color: Theme.fg
                    selectionColor: Theme.primary
                    selectedTextColor: Theme.onPrimary
                    font.family: Theme.font
                    font.pixelSize: Theme.fontValue
                    renderType: Text.NativeRendering
                    clip: true
                    selectByMouse: true
                    inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                    // Cursor fijo: sin parpadeo (§10).
                    cursorDelegate: Rectangle {
                        width: 2
                        color: Theme.primary
                        visible: field.cursorVisible
                    }

                    onAccepted: panel.submit()
                    Keys.onPressed: event => {
                        const ctrlU = event.key === Qt.Key_U && (event.modifiers & Qt.ControlModifier);
                        if (event.key !== Qt.Key_Escape && !ctrlU)
                            return;
                        event.accepted = true;
                        if (field.text.length > 0)
                            field.clear();
                        else if (event.key === Qt.Key_Escape)
                            panel.close();
                    }

                    Label {
                        visible: field.text.length === 0
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width
                        elide: Text.ElideRight
                        text: qsTr("Pega o escribe una URL…")
                        color: Theme.fgMuted
                        font.pixelSize: Theme.fontValue
                    }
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

        Label {
            Layout.alignment: Qt.AlignHCenter
            text: field.text.length > 0 ? qsTr("enter abrir · ctrl+u esc borrar") : qsTr("ctrl+v pegar · esc cerrar")
            color: Theme.fgMuted
            font.pixelSize: Theme.fontSmall + 1
        }
    }
}
