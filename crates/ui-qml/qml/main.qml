import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import QtQuick.Window
import org.antea.player

Window {
    id: root
    width: 1280
    height: 720
    visible: true
    color: Theme.videoBg
    title: player.title.length > 0 ? player.title + " — antea-player" : "antea-player"

    readonly property bool fullscreen: visibility === Window.FullScreen
    /// Con un panel abierto solo valen sus teclas (DESIGN §8).
    readonly property bool overlayOpen: playlistDrawer.opened || osd.tracksOpen || help.opened || root.urlPanelOpen

    /// acción → teclas legibles, construido desde KeymapModel (config.toml).
    property var keyMap: ({})

    function keyLabel(sequence) {
        // Mayúscula = versión ampliada (§8): `Shift+R` se muestra «R».
        const upper = /^Shift\+([A-Z])$/.exec(sequence);
        if (upper)
            return upper[1];
        const names = {
            "Space": qsTr("espacio"), "Left": "←", "Right": "→", "Up": "↑", "Down": "↓",
            "Tab": "tab", "Esc": "esc", "Return": "enter", "Enter": "enter",
            "Backspace": qsTr("retroceso"), "PgUp": qsTr("re pág"), "PgDown": qsTr("av pág")
        };
        return sequence.split("+").map(part => names[part] ?? part.toLowerCase()).join("+");
    }

    function rebuildKeyMap() {
        const map = {};
        for (let i = 0; i < shortcuts.count; i++) {
            const shortcut = shortcuts.objectAt(i);
            if (!shortcut)
                continue;
            (map[shortcut.actionName] = map[shortcut.actionName] || []).push(keyLabel(shortcut.keySequence));
        }
        // Primero las letras (vim), después flechas y teclas con nombre.
        const rank = key => /^[a-z0-9]$/.test(key) ? 0 : 1;
        for (const action in map)
            map[action].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
        keyMap = map;
    }

    /// Motivos de error habituales de mpv (en inglés) en el idioma de la interfaz.
    function errorReason(message) {
        const known = {
            "unrecognized file format": qsTr("formato no reconocido"),
            "loading failed": qsTr("no se pudo abrir el archivo"),
            "nothing to play": qsTr("no contiene audio ni video"),
            "audio output initialization failed": qsTr("no se pudo iniciar la salida de audio"),
            "video output initialization failed": qsTr("no se pudo iniciar la salida de video")
        };
        return known[message] ?? message;
    }

    /// Motivos habituales de yt-dlp (en inglés, sin su prefijo) en el idioma
    /// de la interfaz; se reconocen por una frase característica del mensaje.
    function resolveReason(message) {
        const known = [
            ["Unsupported URL", qsTr("sitio no admitido")],
            ["Private video", qsTr("video privado")],
            ["Video unavailable", qsTr("video no disponible")],
            ["This video is unavailable", qsTr("video no disponible")],
            // Los de red primero: «Unable to download …» también los acompaña.
            ["Network is unreachable", qsTr("sin conexión")],
            ["Temporary failure in name resolution", qsTr("sin conexión")],
            ["Unable to download webpage", qsTr("no se pudo descargar la página")],
            ["Sign in to confirm", qsTr("requiere iniciar sesión")],
            ["is not a valid URL", qsTr("URL no válida")]
        ];
        for (const [prefix, text] of known) {
            if (message.includes(prefix))
                return text;
        }
        return message;
    }

    /// Teclas de una acción para las pistas («ctrl+u»), o `fallback`.
    function keyFor(action, fallback) {
        const keys = keyMap[action] || [];
        return keys.length > 0 ? keys[0] : fallback;
    }

    /// Texto de tooltip: «Acción  tecla».
    function tip(label, action) {
        const keys = (keyMap[action] || []).join("  ");
        return keys.length > 0 ? label + "   " + keys : label;
    }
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
        case "toggle-mute": player.toggleMute(); break;
        case "next-track-video": player.cycleTrack(0); break;
        case "next-track-audio": player.cycleTrack(1); break;
        case "next-track-sub": player.cycleTrack(2); break;
        case "toggle-fullscreen": toggleFullscreen(); break;
        case "next-item": player.next(); break;
        case "prev-item": player.prev(); break;
        case "toggle-playlist": playlistDrawer.opened ? playlistDrawer.close() : playlistDrawer.openList(); break;
        case "save-playlist": playlistDrawer.openSave(); break;
        case "toggle-library": playlistDrawer.toggleLibrary(); break;
        case "show-tracks": osd.openTracks(); break;
        case "open-url": root.openUrlPanel(); break;
        case "quit": root.close(); break;
        default: console.warn("acción desconocida:", action);
        }
        osd.poke();
    }

    /// Acción que ya avisó de que la lista sin guardar se perdería (§8: la
    /// misma acción otra vez antes de 3 s confirma).
    property string guardArmed: ""

    /// Varias URLs en un texto, una por línea (los saltos de línea de un nombre van codificados).
    function lines(urls) {
        return Array.from(urls, url => url.toString()).join("\n");
    }

    /// `true` si `key` puede reemplazar la lista ya; si hay cambios sin
    /// guardar y es la primera vez, avisa con `hint` y devuelve `false`.
    function guardUnsaved(key, hint) {
        if (!playlistDrawer.unsaved || guardArmed === key) {
            guardArmed = "";
            guardNotice.visible = false;
            return true;
        }
        guardArmed = key;
        guardNotice.hint = hint;
        guardNotice.visible = true;
        guardTimer.restart();
        return false;
    }

    Timer {
        id: guardTimer
        interval: 3000
        onTriggered: {
            root.guardArmed = "";
            guardNotice.visible = false;
        }
    }

    property alias controller: player

    PlayerController {
        id: player
    }

    // Que el salvapantallas no salte reproduciendo (en pausa, sí).
    IdleInhibitor {
        window: root
        active: player.status === 2
    }

    // Atajos de config.toml; se regeneran al recargarse la configuración.
    KeymapModel {
        id: keymap
    }

    Instantiator {
        id: shortcuts
        model: keymap
        onObjectAdded: root.rebuildKeyMap()
        onObjectRemoved: Qt.callLater(root.rebuildKeyMap)
        delegate: Shortcut {
            required property string keySequence
            required property string actionName
            sequences: [keySequence]
            enabled: !root.overlayOpen
            context: Qt.ApplicationShortcut
            onActivated: root.perform(actionName)
        }
    }

    Shortcut {
        sequence: "Esc"
        enabled: root.fullscreen && !root.overlayOpen && !errorNotice.visible
        onActivated: root.visibility = Window.Windowed
    }

    Shortcut {
        sequences: ["?", "F1"]
        enabled: !root.overlayOpen
        onActivated: help.open()
    }

    Shortcut {
        sequences: [StandardKey.Open]
        // En el cajón sí vale (lo lista su pie); sobre los paneles, no.
        enabled: !help.opened && !osd.tracksOpen && !root.urlPanelOpen && playlistDrawer.prompt === ""
        onActivated: {
            if (root.guardUnsaved("open-file", qsTr("pulsa ctrl+o otra vez para abrir otro archivo")))
                openDialog.show();
        }
    }

    FilePicker {
        id: openDialog
        player: player
        title: qsTr("Abrir video")
        fileMode: FileDialog.OpenFiles
        nameFilters: [
            qsTr("Videos (*.mkv *.mp4 *.webm *.avi *.mov *.m4v *.ts *.m2ts *.mpg *.mpeg *.wmv *.flv *.ogv)"),
            qsTr("Todos (*)")
        ]
        onAccepted: player.open(root.lines(selectedFiles))
    }

    MpvVideoItem {
        id: video
        anchors.fill: parent
    }

    // Estado vacío: sin archivo abierto.
    Column {
        visible: player.status === 0 && player.title.length === 0
        anchors.centerIn: parent
        spacing: 8

        Icon {
            anchors.horizontalCenter: parent.horizontalCenter
            name: "film"
            size: 34
            color: Theme.outline
        }
        Label {
            anchors.horizontalCenter: parent.horizontalCenter
            text: qsTr("Sin video")
            font.pixelSize: 16
        }
        Label {
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(implicitWidth, root.width - 2 * Theme.margin)
            elide: Text.ElideRight
            text: qsTr("arrastra un archivo o una URL · ctrl+o archivo · %1 URL · ? atajos · %2 salir")
                .arg(root.keyFor("open-url", "ctrl+u"))
                .arg(root.keyFor("quit", "q"))
            color: Theme.fgMuted
        }
    }

    DropArea {
        id: dropArea
        anchors.fill: parent
        keys: ["text/uri-list", "text/plain"]

        function webUrl(drag) {
            const text = drag.hasText ? drag.text.trim() : "";
            return /^https?:\/\/\S+$/i.test(text) ? text : "";
        }

        // El velo solo aparece si soltar va a abrir algo.
        onEntered: drag => {
            if (!(drag.hasUrls && drag.urls.length > 0) && webUrl(drag).length === 0)
                drag.accepted = false;
        }
        onDropped: drop => {
            const opens = (drop.hasUrls && drop.urls.length > 0) || webUrl(drop).length > 0;
            if (opens && !root.guardUnsaved("drop", qsTr("suelta otra vez para reemplazarla"))) {
                drop.accept();
                return;
            }
            if (drop.hasUrls && drop.urls.length > 0) {
                player.open(root.lines(drop.urls));
                drop.accept();
            } else if (webUrl(drop).length > 0) {
                player.openUrl(webUrl(drop));
                drop.accept();
            }
        }
    }

    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton
        // Cursor oculto en pantalla completa cuando el OSD está escondido.
        cursorShape: root.fullscreen && !osd.shown && !root.overlayOpen ? Qt.BlankCursor : Qt.ArrowCursor
        onPositionChanged: osd.poke()
        onClicked: osd.poke()
        onDoubleClicked: root.toggleFullscreen()
    }

    Osd {
        id: osd
        anchors.fill: parent
        player: player
        itemCount: playlistDrawer.count
        playlistOpen: playlistDrawer.opened
        fullscreen: root.fullscreen
        failed: errorNotice.visible
        tip: root.tip
        onPlaylistRequested: playlistDrawer.opened ? playlistDrawer.close() : playlistDrawer.openList()
        onFullscreenRequested: root.toggleFullscreen()
    }

    PlaylistDrawer {
        id: playlistDrawer
        player: player
    }

    HelpPanel {
        id: help
        keyMap: root.keyMap
        seekStep: root.seekStep
    }

    // Se crea la primera vez que se abre (memoria en reposo, §10).
    Loader {
        id: urlPanelLoader
        active: false
        sourceComponent: UrlPanel {
            // Dentro del Component, `player` sería la propia propiedad del panel.
            player: root.controller
            unsaved: playlistDrawer.unsaved
            onClosed: osd.poke()
        }
    }
    readonly property bool urlPanelOpen: urlPanelLoader.item ? urlPanelLoader.item.opened : false

    function openUrlPanel() {
        urlPanelLoader.active = true;
        urlPanelLoader.item.open();
    }

    // Respuesta al arrastrar un archivo: velo y marco de acento.
    Rectangle {
        anchors.fill: parent
        visible: dropArea.containsDrag
        color: Theme.veil

        Rectangle {
            anchors.centerIn: parent
            width: dropLabel.implicitWidth + 2 * Theme.pad
            height: Theme.header
            color: Theme.bg
            border.width: Theme.border
            border.color: Theme.primary

            Label {
                id: dropLabel
                anchors.centerIn: parent
                text: qsTr("Suelta para reproducir")
                font.pixelSize: Theme.fontValue
            }
        }
    }

    // Avisos (anatomía de toast, §9) apilados arriba a la izquierda: franja
    // izquierda primary (normal) o error; el cursor encima los retiene.
    Column {
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.margins: Theme.gap
        spacing: Theme.gap

        // yt-dlp está resolviendo una URL: sin animación (§10); solo aparece si
        // la espera pasa de 400 ms, para no destellar.
        Rectangle {
            id: resolvingNotice
            visible: player.resolving.length > 0 && resolvingDelay.elapsed
            width: Math.min(resolvingRow.implicitWidth + 3 + 2 * 14, root.width - 2 * Theme.gap)
            height: 40
            color: Theme.bg
            border.width: 1
            border.color: Theme.outline

            Rectangle {
                width: 3
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                color: Theme.primary
            }

            RowLayout {
                id: resolvingRow
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: 17
                anchors.rightMargin: 14
                spacing: 10

                Label {
                    text: qsTr("RESOLVIENDO…")
                    color: Theme.tertiary
                    font.pixelSize: Theme.fontSmall
                    font.letterSpacing: Theme.spacingLabel
                }
                Label {
                    Layout.maximumWidth: 420
                    text: player.resolving.replace(/^https?:\/\//i, "")
                    elide: Text.ElideMiddle
                    font.pixelSize: Theme.fontRow
                    font.bold: true
                }
            }

            Timer {
                id: resolvingDelay
                property bool elapsed: false
                interval: 400
                onTriggered: elapsed = true
            }
        }

        // Confirmación (§8): abrir otra cosa descartaría la lista sin guardar.
        Rectangle {
            id: guardNotice
            property string hint

            visible: false
            width: Math.min(guardRow.implicitWidth + 3 + 2 * 14, root.width - 2 * Theme.gap)
            height: 40
            color: Theme.bg
            border.width: 1
            border.color: Theme.outline

            Rectangle {
                width: 3
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                color: Theme.tertiary
            }

            RowLayout {
                id: guardRow
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: 17
                anchors.rightMargin: 14
                spacing: 10

                Label {
                    text: qsTr("LISTA SIN GUARDAR")
                    color: Theme.tertiary
                    font.pixelSize: Theme.fontSmall
                    font.letterSpacing: Theme.spacingLabel
                }
                Label {
                    text: guardNotice.hint
                    elide: Text.ElideRight
                    font.pixelSize: Theme.fontRow
                }
            }
        }

        Rectangle {
            id: resumeNotice
            property real position: 0

            function show(seconds) {
                position = seconds;
                visible = true;
                resumeTimer.restart();
            }

            function startOver() {
                player.seek(0);
                visible = false;
            }

            visible: false
            width: Math.min(noticeRow.implicitWidth + 3 + 2 * 14, root.width - 2 * Theme.gap)
            height: 40
            color: Theme.bg
            border.width: 1
            border.color: Theme.outline

            Rectangle {
                width: 3
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                color: Theme.primary
            }

            RowLayout {
                id: noticeRow
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.rightMargin: 14
                anchors.leftMargin: 17
                spacing: 10

                Label {
                    text: qsTr("REANUDADO")
                    color: Theme.fgMuted
                    font.pixelSize: Theme.fontSmall
                    font.letterSpacing: Theme.spacingLabel
                }
                Label {
                    text: osd.formatTime(resumeNotice.position)
                    font.pixelSize: Theme.fontValue
                    font.bold: true
                }
                Rectangle {
                    Layout.preferredWidth: 1
                    Layout.preferredHeight: 16
                    color: Theme.outline
                }
                Rectangle {
                    Layout.preferredWidth: startOverRow.implicitWidth + 12
                    Layout.preferredHeight: 26
                    color: startOverMouse.containsMouse ? Theme.surface : "transparent"

                    RowLayout {
                        id: startOverRow
                        anchors.centerIn: parent
                        spacing: 6

                        Icon {
                            name: "rotate-ccw"
                            size: 14
                            color: Theme.primary
                        }
                        Label {
                            text: qsTr("R desde el inicio")
                            color: Theme.primary
                        }
                    }

                    MouseArea {
                        id: startOverMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: resumeNotice.startOver()
                    }
                }
            }

            HoverHandler {
                onHoveredChanged: hovered ? resumeTimer.stop() : resumeTimer.restart()
            }

            Timer {
                id: resumeTimer
                interval: 6000
                onTriggered: resumeNotice.visible = false
            }
        }

        // No se pudo reproducir o abrir algo: franja `error`, no caduca; un clic
        // o `Esc` lo descartan. `kind`: 0 reproducción, 1 URL, 2 falta yt-dlp,
        // 3 lista (ver `playbackFailed` en controller.rs).
        Rectangle {
            id: errorNotice
            property string file
            property string detail
            property int kind: 0
            readonly property var labels: [qsTr("NO SE PUDO REPRODUCIR"), qsTr("NO SE PUDO ABRIR LA URL"),
                qsTr("FALTA YT-DLP"), qsTr("NO SE PUDO ABRIR LA LISTA")]

            function show(fileName, message, failureKind) {
                kind = failureKind;
                file = failureKind === 1 || failureKind === 2 ? fileName.replace(/^https?:\/\//i, "") : fileName;
                if (failureKind === 0)
                    detail = root.errorReason(message);
                else if (failureKind === 1)
                    detail = root.resolveReason(message);
                else if (failureKind === 2)
                    detail = qsTr("instálalo o indica su ruta en [ytdl] path");
                else
                    detail = message;
                visible = true;
            }

            visible: false
            width: Math.min(errorRow.implicitWidth + 3 + 2 * 14, root.width - 2 * Theme.gap)
            height: 40
            color: Theme.bg
            border.width: 1
            border.color: Theme.error

            Rectangle {
                width: 3
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                color: Theme.error
            }

            RowLayout {
                id: errorRow
                anchors.verticalCenter: parent.verticalCenter
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: 17
                anchors.rightMargin: 14
                spacing: 10

                Label {
                    text: errorNotice.labels[errorNotice.kind] ?? errorNotice.labels[0]
                    color: Theme.error
                    font.pixelSize: Theme.fontSmall
                    font.letterSpacing: Theme.spacingLabel
                }
                Label {
                    Layout.maximumWidth: 420
                    text: errorNotice.file
                    elide: Text.ElideMiddle
                    font.pixelSize: Theme.fontRow
                    font.bold: true
                }
                Label {
                    Layout.maximumWidth: 360
                    visible: errorNotice.detail.length > 0
                    text: errorNotice.detail
                    elide: Text.ElideRight
                    color: Theme.fgMuted
                }
            }

            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: errorNotice.visible = false
            }
        }
    }

    Shortcut {
        sequence: "Esc"
        enabled: errorNotice.visible && !root.overlayOpen
        onActivated: errorNotice.visible = false
    }

    Shortcut {
        sequence: "Shift+R"
        enabled: resumeNotice.visible && !root.overlayOpen
        onActivated: resumeNotice.startOver()
    }

    // Cierre asíncrono: se guarda el resume (≤ 500 ms) sin congelar la ventana.
    property bool shutdownStarted: false
    property bool shutdownDone: false

    onClosing: close => {
        if (shutdownDone)
            return;
        close.accepted = false;
        if (!shutdownStarted) {
            shutdownStarted = true;
            player.requestShutdown();
        }
    }

    Connections {
        target: player
        function onResumed(position) {
            resumeNotice.show(position);
        }
        function onPlaybackFailed(file, message, kind) {
            // Una lista que no se pudo abrir desde el cajón se avisa en su pie.
            if (kind === 3 && playlistDrawer.opened)
                playlistDrawer.fail(message);
            else
                errorNotice.show(file, message, kind);
        }
        function onResolvingChanged() {
            resolvingDelay.elapsed = false;
            if (player.resolving.length > 0) {
                // Un intento nuevo retira el error anterior.
                errorNotice.visible = false;
                resolvingDelay.restart();
            } else {
                resolvingDelay.stop();
            }
        }
        function onShutdownFinished() {
            root.shutdownDone = true;
            root.close();
        }
    }
}
