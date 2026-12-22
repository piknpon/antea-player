import QtQuick
import QtQuick.Window
import org.antea.player

Window {
    id: root
    width: 1280
    height: 720
    visible: true
    color: "black"
    title: player.title.length > 0 ? player.title + " — antea-player" : "antea-player"

    readonly property bool fullscreen: visibility === Window.FullScreen

    function toggleFullscreen() {
        visibility = fullscreen ? Window.Windowed : Window.FullScreen;
    }

    PlayerController {
        id: player
    }

    MpvVideoItem {
        id: video
        anchors.fill: parent
    }

    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton
        // Cursor oculto en pantalla completa cuando el OSD está escondido.
        cursorShape: root.fullscreen && !osd.shown ? Qt.BlankCursor : Qt.ArrowCursor
        onPositionChanged: osd.poke()
        onClicked: osd.poke()
        onDoubleClicked: root.toggleFullscreen()
    }

    Osd {
        id: osd
        anchors.fill: parent
        player: player
        onPlaylistRequested: playlistDrawer.open()
    }

    PlaylistDrawer {
        id: playlistDrawer
    }
}
