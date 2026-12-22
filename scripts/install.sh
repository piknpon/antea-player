#!/usr/bin/env bash
# Instala antea-player (GUI + CLI) en un prefijo de usuario (por defecto ~/.local).
#
# Uso: ./scripts/install.sh [--prefix DIR] [--no-build] [--uninstall]
#
# Instala:
#   <prefijo>/bin/antea-player y <prefijo>/bin/antea-cli
#   <prefijo>/share/applications/antea-player.desktop   (Abrir con… en el gestor de archivos)
#   <prefijo>/share/icons/hicolor/scalable/apps/antea-player.svg
#
# Fuera de NixOS se usan las bibliotecas del sistema (libmpv, Qt 6), igual que al
# compilar. En NixOS hay que ejecutarlo dentro de `nix-shell`. Allí la GUI se
# instala tras un wrapper que fija QT_PLUGIN_PATH y QML_IMPORT_PATH (fuera de la
# shell Qt no encuentra sus plugins), y se registran GC roots para que
# `nix-collect-garbage` no borre las bibliotecas con las que se enlazó.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${HOME}/.local"
BUILD=1
UNINSTALL=0

while (($#)); do
    case "$1" in
        --prefix) PREFIX="${2:?--prefix necesita un directorio}"; shift 2 ;;
        --prefix=*) PREFIX="${1#*=}"; shift ;;
        --no-build) BUILD=0; shift ;;
        --uninstall) UNINSTALL=1; shift ;;
        -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "opción desconocida: $1 (ver --help)" >&2; exit 2 ;;
    esac
done
PREFIX="$(realpath -m "$PREFIX")"

BIN_DIR="$PREFIX/bin"
LIB_DIR="$PREFIX/lib/antea-player"
APPS_DIR="$PREFIX/share/applications"
ICON_DIR="$PREFIX/share/icons/hicolor/scalable/apps"
DATA_DIR="$PREFIX/share/antea-player"
DESKTOP="$APPS_DIR/antea-player.desktop"
ICON="$ICON_DIR/antea-player.svg"

refresh_caches() {
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$APPS_DIR" 2>/dev/null || true
    else
        echo "Aviso: falta update-desktop-database (desktop-file-utils); \"Abrir con…\" puede no listar antea-player hasta regenerar la caché." >&2
    fi
    if command -v gtk-update-icon-cache >/dev/null && [[ -f "$PREFIX/share/icons/hicolor/index.theme" ]]; then
        gtk-update-icon-cache -q "$PREFIX/share/icons/hicolor" 2>/dev/null || true
    fi
}

if ((UNINSTALL)); then
    rm -f "$BIN_DIR/antea-player" "$BIN_DIR/antea-cli" "$DESKTOP" "$ICON"
    rm -rf "$LIB_DIR" "$DATA_DIR" # incluye los GC roots de NixOS
    refresh_caches
    echo "antea-player desinstalado de $PREFIX (config y resume del usuario se conservan)."
    exit 0
fi

cd "$ROOT"
if ((BUILD)); then
    echo "Compilando en release…" >&2
    cargo build --release -q -p antea-cli -p antea-ui-qml
fi
GUI_BUILT="$ROOT/target/release/antea-player"
CLI_BUILT="$ROOT/target/release/antea-cli"
for bin in "$GUI_BUILT" "$CLI_BUILT"; do
    [[ -x "$bin" ]] || { echo "falta $bin (¿--no-build sin compilar?)" >&2; exit 1; }
done

install -Dm755 "$CLI_BUILT" "$BIN_DIR/antea-cli"

if [[ -n "${IN_NIX_SHELL:-}" ]]; then
    : "${QT_PLUGIN_PATH:?QT_PLUGIN_PATH vacío: ejecuta el script dentro de nix-shell}"
    : "${QML_IMPORT_PATH:?QML_IMPORT_PATH vacío: ejecuta el script dentro de nix-shell}"
    install -Dm755 "$GUI_BUILT" "$LIB_DIR/antea-player"
    cat >"$BIN_DIR/antea-player.tmp" <<EOF
#!/bin/sh
# Generado por scripts/install.sh (NixOS): rutas de Qt del nix-shell de compilación.
export QT_PLUGIN_PATH="$QT_PLUGIN_PATH\${QT_PLUGIN_PATH:+:\$QT_PLUGIN_PATH}"
export QML_IMPORT_PATH="$QML_IMPORT_PATH\${QML_IMPORT_PATH:+:\$QML_IMPORT_PATH}"
export QML2_IMPORT_PATH="\$QML_IMPORT_PATH"
exec "$LIB_DIR/antea-player" "\$@"
EOF
    chmod 755 "$BIN_DIR/antea-player.tmp"
    mv "$BIN_DIR/antea-player.tmp" "$BIN_DIR/antea-player"

    # GC roots: el RUNPATH de los binarios y el entorno de Qt de los plugins.
    # Cada root conserva su clausura (las dependencias transitivas).
    roots="$DATA_DIR/gcroots"
    rm -rf "$roots"
    mkdir -p "$roots"
    {
        readelf -d "$GUI_BUILT" "$CLI_BUILT" | sed -n 's/.*R\(UN\)\{0,1\}PATH.*\[\(.*\)\]/\2/p' \
            | tr ':' '\n' | grep -o '^/nix/store/[^/]*' || true
        tr ':' '\n' <<<"$QT_PLUGIN_PATH:$QML_IMPORT_PATH" | grep -o '^/nix/store/[^/]*' || true
    } | sort -u | while read -r path; do
        # stdenv añade el `$out` (inexistente) del propio nix-shell al RUNPATH.
        [[ -e "$path" ]] || continue
        nix-store --add-root "$roots/$(basename "$path")" --indirect --realise "$path" >/dev/null
    done
    echo "NixOS: wrapper con las rutas de Qt y $(find "$roots" -mindepth 1 | wc -l) GC roots en $roots" >&2
else
    install -Dm755 "$GUI_BUILT" "$BIN_DIR/antea-player"
fi

# Exec con ruta absoluta: funciona aunque <prefijo>/bin no esté en el PATH.
mkdir -p "$APPS_DIR"
sed -e "s|^Exec=antea-player|Exec=$BIN_DIR/antea-player|" \
    -e "s|^TryExec=antea-player|TryExec=$BIN_DIR/antea-player|" \
    "$ROOT/packaging/antea-player.desktop" >"$DESKTOP"
chmod 644 "$DESKTOP"
install -Dm644 "$ROOT/packaging/antea-player.svg" "$ICON"
refresh_caches

echo "antea-player instalado en $PREFIX:"
du -h "$GUI_BUILT" "$CLI_BUILT" | sed 's|^|  |'
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo "Aviso: $BIN_DIR no está en el PATH (el lanzador del escritorio funciona igualmente)." ;;
esac
