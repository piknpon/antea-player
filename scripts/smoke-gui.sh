#!/usr/bin/env bash
# Prueba de humo de la GUI: arranca antea-player con un clip generado, en
# español y en inglés, y falla si hay avisos de QML, pánicos o errores, o si
# no llega el primer frame de video.
#
# Uso: ./scripts/smoke-gui.sh [BINARIO]   (por defecto compila y usa target/debug)
#
# Necesita una sesión gráfica (Wayland o X11) para comprobar el primer frame.
# Sin ella usa QT_QPA_PLATFORM=offscreen y solo comprueba que el QML carga sin
# avisos (offscreen no presenta frames). Requiere mpv (CLI) para el clip.
# En NixOS: nix-shell --run ./scripts/smoke-gui.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
BIN="${1:-}"
if [[ -z "$BIN" ]]; then
    cargo build -q -p antea-ui-qml
    BIN="$ROOT/target/debug/antea-player"
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/antea-smoke.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
export ANTEA_CONFIG_DIR="$WORK/config" XDG_STATE_HOME="$WORK/state" XDG_CACHE_HOME="$WORK/cache"
# Sin terminal, Qt manda sus mensajes (incluidos los avisos de QML) al journal.
export QT_FORCE_STDERR_LOGGING=1

mpv --no-config --really-quiet "av://lavfi:testsrc2=size=1280x720:rate=30:duration=8" \
    --audio-file="av://lavfi:sine=frequency=440:duration=8" \
    --o="$WORK/clip.mkv" --ovc=libx264 --ovcopts=preset=veryfast --oac=libopus

graphical=1
if [[ -z "${WAYLAND_DISPLAY:-}" && -z "${DISPLAY:-}" ]]; then
    graphical=0
    export QT_QPA_PLATFORM=offscreen
    echo "sin sesión gráfica: offscreen (solo carga de QML)" >&2
fi

failures=0
for lang in es en; do
    log="$WORK/gui-$lang.log"
    ANTEA_LANG="$lang" ANTEA_LOG=warn,antea_player=info \
        "$BIN" --no-resume "$WORK/clip.mkv" >"$log" 2>&1 &
    pid=$!
    ok=0
    for _ in $(seq 100); do
        sleep 0.1
        if ((graphical)); then
            grep -qF "primer frame de video presentado" "$log" && { ok=1; break; }
        elif grep -qF "atajos de teclado cargados" "$log"; then
            sleep 1
            ok=1
            break
        fi
        kill -0 "$pid" 2>/dev/null || break
    done
    sleep 1 # deja que aparezcan avisos tardíos de bindings
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true

    clean="$(sed 's/\x1b\[[0-9;]*m//g' "$log")"
    problems="$(grep -E "qrc:/qt/qml/org/antea/player|panicked| ERROR " <<<"$clean" || true)"
    if ((ok)) && [[ -z "$problems" ]]; then
        echo "✓ $lang: arranca$( ((graphical)) && echo ' y presenta el primer frame') sin avisos"
    else
        failures=$((failures + 1))
        echo "✗ $lang: $( ((ok)) || echo 'no arrancó / sin primer frame; ')avisos:" >&2
        printf '%s\n' "${problems:-$(tail -5 <<<"$clean")}" | sed 's/^/    /' >&2
    fi
done
exit "$failures"
