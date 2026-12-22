// Controles sobre el video: QML puro, sin lógica de negocio. Lee las
// propiedades del PlayerController y llama a sus invocables.
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: osd

    required property var player
    /// Se pide abrir la playlist (lo atiende la ventana).
    signal playlistRequested()
    /// Visible mientras el ratón se mueve o un control está en uso.
    property bool shown: true
    readonly property bool busy: seekBar.pressed || volumeBar.pressed || trackMenu.visible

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

    TrackMenu {
        id: trackMenu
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
        height: 64
        opacity: osd.shown ? 1 : 0
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: 200 } }
        gradient: Gradient {
            GradientStop { position: 0; color: "#00000000" }
            GradientStop { position: 1; color: "#cc000000" }
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 16
            anchors.rightMargin: 16
            spacing: 12

            ToolButton {
                text: osd.player.paused ? "▶" : "⏸"
                font.pixelSize: 20
                onClicked: { osd.player.playPause(); osd.poke(); }
            }

            Label {
                color: "white"
                font.features: { "tnum": 1 }
                text: osd.formatTime(seekBar.pressed ? seekBar.value : osd.player.position)
                      + " / " + osd.formatTime(osd.player.duration)
            }

            Slider {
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

            ToolButton {
                text: qsTr("Lista")
                onClicked: osd.playlistRequested()
            }

            ToolButton {
                id: tracksButton
                text: qsTr("Pistas")
                onClicked: { trackMenu.popup(tracksButton, 0, -trackMenu.implicitHeight); osd.poke(); }
            }

            Label {
                color: "white"
                text: "🔊"
            }

            Slider {
                id: volumeBar
                Layout.preferredWidth: 110
                from: 0
                to: 100
                stepSize: 1
                Binding on value {
                    when: !volumeBar.pressed
                    value: osd.player.volume
                }
                onMoved: { osd.player.setVolume(Math.round(value)); osd.poke(); }
            }
        }
    }
}
