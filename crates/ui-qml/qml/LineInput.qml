// Campo de una línea (§3): fuente del tema, cursor fijo sin parpadeo (§10);
// Esc o ctrl+u borran lo escrito y, con el campo vacío, Esc emite
// `cancelled` (§8). Quien lo usa pone la caja (si la hay) y los
// `inputMethodHints`.
import QtQuick
import org.antea.player

TextInput {
    id: field

    property string placeholder
    /// false: Esc no borra, emite `cancelled` (lo usa quien tiene una
    /// confirmación encima del campo).
    property bool clearOnEscape: true
    signal cancelled()

    color: Theme.fg
    selectionColor: Theme.primary
    selectedTextColor: Theme.onPrimary
    font.family: Theme.font
    font.pixelSize: Theme.fontValue
    renderType: Text.NativeRendering
    verticalAlignment: TextInput.AlignVCenter
    clip: true
    selectByMouse: true
    cursorDelegate: Rectangle {
        width: 2
        color: Theme.primary
        visible: field.cursorVisible
    }

    Keys.onPressed: event => {
        // TextInput emite `accepted` pero deja pasar el enter: aquí se consume
        // para que no llegue también a quien contiene el campo (lista, panel).
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            event.accepted = true;
            field.accepted();
            return;
        }
        const ctrlU = event.key === Qt.Key_U && (event.modifiers & Qt.ControlModifier);
        if (event.key !== Qt.Key_Escape && !ctrlU)
            return;
        event.accepted = true;
        if (event.key === Qt.Key_Escape && !field.clearOnEscape) {
            field.cancelled();
            return;
        }
        if (field.text.length > 0)
            field.clear();
        else if (event.key === Qt.Key_Escape)
            field.cancelled();
    }

    Label {
        visible: field.text.length === 0 && field.placeholder.length > 0
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width
        elide: Text.ElideRight
        text: field.placeholder
        color: Theme.fgMuted
        font.pixelSize: field.font.pixelSize
    }
}
