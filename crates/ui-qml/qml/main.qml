import QtQuick
import QtQuick.Dialogs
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
    /// Pasos de los atajos de salto y volumen.
    readonly property real seekStep: 5
    readonly property int volumeStep: 5

    function toggleFullscreen() {
        visibility = fullscreen ? Window.Windowed : Window.FullScreen;
    }

    /// Ejecuta una acción de `Config.keybindings` (nombres de KeymapModel).
    function perform(action) {
        switch (action) {
        case "play-pause": player.playPause(); break;
        case "seek-forward": player.seekRelative(seekStep); break;
        case "seek-backward": player.seekRelative(-seekStep); break;
        case "volume-up": player.setVolume(Math.min(100, player.volume + volumeStep)); break;
        case "volume-down": player.setVolume(Math.max(0, player.volume - volumeStep)); break;
        case "next-track-video": player.cycleTrack(0); break;
        case "next-track-audio": player.cycleTrack(1); break;
        case "next-track-sub": player.cycleTrack(2); break;
        case "toggle-fullscreen": toggleFullscreen(); break;
        case "next-item": player.next(); break;
        case "prev-item": player.prev(); break;
        case "quit": root.close(); break;
        default: console.warn("acción desconocida:", action);
        }
        osd.poke();
    }

    PlayerController {
        id: player
    }

    // Atajos de config.toml; se regeneran al recargarse la configuración.
    KeymapModel {
        id: keymap
    }

    Instantiator {
        model: keymap
        delegate: Shortcut {
            required property string keySequence
            required property string actionName
            sequences: [keySequence]
            context: Qt.ApplicationShortcut
            onActivated: root.perform(actionName)
        }
    }

    Shortcut {
        sequence: "Esc"
        enabled: root.fullscreen
        onActivated: root.visibility = Window.Windowed
    }

    Shortcut {
        sequences: [StandardKey.Open]
        onActivated: openDialog.open()
    }

    FileDialog {
        id: openDialog
        title: qsTr("Abrir video")
        nameFilters: [
            qsTr("Videos (*.mkv *.mp4 *.webm *.avi *.mov *.m4v *.ts *.m2ts *.mpg *.mpeg *.wmv *.flv *.ogv)"),
            qsTr("Todos (*)")
        ]
        onAccepted: player.open(selectedFile)
    }

    MpvVideoItem {
        id: video
        anchors.fill: parent
    }

    DropArea {
        anchors.fill: parent
        keys: ["text/uri-list"]
        onDropped: drop => {
            if (drop.hasUrls && drop.urls.length > 0) {
                player.open(drop.urls[0]);
                drop.accept();
            }
        }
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
