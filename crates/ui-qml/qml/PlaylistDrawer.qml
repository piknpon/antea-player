// Playlist de la carpeta. No cuesta nada hasta abrirse: la lista solo se
// crea con el drawer visible y cada fila pide su miniatura al mostrarse.
import QtQuick
import QtQuick.Controls
import org.antea.player

Drawer {
    id: drawer

    edge: Qt.RightEdge
    width: Math.min(420, parent ? parent.width * 0.8 : 420)
    height: parent ? parent.height : 0

    PlaylistModel {
        id: playlist
    }

    readonly property int count: playlist.count

    background: Rectangle {
        color: "#e6141414"
    }

    Loader {
        anchors.fill: parent
        active: drawer.position > 0
        sourceComponent: ListView {
            id: list
            clip: true
            model: playlist
            currentIndex: playlist.currentIndex
            cacheBuffer: 0
            ScrollBar.vertical: ScrollBar {}
            Component.onCompleted: positionViewAtIndex(playlist.currentIndex, ListView.Center)

            delegate: ItemDelegate {
                id: row
                required property int index
                required property string title
                required property string preview

                width: ListView.view.width
                height: 76
                highlighted: ListView.isCurrentItem
                onClicked: playlist.jump(index)
                Component.onCompleted: playlist.requestPreview(index)

                contentItem: Row {
                    spacing: 12

                    Rectangle {
                        width: 112
                        height: 63
                        color: "#222"
                        anchors.verticalCenter: parent.verticalCenter

                        Image {
                            anchors.fill: parent
                            source: row.preview
                            visible: row.preview.length > 0
                            fillMode: Image.PreserveAspectCrop
                            asynchronous: true
                            // Las miniaturas viven en disco (caché con tope): sin copia en RAM.
                            cache: false
                            sourceSize.width: 224
                        }
                    }

                    Label {
                        width: row.width - 112 - 36
                        anchors.verticalCenter: parent.verticalCenter
                        text: row.title
                        color: "white"
                        elide: Text.ElideRight
                        font.bold: row.highlighted
                    }
                }
            }
        }
    }
}
