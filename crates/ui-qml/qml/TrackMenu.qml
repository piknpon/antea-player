// Menús de pistas de audio y subtítulos (QML puro).
import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import org.antea.player

Menu {
    id: menu

    required property var player

    TrackListModel {
        id: audioTracks
        kindFilter: 1
    }

    TrackListModel {
        id: subTracks
        kindFilter: 2
    }

    Menu {
        id: audioMenu
        title: qsTr("Audio")
        enabled: audioRepeater.count > 0

        Instantiator {
            id: audioRepeater
            model: audioTracks
            delegate: MenuItem {
                required property int trackId
                required property string label
                required property bool selected
                text: label
                checkable: true
                checked: selected
                onTriggered: menu.player.selectTrack(1, trackId)
            }
            onObjectAdded: (index, object) => audioMenu.insertItem(index, object)
            onObjectRemoved: (index, object) => audioMenu.removeItem(object)
        }
    }

    Menu {
        id: subMenu
        title: qsTr("Subtítulos")

        MenuItem {
            text: qsTr("Desactivados")
            onTriggered: menu.player.selectTrack(2, -1)
        }

        Instantiator {
            model: subTracks
            delegate: MenuItem {
                required property int trackId
                required property string label
                required property bool selected
                text: label
                checkable: true
                checked: selected
                onTriggered: menu.player.selectTrack(2, trackId)
            }
            // Detrás de "Desactivados".
            onObjectAdded: (index, object) => subMenu.insertItem(index + 1, object)
            onObjectRemoved: (index, object) => subMenu.removeItem(object)
        }

        MenuSeparator {}

        MenuItem {
            text: qsTr("Cargar subtítulo…")
            onTriggered: subtitleDialog.open()
        }
    }

    FileDialog {
        id: subtitleDialog
        title: qsTr("Cargar subtítulo")
        nameFilters: [qsTr("Subtítulos (*.srt *.ass *.ssa *.vtt *.sub)"), qsTr("Todos (*)")]
        onAccepted: menu.player.loadSubtitle(selectedFile)
    }
}
