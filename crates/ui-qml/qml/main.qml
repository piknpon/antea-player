import QtQuick
import QtQuick.Window
import org.antea.player

Window {
    id: root
    width: 1280
    height: 720
    visible: true
    color: "black"
    title: "antea-player"

    PlayerController {
        id: player
    }

    MpvVideoItem {
        id: video
        anchors.fill: parent
    }

    // TEMPORAL (T05-04): botón de prueba; el OSD llega con T05-06.
    Rectangle {
        anchors.left: parent.left
        anchors.bottom: parent.bottom
        anchors.margins: 16
        width: 120
        height: 40
        radius: 6
        color: "#cc202020"

        Text {
            anchors.centerIn: parent
            color: "white"
            text: "Play/Pausa"
        }

        MouseArea {
            anchors.fill: parent
            onClicked: player.playPause()
        }
    }
}
