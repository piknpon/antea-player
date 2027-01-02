// Panel central de pistas (anatomía de TimeoutPanel): sección AUDIO y sección
// SUBTÍTULOS, con teclado completo. QML puro: elige con player.selectTrack.
import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Layouts
import org.antea.player

C.Popup {
    id: panel

    required property var player

    /// 0 audio · 1 subtítulos.
    property int section: 0
    /// Fila con el cursor dentro de la sección. En subtítulos: 0 «Desactivados»,
    /// 1…n pistas, n+1 «Cargar subtítulo…».
    property int cur: 0

    readonly property int audioCount: audioRepeater.count
    readonly property int subRows: subRepeater.count + 2

    parent: C.Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(Theme.panelWidth, parent ? parent.width - 120 : Theme.panelWidth)
    modal: true
    focus: true
    padding: Theme.panelPad
    closePolicy: C.Popup.CloseOnEscape | C.Popup.CloseOnPressOutside

    C.Overlay.modal: Rectangle { color: Theme.veil }
    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.fade } }
    exit: Transition { NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.fade } }
    background: Rectangle {
        color: Theme.bg
        border.width: Theme.border
        border.color: Theme.primary
    }

    // El cursor empieza en la pista en uso (como el cajón LISTA).
    onAboutToShow: {
        section = audioCount > 0 ? 0 : 1;
        cur = 0;
        const rep = section === 0 ? audioRepeater : subRepeater;
        for (let i = 0; i < rep.count; i++) {
            if (rep.itemAt(i).current) {
                cur = section === 0 ? i : i + 1;
                break;
            }
        }
    }
    onOpened: body.forceActiveFocus()

    TrackListModel {
        id: audioTracks
        kindFilter: 1
    }

    TrackListModel {
        id: subTracks
        kindFilter: 2
    }

    FilePicker {
        id: subtitleDialog
        player: panel.player
        title: qsTr("Cargar subtítulo")
        nameFilters: [qsTr("Subtítulos (*.srt *.ass *.ssa *.vtt *.sub)"), qsTr("Todos (*)")]
        onAccepted: panel.player.loadSubtitle(selectedFile)
    }

    /// «spa · Castellano · opus»; sin idioma ni título, «Pista 2 · opus».
    function trackLabel(id, lang, title, codec, external) {
        const parts = [lang, title, codec].filter(part => part.length > 0);
        if (lang.length === 0 && title.length === 0)
            parts.unshift(qsTr("Pista %1").arg(id));
        const text = parts.join(" · ");
        return external ? qsTr("%1 (externo)").arg(text) : text;
    }

    function loadSubtitle() {
        close();
        subtitleDialog.show();
    }

    function activate() {
        if (section === 0) {
            const item = audioRepeater.itemAt(cur);
            if (item)
                player.selectTrack(1, item.trackId);
        } else if (cur === 0) {
            player.selectTrack(2, -1);
        } else if (cur === subRows - 1) {
            loadSubtitle();
        } else {
            const item = subRepeater.itemAt(cur - 1);
            if (item)
                player.selectTrack(2, item.trackId);
        }
    }

    contentItem: ColumnLayout {
        id: body
        spacing: 16
        focus: true

        Keys.onPressed: event => {
            const k = event.key, t = event.text;
            const rows = panel.section === 0 ? panel.audioCount : panel.subRows;
            event.accepted = true;
            if (k === Qt.Key_Down || t === "j")
                panel.cur = Math.min(rows - 1, panel.cur + 1);
            else if (k === Qt.Key_Up || t === "k")
                panel.cur = Math.max(0, panel.cur - 1);
            else if (k === Qt.Key_Tab || k === Qt.Key_Backtab) {
                if (panel.audioCount > 0)
                    panel.section = 1 - panel.section;
                panel.cur = 0;
            } else if (k === Qt.Key_Return || k === Qt.Key_Enter)
                panel.activate();
            else if (t === "o")
                panel.loadSubtitle();
            else if (t === "q")
                panel.close();
            else
                event.accepted = false;
        }

        // Cabecera
        RowLayout {
            spacing: 12

            Icon {
                name: "captions"
                size: 20
                color: Theme.primary
            }
            Label {
                text: qsTr("PISTAS")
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

        // Audio
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 0

            Label {
                Layout.bottomMargin: 6
                text: qsTr("AUDIO")
                color: panel.section === 0 ? Theme.primary : Theme.fgMuted
                font.pixelSize: Theme.fontSmall
                font.letterSpacing: Theme.spacingLabel
            }

            Repeater {
                id: audioRepeater
                model: audioTracks
                delegate: ListRow {
                    required property int index
                    required property int trackId
                    required property string lang
                    required property string title
                    required property string codec
                    required property bool external
                    required property bool selected

                    Layout.fillWidth: true
                    text: panel.trackLabel(trackId, lang, title, codec, external)
                    current: selected
                    highlighted: panel.section === 0 && panel.cur === index
                    onActivated: {
                        panel.section = 0;
                        panel.cur = index;
                        panel.player.selectTrack(1, trackId);
                    }
                }
            }

            Label {
                visible: audioRepeater.count === 0
                text: qsTr("Sin pistas de audio")
                color: Theme.fgMuted
                font.pixelSize: Theme.fontRow
            }
        }

        // Subtítulos
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 0

            Label {
                Layout.bottomMargin: 6
                text: qsTr("SUBTÍTULOS")
                color: panel.section === 1 ? Theme.primary : Theme.fgMuted
                font.pixelSize: Theme.fontSmall
                font.letterSpacing: Theme.spacingLabel
            }

            ListRow {
                Layout.fillWidth: true
                text: qsTr("Desactivados")
                current: subTracks.selectedId === -1
                highlighted: panel.section === 1 && panel.cur === 0
                onActivated: {
                    panel.section = 1;
                    panel.cur = 0;
                    panel.player.selectTrack(2, -1);
                }
            }

            Repeater {
                id: subRepeater
                model: subTracks
                delegate: ListRow {
                    required property int index
                    required property int trackId
                    required property string lang
                    required property string title
                    required property string codec
                    required property bool external
                    required property bool selected

                    Layout.fillWidth: true
                    text: panel.trackLabel(trackId, lang, title, codec, external)
                    current: selected
                    highlighted: panel.section === 1 && panel.cur === index + 1
                    onActivated: {
                        panel.section = 1;
                        panel.cur = index + 1;
                        panel.player.selectTrack(2, trackId);
                    }
                }
            }

            ListRow {
                Layout.fillWidth: true
                icon: "folder"
                text: qsTr("Cargar subtítulo…")
                highlighted: panel.section === 1 && panel.cur === panel.subRows - 1
                onActivated: panel.loadSubtitle()
            }
        }

        Label {
            Layout.alignment: Qt.AlignHCenter
            text: (panel.audioCount > 0 ? qsTr("j k mover · tab sección · ") : qsTr("j k mover · "))
                  + qsTr("enter elegir · o cargar subtítulo · q esc cerrar")
            color: Theme.fgMuted
            font.pixelSize: Theme.fontSmall + 1
        }
    }
}
