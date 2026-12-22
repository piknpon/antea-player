// Playlist de la carpeta (cajón lateral con la anatomía de ThemeWindow:
// cabecera, lista, pie con las teclas). No cuesta nada hasta abrirse: la lista
// solo se crea con el cajón visible y cada fila pide su miniatura al mostrarse.
import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Layouts
import org.antea.player

C.Drawer {
    id: drawer

    edge: Qt.RightEdge
    width: Math.min(600, parent ? parent.width - 120 : 600)
    height: parent ? parent.height : 0
    // Basic fija cada lado según `edge`: hay que dar los cuatro.
    leftPadding: Theme.gap + Theme.border
    rightPadding: Theme.gap + Theme.border
    topPadding: Theme.gap + Theme.border
    bottomPadding: Theme.gap + Theme.border

    PlaylistModel {
        id: playlist
    }

    readonly property int count: playlist.count
    /// Fila con el cursor de teclado.
    property int cur: 0

    onOpened: {
        cur = Math.max(0, playlist.currentIndex);
        if (content.item)
            content.item.forceActiveFocus();
    }

    C.Overlay.modal: Rectangle { color: Theme.veil }
    enter: Transition { NumberAnimation { property: "position"; to: 1; duration: Theme.fade } }
    exit: Transition { NumberAnimation { property: "position"; to: 0; duration: Theme.fade } }

    background: Item {
        Rectangle {
            anchors.fill: parent
            anchors.margins: Theme.gap
            color: Theme.bg
            border.width: Theme.border
            border.color: Theme.primary
        }
    }

    contentItem: Loader {
        id: content
        active: drawer.position > 0
        sourceComponent: ColumnLayout {
            spacing: 0
            focus: true

            Keys.onPressed: event => {
                const k = event.key, t = event.text;
                event.accepted = true;
                if (k === Qt.Key_Down || t === "j")
                    drawer.cur = Math.min(playlist.count - 1, drawer.cur + 1);
                else if (k === Qt.Key_Up || t === "k")
                    drawer.cur = Math.max(0, drawer.cur - 1);
                else if (t === "g")
                    drawer.cur = 0;
                else if (t === "G")
                    drawer.cur = Math.max(0, playlist.count - 1);
                else if (k === Qt.Key_Return || k === Qt.Key_Enter)
                    playlist.jump(drawer.cur);
                else if (t === "q" || k === Qt.Key_Tab)
                    drawer.close();
                else
                    event.accepted = false;
            }

            // Cabecera
            RowLayout {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.header
                Layout.leftMargin: Theme.margin
                Layout.rightMargin: Theme.margin
                spacing: 14

                Icon {
                    name: "list-video"
                    size: 20
                    color: Theme.primary
                }
                Label {
                    text: qsTr("LISTA")
                    color: Theme.primary
                    font.pixelSize: Theme.fontTitle
                    font.letterSpacing: Theme.spacingTitle
                    font.bold: true
                }
                Item { Layout.fillWidth: true }
                Label {
                    visible: playlist.count > 0
                    text: (playlist.currentIndex + 1) + " / " + playlist.count
                    color: Theme.fgMuted
                    font.pixelSize: Theme.fontSmall + 1
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: Theme.outline
            }

            ListView {
                id: list
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: playlist.count > 0
                clip: true
                model: playlist
                currentIndex: drawer.cur
                cacheBuffer: 0
                boundsBehavior: Flickable.StopAtBounds
                highlightFollowsCurrentItem: false
                onCurrentIndexChanged: positionViewAtIndex(currentIndex, ListView.Contain)
                Component.onCompleted: positionViewAtIndex(drawer.cur, ListView.Center)

                delegate: ListRow {
                    id: row
                    required property int index
                    required property string title
                    required property string preview

                    width: ListView.view.width
                    implicitHeight: Theme.rowThumb
                    text: title
                    highlighted: drawer.cur === index
                    current: playlist.currentIndex === index
                    badge: qsTr("ACTUAL")
                    onActivated: drawer.cur = index
                    onDoubleActivated: playlist.jump(index)
                    Component.onCompleted: playlist.requestPreview(index)

                    leading: Rectangle {
                        implicitWidth: 72
                        implicitHeight: 40
                        color: Theme.surfaceHigh
                        border.width: 1
                        border.color: Theme.outline

                        Icon {
                            anchors.centerIn: parent
                            visible: thumb.status !== Image.Ready
                            name: "film"
                            size: 18
                            color: Theme.outline
                        }

                        Image {
                            id: thumb
                            anchors.fill: parent
                            anchors.margins: 1
                            source: row.preview
                            fillMode: Image.PreserveAspectCrop
                            asynchronous: true
                            // Las miniaturas viven en disco (caché con tope): sin copia en RAM.
                            cache: false
                            sourceSize.width: 144
                            opacity: status === Image.Ready ? 1 : 0
                            Behavior on opacity { NumberAnimation { duration: Theme.fade } }
                        }
                    }
                }
            }

            // Vacío
            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: playlist.count === 0

                Column {
                    anchors.centerIn: parent
                    spacing: 8

                    Label {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: qsTr("Sin videos")
                        font.pixelSize: 16
                    }
                    Label {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: qsTr("abre un archivo con ctrl+o o arrástralo aquí")
                        color: Theme.fgMuted
                    }
                }
            }

            // Pie con las teclas
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: Theme.outline
            }
            Label {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.footer
                Layout.leftMargin: Theme.margin
                Layout.rightMargin: Theme.margin
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                text: playlist.count > 0
                      ? qsTr("j k mover · g G primero/último · enter reproducir · tab q esc cerrar")
                      : qsTr("ctrl+o abrir · tab q esc cerrar")
                color: Theme.fgMuted
                font.pixelSize: Theme.fontSmall + 1
            }
        }
    }
}
