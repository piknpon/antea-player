// Controles sobre el video: QML puro, sin lógica de negocio. Lee las
// propiedades del PlayerController y llama a sus invocables.
// Franja inferior de 48 px con velo plano (DESIGN.md §3, variante OSD).
import QtQuick
import QtQuick.Layouts
import org.antea.player

Item {
    id: osd

    required property var player
    /// Ítems de la playlist (los botones de anterior/siguiente solo con > 1).
    property int itemCount: 0
    property bool playlistOpen: false
    property bool fullscreen: false
    /// El último archivo no se pudo reproducir (aviso de error visible).
    property bool failed: false
    /// Texto de tooltip «Acción  tecla» (lo da la ventana, que conoce los atajos).
    property var tip: (label, action) => label
    /// Se pide abrir la playlist (lo atiende la ventana).
    signal playlistRequested()
    signal fullscreenRequested()
    /// Visible mientras el ratón se mueve o un control está en uso.
    property bool shown: true
    readonly property bool tracksOpen: trackPanel.opened
    readonly property bool busy: seekBar.pressed || volumeBar.pressed || tracksOpen || playlistOpen

    function formatTime(seconds) {
        if (!isFinite(seconds) || seconds < 0)
            return "--:--";
        const total = Math.floor(seconds);
        const h = Math.floor(total / 3600);
        const m = Math.floor((total % 3600) / 60);
        const s = total % 60;
        const pad = n => n < 10 ? "0" + n : "" + n;
        return h > 0 ? h + ":" + pad(m) + ":" + pad(s) : m + ":" + pad(s);
    }

    /// Reinicia el temporizador de auto-ocultado.
    function poke() {
        shown = true;
        hideTimer.restart();
    }

    function openTracks() {
        trackPanel.open();
        poke();
    }

    TrackPanel {
        id: trackPanel
        player: osd.player
        onClosed: osd.poke()
    }

    Timer {
        id: hideTimer
        interval: 2000
        running: true
        onTriggered: if (!osd.busy) osd.shown = false
    }

    Rectangle {
        id: bar
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: Theme.osdHeight
        color: Theme.veilStrong
        opacity: osd.shown ? 1 : 0
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: Theme.fade } }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            height: 1
            color: Theme.outline
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: Theme.margin
            anchors.rightMargin: Theme.margin
            spacing: 14

            RowLayout {
                spacing: 0

                OsdButton {
                    visible: osd.itemCount > 1
                    icon: "skip-back"
                    tip: osd.tip(qsTr("Anterior"), "prev-item")
                    onClicked: { osd.player.prev(); osd.poke(); }
                }
                OsdButton {
                    enabled: osd.player.status !== 0
                    opacity: enabled ? 1 : 0.35
                    icon: osd.player.status === 2 ? "pause" : "play"
                    tip: osd.tip(qsTr("Reproducir / pausar"), "play-pause")
                    iconSize: 20
                    onClicked: { osd.player.playPause(); osd.poke(); }
                }
                OsdButton {
                    visible: osd.itemCount > 1
                    icon: "skip-forward"
                    tip: osd.tip(qsTr("Siguiente"), "next-item")
                    onClicked: { osd.player.next(); osd.poke(); }
                }
            }

            // Estado en una palabra (§5): «en curso» en tertiary.
            Label {
                readonly property bool failedHere: osd.failed && osd.player.status === 4
                visible: osd.player.status === 1 || osd.player.status === 4
                text: osd.player.status === 1 ? qsTr("CARGANDO…") : (failedHere ? qsTr("FALLO") : qsTr("TERMINADO"))
                color: osd.player.status === 1 ? Theme.tertiary : (failedHere ? Theme.error : Theme.fgMuted)
                font.pixelSize: Theme.fontSmall
                font.letterSpacing: Theme.spacingLabel
            }

            Row {
                visible: osd.player.status !== 0
                spacing: 6

                Label {
                    text: osd.formatTime(seekBar.pressed ? seekBar.value : osd.player.position)
                    font.pixelSize: Theme.fontRow
                }
                Label {
                    text: "/ " + osd.formatTime(osd.player.duration)
                    color: Theme.fgMuted
                    font.pixelSize: Theme.fontRow
                }
            }

            OsdSlider {
                id: seekBar
                Layout.fillWidth: true
                from: 0
                to: Math.max(osd.player.duration, 0.001)
                enabled: osd.player.duration > 0
                // Sigue a la reproducción salvo mientras se arrastra.
                Binding on value {
                    when: !seekBar.pressed
                    value: osd.player.position
                }

                property real lastSent: -1
                // Durante el arrastre: como mucho un seek cada 100 ms.
                Timer {
                    interval: 100
                    repeat: true
                    running: seekBar.pressed
                    onTriggered: {
                        if (Math.abs(seekBar.value - seekBar.lastSent) >= 0.05) {
                            seekBar.lastSent = seekBar.value;
                            osd.player.seek(seekBar.value);
                        }
                    }
                }
                onPressedChanged: {
                    osd.poke();
                    if (!pressed) {
                        osd.player.seek(value);
                        lastSent = -1;
                    }
                }
            }

            // Volumen: dato secundario (fgMuted); la rueda sube o baja de 5 en 5.
            RowLayout {
                spacing: 8

                // Clic: silencio. En silencio, icono tachado y botón activo.
                OsdButton {
                    icon: osd.player.muted || osd.player.volume === 0 ? "volume-x"
                        : (osd.player.volume < 50 ? "volume-1" : "volume-2")
                    active: osd.player.muted
                    tip: osd.tip(osd.player.muted ? qsTr("Quitar silencio") : qsTr("Silenciar"), "toggle-mute")
                    activeColor: Theme.tertiary
                    onClicked: { osd.player.toggleMute(); osd.poke(); }
                }
                OsdSlider {
                    id: volumeBar
                    Layout.preferredWidth: 96
                    fill: Theme.fgMuted
                    opacity: osd.player.muted ? 0.35 : 1
                    from: 0
                    to: 100
                    stepSize: 1
                    Binding on value {
                        when: !volumeBar.pressed
                        value: osd.player.volume
                    }
                    onMoved: { osd.player.setVolume(Math.round(value)); osd.poke(); }
                }
                Label {
                    Layout.preferredWidth: 24
                    horizontalAlignment: Text.AlignRight
                    text: osd.player.volume
                    color: Theme.fgMuted
                    opacity: osd.player.muted ? 0.35 : 1
                    font.pixelSize: Theme.fontSmall + 1
                }

                WheelHandler {
                    onWheel: event => {
                        const step = event.angleDelta.y > 0 ? 5 : -5;
                        osd.player.setVolume(Math.max(0, Math.min(100, osd.player.volume + step)));
                        osd.poke();
                    }
                }
            }

            RowLayout {
                spacing: 0

                OsdButton {
                    icon: "list-video"
                    tip: osd.tip(qsTr("Lista de la carpeta"), "toggle-playlist")
                    active: osd.playlistOpen
                    onClicked: { osd.playlistRequested(); osd.poke(); }
                }
                OsdButton {
                    icon: "captions"
                    tip: osd.tip(qsTr("Pistas"), "show-tracks")
                    active: osd.tracksOpen
                    onClicked: osd.openTracks()
                }
                OsdButton {
                    icon: osd.fullscreen ? "minimize" : "maximize"
                    tip: osd.tip(osd.fullscreen ? qsTr("Salir de pantalla completa") : qsTr("Pantalla completa"), "toggle-fullscreen")
                    onClicked: { osd.fullscreenRequested(); osd.poke(); }
                }
            }
        }
    }
}
