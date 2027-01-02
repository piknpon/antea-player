// Cajón de la lista (anatomía de ThemeWindow: cabecera, pestañas, lista y pie
// con las teclas). Dos vistas: LISTA (la de reproducción, editable) y
// BIBLIOTECA (playlists .m3u8 guardadas). La línea A del pie alterna teclas,
// aviso, prompt (campo de texto) y confirmación; la B lleva las teclas de
// edición (§3). No cuesta nada hasta abrirse: el contenido solo se crea con
// el cajón visible y cada fila pide su miniatura al mostrarse.
import QtQuick
import QtQuick.Controls.Basic as C
import QtQuick.Dialogs
import QtQuick.Layouts
import org.antea.player

C.Drawer {
    id: drawer

    edge: Qt.RightEdge
    width: Math.min(600, parent ? parent.width - 120 : 600)
    height: parent ? parent.height : 0
    // Basic fija cada lado según `edge`: hay que dar los cuatro.
    leftPadding: Theme.gap + Theme.border
    rightPadding: Theme.gap + Theme.border
    topPadding: Theme.gap + Theme.border
    bottomPadding: Theme.gap + Theme.border
    // `Esc` retrocede por capas (§8): lo gestiona el contenido.
    closePolicy: C.Popup.CloseOnPressOutside

    required property var player

    PlaylistModel {
        id: playlist
    }

    LibraryModel {
        id: library
        onDone: (action, name) => {
            const texts = [qsTr("Guardada como «%1»"), qsTr("Renombrada a «%1»"), qsTr("Borrada «%1»")];
            drawer.notify((texts[action] ?? "").arg(name), "success");
        }
        onFailed: message => drawer.notify(message, "error")
    }

    readonly property int count: playlist.count
    /// La lista actual tiene cambios sin guardar (main.qml pide confirmar antes de reemplazarla).
    readonly property bool unsaved: playlist.unsaved && playlist.count > 0
    /// 0 LISTA, 1 BIBLIOTECA.
    property int view: 0
    /// Fila con el cursor de teclado en cada vista.
    property int cur: 0
    property int libCur: 0
    /// "" | "add-url" | "save" | "rename".
    property string prompt: ""
    /// "" | "remove" | "delete" | "replace" | "discard" (la misma tecla otra vez, 3 s).
    property string confirm: ""
    property string confirmName: ""
    /// Aviso de la línea A del pie (4,5 s): "success" | "error" | "info".
    property string message: ""
    property string messageKind: "info"
    /// Mover el cursor a la fila nueva / a la actual cuando lleguen.
    property bool followNew: false
    property bool followCurrent: false
    property int lastCount: 0

    readonly property var originLabels: [qsTr("CARPETA"), qsTr("BIBLIOTECA"), qsTr("ARCHIVO"), "", qsTr("REMOTA"), qsTr("SELECCIÓN")]

    function libraryName(row) {
        return library.nameAt(row);
    }

    function focusBody() {
        if (content.item)
            content.item.forceActiveFocus();
    }

    function setView(v) {
        prompt = "";
        confirm = "";
        view = v;
        if (v === 1) {
            library.refresh();
            const inUse = playlist.originKind === 1 ? library.indexOf(playlist.originName) : -1;
            libCur = Math.max(0, inUse);
        }
        focusBody();
    }

    function openList() {
        if (!opened)
            open();
        setView(0);
    }

    function openSave() {
        openList();
        if (count > 0)
            startPrompt("save");
    }

    function toggleLibrary() {
        if (opened && view === 1) {
            close();
        } else {
            if (!opened)
                open();
            setView(1);
        }
    }

    function notify(text, kind) {
        message = text;
        messageKind = kind;
        messageTimer.restart();
    }

    /// Fallo al abrir una lista con el cajón abierto (lo llama main.qml).
    function fail(text) {
        notify(text, "error");
        followCurrent = false;
    }

    function startPrompt(kind) {
        confirm = "";
        prompt = kind;
        Qt.callLater(() => {
            const field = content.item ? content.item.promptField : null;
            if (!field)
                return;
            field.clear();
            if (kind === "save") {
                field.text = playlist.originKind === 1 || playlist.originKind === 2 ? playlist.originName : "";
            } else if (kind === "rename") {
                field.text = drawer.libraryName(drawer.libCur);
            } else if (kind === "add-url") {
                // El portapapeles solo si es una URL web (como UrlPanel).
                field.paste();
                if (!/^https?:\/\/\S+$/i.test(field.text.trim()))
                    field.clear();
            }
            field.forceActiveFocus();
            field.selectAll();
        });
    }

    function endPrompt() {
        prompt = "";
        confirm = "";
        focusBody();
    }

    function acceptPrompt(text) {
        const value = text.trim();
        if (value.length === 0)
            return;
        if (prompt === "add-url") {
            followNew = true;
            playlist.addUrl(value);
            endPrompt();
        } else if (prompt === "save") {
            const exists = library.indexOf(value) >= 0;
            const isCurrent = playlist.originKind === 1 && playlist.originName === value;
            if (exists && !isCurrent && !(confirm === "replace" && confirmName === value)) {
                askConfirm("replace", value);
                return;
            }
            library.save(value);
            endPrompt();
        } else if (prompt === "rename") {
            library.rename(libCur, value);
            endPrompt();
        }
    }

    function askConfirm(kind, name) {
        confirm = kind;
        confirmName = name;
        confirmTimer.restart();
    }

    function openLibraryRow() {
        if (library.count === 0)
            return;
        const name = libraryName(libCur);
        if (playlist.unsaved && playlist.count > 0 && !(confirm === "discard" && confirmName === name)) {
            askConfirm("discard", name);
            return;
        }
        confirm = "";
        followCurrent = true;
        library.open(libCur);
        setView(0);
    }

    function removeCurrentRow() {
        if (count === 0)
            return;
        if (cur === playlist.currentIndex && confirm !== "remove") {
            askConfirm("remove", "");
            return;
        }
        confirm = "";
        playlist.remove(cur);
    }

    function deleteLibraryRow() {
        if (library.count === 0)
            return;
        const name = libraryName(libCur);
        if (!(confirm === "delete" && confirmName === name)) {
            askConfirm("delete", name);
            return;
        }
        confirm = "";
        library.remove(libCur);
    }

    Timer {
        id: confirmTimer
        interval: 3000
        onTriggered: drawer.confirm = ""
    }

    Timer {
        id: messageTimer
        interval: 4500
        onTriggered: drawer.message = ""
    }

    Connections {
        target: playlist
        function onCountChanged() {
            // Los repetidos no se añaden: solo se sigue a la fila nueva si creció.
            const grew = playlist.count > drawer.lastCount;
            drawer.lastCount = playlist.count;
            if (drawer.followNew) {
                drawer.followNew = false;
                if (grew)
                    drawer.cur = playlist.count - 1;
            }
            drawer.cur = Math.max(0, Math.min(drawer.cur, playlist.count - 1));
        }
        function onCurrentIndexChanged() {
            if (drawer.followCurrent && playlist.currentIndex >= 0) {
                drawer.followCurrent = false;
                drawer.cur = playlist.currentIndex;
            }
        }
    }

    Connections {
        target: library
        function onCountChanged() {
            drawer.libCur = Math.max(0, Math.min(drawer.libCur, library.count - 1));
        }
    }

    // Se crea la primera vez que se pulsa `o`.
    Loader {
        id: addDialogLoader
        active: false
        sourceComponent: addDialogComponent
    }

    function openAddDialog() {
        addDialogLoader.active = true;
        addDialogLoader.item.show();
    }

    Component {
        id: addDialogComponent

        FilePicker {
            player: drawer.player
            title: qsTr("Añadir videos")
            fileMode: FileDialog.OpenFiles
            nameFilters: [
                qsTr("Videos (*.mkv *.mp4 *.webm *.avi *.mov *.m4v *.ts *.m2ts *.mpg *.mpeg *.wmv *.flv *.ogv)"),
                qsTr("Listas (*.m3u *.m3u8)"),
                qsTr("Todos (*)")
            ]
            onAccepted: {
                drawer.followNew = true;
                playlist.addFiles(selectedFiles.map(url => url.toString()).join("\n"));
                drawer.focusBody();
            }
            onRejected: drawer.focusBody()
        }
    }

    onOpened: {
        cur = Math.max(0, playlist.currentIndex);
        library.refresh();
        focusBody();
    }
    onClosed: {
        prompt = "";
        confirm = "";
        message = "";
        followNew = false;
        followCurrent = false;
    }

    C.Overlay.modal: Rectangle { color: Theme.veil }
    enter: Transition { NumberAnimation { property: "position"; to: 1; duration: Theme.fade } }
    exit: Transition { NumberAnimation { property: "position"; to: 0; duration: Theme.fade } }

    background: Item {
        Rectangle {
            anchors.fill: parent
            anchors.margins: Theme.gap
            color: Theme.bg
            border.width: Theme.border
            border.color: Theme.primary
        }
    }

    contentItem: Loader {
        id: content
        active: drawer.position > 0
        sourceComponent: ColumnLayout {
            id: body
            property alias promptField: promptField
            spacing: 0
            focus: true

            Keys.onPressed: event => {
                // Con un campo activo, nada se escapa a la lista (§3).
                if (drawer.prompt !== "") {
                    event.accepted = true;
                    return;
                }
                const k = event.key, t = event.text;
                const ctrl = (event.modifiers & Qt.ControlModifier) !== 0;
                const pending = drawer.confirm;
                event.accepted = true;
                // Confirmación pendiente: Esc la cancela; las teclas que confirman siguen abajo.
                if (pending !== "" && k === Qt.Key_Escape) {
                    drawer.confirm = "";
                    return;
                }
                if (k === Qt.Key_Escape || t === "q") {
                    drawer.close();
                } else if (k === Qt.Key_Tab || k === Qt.Key_Backtab || t === "b") {
                    drawer.setView(drawer.view === 0 ? 1 : 0);
                } else if (ctrl && k === Qt.Key_S) {
                    if (playlist.count > 0)
                        drawer.startPrompt("save");
                } else if (drawer.view === 0) {
                    if (k === Qt.Key_Down || t === "j")
                        drawer.cur = Math.min(playlist.count - 1, drawer.cur + 1);
                    else if (k === Qt.Key_Up || t === "k")
                        drawer.cur = Math.max(0, drawer.cur - 1);
                    else if (t === "g")
                        drawer.cur = 0;
                    else if (t === "G")
                        drawer.cur = Math.max(0, playlist.count - 1);
                    else if (k === Qt.Key_Return || k === Qt.Key_Enter)
                        playlist.jump(drawer.cur);
                    else if (t === "J" && drawer.cur < playlist.count - 1) {
                        playlist.moveRow(drawer.cur, drawer.cur + 1);
                        drawer.cur += 1;
                    } else if (t === "K" && drawer.cur > 0) {
                        playlist.moveRow(drawer.cur, drawer.cur - 1);
                        drawer.cur -= 1;
                    } else if (t === "d" || k === Qt.Key_Delete)
                        drawer.removeCurrentRow();
                    else if (t === "a")
                        drawer.startPrompt("add-url");
                    else if (t === "o")
                        drawer.openAddDialog();
                    else
                        event.accepted = false;
                } else {
                    if (k === Qt.Key_Down || t === "j")
                        drawer.libCur = Math.min(library.count - 1, drawer.libCur + 1);
                    else if (k === Qt.Key_Up || t === "k")
                        drawer.libCur = Math.max(0, drawer.libCur - 1);
                    else if (t === "g")
                        drawer.libCur = 0;
                    else if (t === "G")
                        drawer.libCur = Math.max(0, library.count - 1);
                    else if (k === Qt.Key_Return || k === Qt.Key_Enter)
                        drawer.openLibraryRow();
                    else if (t === "r" && library.count > 0)
                        drawer.startPrompt("rename");
                    else if (t === "x")
                        drawer.deleteLibraryRow();
                    else
                        event.accepted = false;
                }
                // Cualquier otra tecla deja sin efecto la confirmación que estaba pendiente.
                if (pending !== "" && drawer.confirm === pending)
                    drawer.confirm = "";
            }

            // Cabecera
            RowLayout {
                id: header
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.header
                Layout.leftMargin: Theme.margin
                Layout.rightMargin: Theme.margin
                spacing: 14
                readonly property bool showOrigin: drawer.view === 0 && playlist.count > 0

                Icon {
                    name: drawer.view === 0 ? "list-video" : "library"
                    size: 20
                    color: Theme.primary
                }
                Label {
                    text: drawer.view === 0 ? qsTr("LISTA") : qsTr("BIBLIOTECA")
                    color: Theme.primary
                    font.pixelSize: Theme.fontTitle
                    font.letterSpacing: Theme.spacingTitle
                    font.bold: true
                }
                Rectangle {
                    visible: header.showOrigin
                    Layout.preferredWidth: 1
                    Layout.preferredHeight: 22
                    color: Theme.outline
                }
                Label {
                    visible: header.showOrigin && text.length > 0
                    text: drawer.originLabels[playlist.originKind] ?? ""
                    color: Theme.fgMuted
                    font.pixelSize: Theme.fontSmall
                    font.letterSpacing: Theme.spacingLabel
                }
                Label {
                    Layout.fillWidth: true
                    visible: header.showOrigin
                    text: playlist.originName.length > 0 ? playlist.originName
                        : playlist.originKind === 5 ? qsTr("Varias carpetas") : qsTr("Sin título")
                    color: playlist.originName.length > 0 ? Theme.fg : Theme.fgMuted
                    elide: playlist.originKind === 4 ? Text.ElideMiddle : Text.ElideRight
                    font.pixelSize: Theme.fontValue
                }
                Item {
                    Layout.fillWidth: true
                    visible: !header.showOrigin
                }
                Rectangle {
                    visible: header.showOrigin && playlist.unsaved
                    Layout.preferredWidth: pill.implicitWidth + 24
                    Layout.preferredHeight: 28
                    color: "transparent"
                    border.width: 2
                    border.color: Theme.tertiary

                    Label {
                        id: pill
                        anchors.centerIn: parent
                        text: qsTr("SIN GUARDAR")
                        color: Theme.tertiary
                        font.pixelSize: Theme.fontSmall + 1
                        font.letterSpacing: Theme.spacingLabel
                    }
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: drawer.startPrompt("save")
                    }
                }
                Label {
                    visible: header.showOrigin
                    text: playlist.currentIndex >= 0
                          ? (playlist.currentIndex + 1) + " / " + playlist.count
                          : qsTr("%n entradas", "", playlist.count)
                    color: Theme.fgMuted
                    font.pixelSize: Theme.fontSmall + 1
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: Theme.outline
            }

            // Pestañas
            RowLayout {
                Layout.fillWidth: true
                Layout.preferredHeight: 48
                Layout.leftMargin: Theme.margin
                Layout.rightMargin: Theme.margin
                spacing: 8

                OptionChip {
                    text: qsTr("LISTA") + (playlist.count > 0 ? "  " + playlist.count : "")
                    active: drawer.view === 0
                    onClicked: drawer.setView(0)
                }
                OptionChip {
                    text: qsTr("BIBLIOTECA") + (library.count > 0 ? "  " + library.count : "")
                    active: drawer.view === 1
                    onClicked: drawer.setView(1)
                }
                Item { Layout.fillWidth: true }
            }

            // LISTA
            ListView {
                id: list
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: drawer.view === 0 && playlist.count > 0
                clip: true
                model: playlist
                currentIndex: drawer.cur
                cacheBuffer: 0
                boundsBehavior: Flickable.StopAtBounds
                highlightFollowsCurrentItem: false
                onCurrentIndexChanged: positionViewAtIndex(currentIndex, ListView.Contain)
                Component.onCompleted: positionViewAtIndex(drawer.cur, ListView.Center)

                delegate: ListRow {
                    id: row
                    required property int index
                    required property string title
                    required property string path
                    required property string preview
                    required property bool remote
                    required property string durationText

                    width: ListView.view.width
                    implicitHeight: Theme.rowThumb
                    text: title.length > 0 ? title : path.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "")
                    elideMode: remote && title.length === 0 ? Text.ElideMiddle : Text.ElideRight
                    detail: durationText
                    highlighted: drawer.cur === index
                    current: playlist.currentIndex === index
                    badge: qsTr("ACTUAL")
                    onActivated: drawer.cur = index
                    onDoubleActivated: playlist.jump(index)
                    // Miniaturas solo de archivos locales (lazy loading, §3).
                    Component.onCompleted: if (!remote) playlist.requestPreview(index)

                    leading: Rectangle {
                        implicitWidth: 72
                        implicitHeight: 40
                        color: Theme.surfaceHigh
                        border.width: 1
                        border.color: Theme.outline

                        Icon {
                            anchors.centerIn: parent
                            visible: row.remote || thumb.status !== Image.Ready
                            name: row.remote ? "link" : "film"
                            size: 18
                            color: row.remote ? (row.highlighted ? Theme.fg : Theme.fgMuted) : Theme.outline
                        }

                        Image {
                            id: thumb
                            anchors.fill: parent
                            anchors.margins: 1
                            source: row.remote ? "" : row.preview
                            fillMode: Image.PreserveAspectCrop
                            asynchronous: true
                            // Las miniaturas viven en disco (caché con tope): sin copia en RAM.
                            cache: false
                            sourceSize.width: 144
                            opacity: status === Image.Ready ? 1 : 0
                            Behavior on opacity { NumberAnimation { duration: Theme.fade } }
                        }
                    }
                }
            }

            // LISTA vacía
            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: drawer.view === 0 && playlist.count === 0

                Column {
                    anchors.centerIn: parent
                    spacing: 8

                    Label {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: qsTr("La lista está vacía")
                        font.pixelSize: 16
                    }
                    Label {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: qsTr("a añade una URL · o añade archivos")
                        color: Theme.fgMuted
                    }
                }
            }

            // BIBLIOTECA
            ListView {
                id: libraryList
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: drawer.view === 1 && library.count > 0
                clip: true
                model: library
                currentIndex: drawer.libCur
                boundsBehavior: Flickable.StopAtBounds
                highlightFollowsCurrentItem: false
                onCurrentIndexChanged: positionViewAtIndex(currentIndex, ListView.Contain)

                delegate: ListRow {
                    required property int index
                    required property string name

                    width: ListView.view.width
                    text: name
                    highlighted: drawer.libCur === index
                    current: playlist.originKind === 1 && playlist.originName === name
                    badge: qsTr("EN USO")
                    onActivated: drawer.libCur = index
                    onDoubleActivated: {
                        drawer.libCur = index;
                        drawer.openLibraryRow();
                    }
                }
            }

            // BIBLIOTECA vacía (solo tras leerla)
            Item {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: drawer.view === 1 && library.count === 0

                Column {
                    anchors.centerIn: parent
                    spacing: 8
                    visible: library.ready

                    Label {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: qsTr("Sin listas guardadas")
                        font.pixelSize: 16
                    }
                    Label {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: playlist.count > 0 ? qsTr("ctrl+s guarda la lista actual") : qsTr("añade videos en la lista y guárdala con ctrl+s")
                        color: Theme.fgMuted
                    }
                }
            }

            // Pie: línea A (teclas / aviso / prompt / confirmación) y línea B.
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: Theme.outline
            }
            Item {
                id: footer
                Layout.fillWidth: true
                Layout.preferredHeight: lineB.text.length > 0 ? 56 : Theme.footer
                Layout.leftMargin: Theme.margin
                Layout.rightMargin: Theme.margin

                readonly property string promptVerb: ({ "save": qsTr("guardar"), "add-url": qsTr("añadir"), "rename": qsTr("renombrar") })[drawer.prompt] ?? ""
                readonly property string navKeys: {
                    if (drawer.view === 0) {
                        if (playlist.count > 1)
                            return qsTr("j k mover · enter reproducir · tab b biblioteca · ctrl+o abrir · q esc cerrar");
                        if (playlist.count === 1)
                            return qsTr("enter reproducir · tab b biblioteca · ctrl+o abrir · q esc cerrar");
                        return qsTr("a añadir URL · o añadir archivos · ctrl+o abrir · tab b biblioteca · q esc cerrar");
                    }
                    if (library.count > 0)
                        return qsTr("j k mover · enter abrir · tab b lista · q esc cerrar");
                    return (playlist.count > 0 ? qsTr("ctrl+s guardar la lista actual · ") : "") + qsTr("tab b lista · q esc cerrar");
                }
                readonly property string editKeys: {
                    if (drawer.view === 0) {
                        if (playlist.count > 1)
                            return qsTr("J K reordenar · d quitar · a añadir URL · o añadir archivos · ctrl+s guardar");
                        if (playlist.count === 1)
                            return qsTr("d quitar · a añadir URL · o añadir archivos · ctrl+s guardar");
                        return "";
                    }
                    if (library.count > 0)
                        return qsTr("r renombrar · x borrar") + (playlist.count > 0 ? qsTr(" · ctrl+s guardar la lista actual") : "");
                    return "";
                }
                readonly property string confirmText: {
                    switch (drawer.confirm) {
                    case "remove": return qsTr("¿Quitar el video en reproducción? Pulsa d otra vez para confirmar.");
                    case "delete": return qsTr("¿Borrar la lista «%1»? Pulsa x otra vez para confirmar.").arg(drawer.confirmName);
                    case "replace": return qsTr("«%1» ya existe. Pulsa enter otra vez para reemplazarla.").arg(drawer.confirmName);
                    case "discard": return qsTr("La lista actual no está guardada. Pulsa enter o haz doble clic otra vez para abrir «%1».").arg(drawer.confirmName);
                    default: return "";
                    }
                }

                Column {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter

                    // Línea A
                    Item {
                        width: parent.width
                        height: 20

                        // Prompt: etiqueta `primary` + campo. En «reemplazar» se
                        // oculta sin dejar de ser visible: el campo conserva el
                        // foco y recibe el segundo enter (o esc para volver).
                        RowLayout {
                            anchors.fill: parent
                            visible: drawer.prompt !== ""
                            opacity: drawer.confirm === "replace" ? 0 : 1
                            spacing: 8

                            Label {
                                text: ({ "save": qsTr("guardar como"), "add-url": qsTr("añadir URL"), "rename": qsTr("renombrar") })[drawer.prompt] ?? ""
                                color: Theme.primary
                                font.pixelSize: Theme.fontRow
                            }
                            Label {
                                text: "›"
                                color: Theme.primary
                                font.pixelSize: Theme.fontRow
                            }
                            LineInput {
                                id: promptField
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                font.pixelSize: Theme.fontValue
                                placeholder: drawer.prompt === "add-url" ? qsTr("Pega o escribe una URL…") : ""
                                inputMethodHints: drawer.prompt === "add-url"
                                                  ? Qt.ImhUrlCharactersOnly | Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                                                  : Qt.ImhNone
                                onAccepted: drawer.acceptPrompt(text)
                                clearOnEscape: drawer.confirm !== "replace"
                                onCancelled: {
                                    if (drawer.confirm === "replace")
                                        drawer.confirm = "";
                                    else
                                        drawer.endPrompt();
                                }
                                onTextChanged: if (drawer.confirm === "replace" && text.trim() !== drawer.confirmName) drawer.confirm = ""
                            }
                        }

                        Label {
                            anchors.fill: parent
                            visible: drawer.prompt === "" || drawer.confirm === "replace"
                            verticalAlignment: Text.AlignVCenter
                            elide: Text.ElideRight
                            text: footer.confirmText.length > 0 ? footer.confirmText
                                  : (drawer.message.length > 0 ? drawer.message : footer.navKeys)
                            color: footer.confirmText.length > 0 ? Theme.tertiary
                                   : drawer.message.length === 0 ? Theme.fgMuted
                                   : drawer.messageKind === "success" ? Theme.success
                                   : drawer.messageKind === "error" ? Theme.error : Theme.fgMuted
                            font.pixelSize: footer.confirmText.length > 0 || drawer.message.length > 0 ? Theme.fontRow : Theme.fontSmall + 1
                        }
                    }

                    // Línea B
                    Label {
                        id: lineB
                        width: parent.width
                        height: 20
                        visible: text.length > 0
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: {
                            if (drawer.confirm !== "")
                                return drawer.confirm === "replace" ? qsTr("enter reemplazar · esc volver") : qsTr("esc cancelar");
                            if (drawer.prompt !== "") {
                                if (promptField.text.length > 0)
                                    return qsTr("enter %1 · ctrl+u esc borrar").arg(footer.promptVerb);
                                return drawer.prompt === "add-url" ? qsTr("ctrl+v pegar · esc cancelar") : qsTr("esc cancelar");
                            }
                            // Con un aviso en la línea A, la B no se queda sin teclas.
                            return footer.editKeys.length > 0 || drawer.message.length === 0 ? footer.editKeys : footer.navKeys;
                        }
                        color: Theme.fgMuted
                        font.pixelSize: Theme.fontSmall + 1
                    }
                }
            }
        }
    }
}
