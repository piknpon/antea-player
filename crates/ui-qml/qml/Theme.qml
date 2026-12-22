pragma Singleton
import QtQuick
import org.antea.player

// Tokens de Antea para antea-player (DESIGN.md §2, §4, §5 y §10; copia de
// antea-shell/shell/theme/Theme.qml). Ningún otro archivo escribe colores:
// solo `Theme.<rol>`. Los colores siguen al fondo de pantalla: `PaletteSource`
// publica la paleta de antea-colors (`current.json` → "colors") y cambia en
// caliente; mientras no exista se usan los valores por defecto de la shell.
QtObject {
    id: theme

    // ── Tipografía (§4, §5) ──
    readonly property string font: "JetBrainsMono Nerd Font"
    readonly property int fontSize: 12          // texto
    readonly property int fontSmall: 10         // ETIQUETAS: mayúsculas, fgMuted, spacingLabel
    readonly property int fontRow: 13           // filas de lista
    readonly property int fontValue: 14         // valores destacados
    readonly property int fontTitle: 15         // TÍTULO de cabecera: negrita, spacingTitle
    readonly property real spacingLabel: 1.5
    readonly property real spacingTitle: 2

    // ── Medidas ──
    readonly property int gap: 8                // separación con los bordes (§2)
    readonly property int border: 3             // borde de acento (§2)
    readonly property int pad: 28               // relleno de paneles flotantes
    readonly property int panelPad: 27          // TimeoutPanel
    readonly property int panelWidth: 680       // TimeoutPanel
    readonly property int margin: 20            // márgenes de cabecera, pie y OSD
    readonly property int header: 56            // cabecera de ventana central
    readonly property int footer: 38            // pie con las teclas
    readonly property int row: 40               // filas de lista (§3: 38–52)
    readonly property int rowThumb: 52          // filas con miniatura
    readonly property int osdHeight: 48         // franja del OSD (= rayRow)
    readonly property int osdButton: 32         // botón de icono del OSD
    readonly property int iconOsd: 18           // iconos de acción (§6: 18–20)
    readonly property int fade: 140             // único fundido permitido (§10)

    // ── Velos planos (único uso de Qt.rgba) ──
    readonly property color veil: Qt.rgba(0, 0, 0, 0.42)        // detrás de paneles
    readonly property color veilStrong: Qt.rgba(0, 0, 0, 0.82)  // OSD sobre el video
    readonly property color videoBg: "#000000"                   // bandas del video: negro neutro

    // ── Roles de color (§4); por defecto, los de la shell ──
    readonly property PaletteSource source: PaletteSource {}
    readonly property var palette: {
        try {
            return JSON.parse(source.colorsJson);
        } catch (e) {
            return {};
        }
    }
    function c(name, fallback) { return palette[name] ?? fallback }

    readonly property color bg: c("bg", "#0d0d0d")
    readonly property color surface: c("surface", "#161616")
    readonly property color surfaceHigh: c("surface_high", "#222222")
    readonly property color fg: c("fg", "#e6e6e6")
    readonly property color fgMuted: c("fg_muted", "#8a8a8a")
    readonly property color primary: c("primary", "#7aa2f7")
    readonly property color onPrimary: c("on_primary", "#0d0d0d")
    readonly property color secondary: c("secondary", "#bb9af7")
    readonly property color tertiary: c("tertiary", "#e0af68")
    readonly property color outline: c("outline", "#3a3a3a")
    readonly property color error: c("error", "#f7768e")
    readonly property color success: c("success", "#9ece6a")
    readonly property color info: c("info", "#7aa2f7")
    readonly property color warning: c("warning", "#e0af68")
}
