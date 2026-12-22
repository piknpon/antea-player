#!/usr/bin/env bash
# Presupuestos de rendimiento de antea-player (docs/performance.md, T06-01).
#
# Uso: ./scripts/bench-startup.sh [RUNS]   (por defecto 10 ejecuciones por caso)
#
# Mide, con binarios release y un entorno XDG aislado:
#   1. Tiempo hasta `FileLoaded` (CLI headless) con 1 archivo y con 500 en la carpeta.
#   2. `antea-cli play --headless` de arranque a salida, saliendo con `q` en
#      cuanto el archivo carga (hyperfine). Sin `q`, con 500 archivos la CLI
#      reproduciría la carpeta entera.
#   3. Tiempo hasta el primer frame de video presentado en la GUI (1 y 500 archivos).
#   4. RSS de la GUI en reposo y reproduciendo 1080p, y de la CLI headless.
#
# Requiere: cargo, mpv (CLI, con codificación libx264 para generar el fixture),
# hyperfine, GNU date. En NixOS: `nix-shell --run ./scripts/bench-startup.sh`.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
RUNS="${1:-10}"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/antea-bench.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
export ANTEA_CONFIG_DIR="$WORK/config" XDG_STATE_HOME="$WORK/state" XDG_CACHE_HOME="$WORK/cache"

echo "Compilando en release…" >&2
cargo build --release -q -p antea-cli -p antea-ui-qml
CLI="$ROOT/target/release/antea-cli"
GUI="$ROOT/target/release/antea-player"

# --- Fixture ------------------------------------------------------------------
encode() { # duración salida
    mpv --no-config --really-quiet \
        "av://lavfi:testsrc2=size=1920x1080:rate=30:duration=$1" \
        --audio-file="av://lavfi:sine=frequency=440:duration=$1" \
        --o="$2" --ovc=libx264 --ovcopts=preset=veryfast,crf=26 --oac=libopus
}
echo "Generando fixtures…" >&2
encode 1 "$WORK/clip.mkv"
encode 20 "$WORK/largo.mkv"
mkdir -p "$WORK/uno" "$WORK/quinientos"
cp "$WORK/clip.mkv" "$WORK/uno/clip.mkv"
cp "$WORK/clip.mkv" "$WORK/quinientos/clip.mkv"
for i in $(seq 1 499); do
    ln "$WORK/quinientos/clip.mkv" "$WORK/quinientos/copia $i.mkv"
done

# --- Utilidades ---------------------------------------------------------------
strip_ansi() { sed 's/\x1b\[[0-9;]*m//g'; }
# Milisegundos entre t0 (ns) y la primera línea del log que contiene $2.
ms_to_mark() { # t0_ns patrón archivo_log
    local ts
    ts="$(strip_ansi <"$3" | grep -m1 -F "$2" | awk '{print $1}')" || true
    [[ -n "$ts" ]] || { echo "NaN"; return; }
    echo $(( ($(date -d "$ts" +%s%N) - $1) / 1000000 ))
}
median() { sort -n | awk '{a[NR]=$1} END {if (NR==0) print "NaN"; else if (NR%2) print a[(NR+1)/2]; else print int((a[NR/2]+a[NR/2+1])/2)}'; }
# "VmRSS | PSS | anónima" en MiB: VmRSS cuenta entera cada biblioteca compartida
# (Qt, Mesa/LLVM); PSS la reparte entre procesos; la anónima es solo propia.
mem_row() {
    local rss pss anon
    rss="$(awk '/^VmRSS/ {printf "%.1f", $2/1024}' "/proc/$1/status")"
    pss="$(awk '/^Pss:/ {printf "%.1f", $2/1024}' "/proc/$1/smaps_rollup")"
    anon="$(awk '/^Anonymous:/ {printf "%.1f", $2/1024}' "/proc/$1/smaps_rollup")"
    echo "${rss} MiB | ${pss} MiB | ${anon} MiB"
}

# --- 1. CLI: tiempo hasta FileLoaded -------------------------------------------
# Ayudante: arranca la CLI, espera la marca "archivo cargado" en su log y le
# envía `q` por stdin (salida ordenada). Uso: until-loaded.sh ARCHIVO LOG
UNTIL_LOADED="$WORK/until-loaded.sh"
cat >"$UNTIL_LOADED" <<EOF
#!/usr/bin/env bash
set -u
fifo="\$(mktemp -u "$WORK/stdin.XXXXXX")"
mkfifo "\$fifo"
exec 3<>"\$fifo"
rm -f "\$fifo"
ANTEA_LOG=info "$CLI" --no-resume play --headless "\$1" <&3 >/dev/null \\
    2> >(tee "\$2" | { grep -m1 -qF "archivo cargado" && echo q >&3; cat >/dev/null; })
EOF
chmod +x "$UNTIL_LOADED"

cli_loaded() { # carpeta
    for _ in $(seq "$RUNS"); do
        local t0 log="$WORK/cli.log"
        t0="$(date +%s%N)"
        "$UNTIL_LOADED" "$1/clip.mkv" "$log"
        ms_to_mark "$t0" "archivo cargado" "$log"
    done | median
}
echo "Midiendo la CLI…" >&2
CLI_1="$(cli_loaded "$WORK/uno")"
CLI_500="$(cli_loaded "$WORK/quinientos")"

# --- 2. hyperfine ---------------------------------------------------------------
hyperfine --warmup 2 --runs "$RUNS" --style none --export-markdown "$WORK/hyperfine.md" \
    -n "1 archivo" "$UNTIL_LOADED $WORK/uno/clip.mkv /dev/null" \
    -n "500 archivos" "$UNTIL_LOADED $WORK/quinientos/clip.mkv /dev/null" \
    >/dev/null

# --- 3. GUI: primer frame de video ----------------------------------------------
gui_first_frame() { # carpeta
    for _ in $(seq "$RUNS"); do
        local t0 pid log="$WORK/gui.log" waited=0
        t0="$(date +%s%N)"
        ANTEA_LOG=warn,antea_player=info "$GUI" --no-resume "$1/clip.mkv" >/dev/null 2>"$log" &
        pid=$!
        until grep -qF "primer frame de video presentado" "$log" 2>/dev/null || ((waited >= 200)); do
            sleep 0.05
            waited=$((waited + 1))
        done
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        ms_to_mark "$t0" "primer frame de video presentado" "$log"
    done | median
}
echo "Midiendo la GUI…" >&2
GUI_1="$(gui_first_frame "$WORK/uno")"
GUI_500="$(gui_first_frame "$WORK/quinientos")"

# --- 4. Memoria -------------------------------------------------------------------
"$GUI" --no-resume >/dev/null 2>&1 &
pid=$!
sleep 3
RSS_IDLE="$(mem_row "$pid")"
kill "$pid"; wait "$pid" 2>/dev/null || true

"$GUI" --no-resume "$WORK/largo.mkv" >/dev/null 2>&1 &
pid=$!
sleep 6
RSS_PLAY="$(mem_row "$pid")"
kill "$pid"; wait "$pid" 2>/dev/null || true

"$CLI" --no-resume play --headless "$WORK/largo.mkv" >/dev/null 2>&1 </dev/null &
pid=$!
sleep 4
RSS_CLI="$(mem_row "$pid")"
kill "$pid"; wait "$pid" 2>/dev/null || true

# --- Informe ----------------------------------------------------------------------
pct() { awk -v a="$1" -v b="$2" 'BEGIN { if (a > 0) printf "%+.1f %%", (b - a) * 100 / a; else print "-" }'; }
cat <<EOF
## Resultados ($(date -u +%Y-%m-%d), $RUNS ejecuciones por caso, medianas)

| Medida | 1 archivo | 500 archivos | Diferencia |
|---|---|---|---|
| CLI headless: arranque → \`FileLoaded\` | ${CLI_1} ms | ${CLI_500} ms | $(pct "$CLI_1" "$CLI_500") |
| GUI: arranque → primer frame de video presentado | ${GUI_1} ms | ${GUI_500} ms | $(pct "$GUI_1" "$GUI_500") |

### \`antea-cli play --headless\`: arranque → carga → salida con \`q\` (hyperfine)

$(cat "$WORK/hyperfine.md")

### Memoria

| Proceso | VmRSS | PSS | Anónima |
|---|---|---|---|
| GUI en reposo (sin archivo) | ${RSS_IDLE} |
| GUI reproduciendo H.264 1080p30 | ${RSS_PLAY} |
| CLI headless reproduciendo H.264 1080p30 | ${RSS_CLI} |

### Binarios release

| Binario | Tamaño |
|---|---|
| antea-player | $(du -h "$GUI" | cut -f1) |
| antea-cli | $(du -h "$CLI" | cut -f1) |
EOF
