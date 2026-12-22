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

    MpvVideoItem {
        id: video
        anchors.fill: parent
    }
}
