// Diálogo de archivos que empieza en la carpeta de lo que se está viendo.

import QtQuick.Dialogs

FileDialog {
    id: picker

    required property var player

    function show() {
        const folder = player.folder();
        if (folder.toString().length > 0)
            picker.currentFolder = folder;
        picker.open();
    }
}
