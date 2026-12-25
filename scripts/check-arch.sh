#!/usr/bin/env bash
# Guardas automáticas de arquitectura (reglas §2, §3 y §4 de la arquitectura, y procesos
# externos solo en antea-ytdl; ver docs/audit.md).
#
# Uso: ./scripts/check-arch.sh        (exit 0 si todo está en orden)
#
# Requiere: bash, cargo, GNU grep (-P) y awk.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# Archivos fuera de crates/mpv-backend autorizados a contener `unsafe`
# (p. ej. el puente C++/cxx-qt estrictamente necesario de crates/ui-qml).
# Rutas relativas a la raíz, una por línea; añadir aquí con justificación en el PR.
UNSAFE_ALLOWLIST=(
    # Puentes cxx/cxx-qt de la UI: la sintaxis exige `unsafe extern "C++"`.
    crates/ui-qml/src/bridge/mod.rs
    crates/ui-qml/src/bridge/controller.rs
    crates/ui-qml/src/bridge/graphics.rs
    crates/ui-qml/src/bridge/keymap.rs
    crates/ui-qml/src/bridge/library.rs
    crates/ui-qml/src/bridge/palette.rs
    crates/ui-qml/src/bridge/playlist.rs
    crates/ui-qml/src/bridge/tracks.rs
    crates/ui-qml/src/bridge/video.rs
)

# Dependencias prohibidas en el árbol normal de `antea-core` (§2.1).
CORE_FORBIDDEN=(libmpv libmpv-sys libmpv2 libmpv2-sys cxx cxx-build cxx-qt cxx-qt-lib cxx-qt-build clap bindgen)
# Dependencias prohibidas en todo el workspace (§4).
WORKSPACE_FORBIDDEN=(ffmpeg-next ffmpeg-sys-next cpal gstreamer)

failures=0
if [[ -t 1 && -t 2 ]]; then
    RED=$'\033[31m' GREEN=$'\033[32m' RESET=$'\033[0m'
else
    RED='' GREEN='' RESET=''
fi
fail() {
    printf '  %s✗%s %s\n' "$RED" "$RESET" "$1" >&2
    failures=$((failures + 1))
}
ok() { printf '  %s✓%s %s\n' "$GREEN" "$RESET" "$1"; }
section() { printf '\n%s\n' "$1"; }

# Nombres de paquetes (sin versión) del árbol de dependencias indicado.
tree_names() {
    cargo tree --quiet --prefix none --format '{p}' "$@" | awk '{print $1}' | sort -u
}

# Archivos .rs bajo crates/, opcionalmente excluyendo un directorio.
rust_files() {
    find crates -type f -name '*.rs' -not -path '*/target/*' "$@" | sort
}

# ---------------------------------------------------------------------------
section "1. antea-core solo depende de crates permitidos"
core_deps="$(tree_names -p antea-core -e normal)"
bad=0
for name in "${CORE_FORBIDDEN[@]}"; do
    if grep -qxF "$name" <<<"$core_deps"; then
        fail "antea-core depende de '$name' (prohibido por §2.1)"
        bad=1
    fi
done
if grep -qE '^(libmpv|cxx-qt)' <<<"$core_deps"; then
    fail "antea-core depende de un crate libmpv*/cxx-qt*"
    bad=1
fi
[[ $bad -eq 0 ]] && ok "sin libmpv, cxx, cxx-qt, clap ni bindgen"

# ---------------------------------------------------------------------------
section "2. Sin decodificadores/audio manuales en el workspace"
bad=0
ws_deps="$(tree_names --workspace -e normal,build,dev)"
for name in "${WORKSPACE_FORBIDDEN[@]}"; do
    if grep -qxF "$name" <<<"$ws_deps"; then
        fail "el árbol de dependencias contiene '$name' (prohibido por §4)"
        bad=1
    fi
    # También se revisan los manifiestos por si la dependencia es opcional/inactiva.
    while IFS= read -r manifest; do
        if grep -qE "^[[:space:]]*\"?${name}\"?[[:space:]]*=" "$manifest" ||
            grep -qE "package[[:space:]]*=[[:space:]]*\"${name}\"" "$manifest"; then
            fail "$manifest declara '$name' (prohibido por §4)"
            bad=1
        fi
    done < <(find . -name Cargo.toml -not -path './target/*')
done
[[ $bad -eq 0 ]] && ok "sin ffmpeg-next, cpal ni gstreamer"

# ---------------------------------------------------------------------------
section "3. 'unsafe' solo en crates/mpv-backend (y lista blanca)"
bad=0
while IFS= read -r file; do
    allowed=0
    for a in "${UNSAFE_ALLOWLIST[@]+"${UNSAFE_ALLOWLIST[@]}"}"; do
        [[ "$file" == "$a" ]] && allowed=1
    done
    [[ $allowed -eq 1 ]] && continue
    # Palabra `unsafe` antes de cualquier `//` en la línea (ignora comentarios
    # de línea; `unsafe_code` no coincide por el límite de palabra).
    if hits="$(grep -nP '^(?:(?!//).)*\bunsafe\b' "$file")"; then
        while IFS= read -r hit; do
            fail "$file:${hit%%:*}: 'unsafe' fuera de crates/mpv-backend"
        done <<<"$hits"
        bad=1
    fi
done < <(rust_files -not -path 'crates/mpv-backend/*')
[[ $bad -eq 0 ]] && ok "ningún 'unsafe' fuera de mpv-backend"

# ---------------------------------------------------------------------------
section "4. Todo bloque 'unsafe' de mpv-backend lleva '// SAFETY:'"
bad=0
while IFS= read -r file; do
    # Para cada `unsafe {` o `unsafe impl`, el bloque contiguo de comentarios
    # inmediatamente anterior debe contener `SAFETY:`.
    out="$(awk '
        function is_comment(l) { return l ~ /^[[:space:]]*\/\// }
        {
            lines[NR] = $0
            code = $0
            sub(/\/\/.*/, "", code)
            if (code ~ /(^|[^[:alnum:]_])unsafe[[:space:]]*(\{|impl([^[:alnum:]_]|$))/) {
                found = 0
                # rustfmt puede partir `let x =` / `unsafe { … }`: se salta la
                # cabecera de la sentencia (líneas que terminan en `=`).
                start = NR - 1
                while (start >= 1 && !is_comment(lines[start]) && lines[start] ~ /=[[:space:]]*$/) start--
                for (i = start; i >= 1 && is_comment(lines[i]); i--) {
                    if (lines[i] ~ /SAFETY:/) { found = 1; break }
                }
                # Comentario SAFETY en la misma línea, antes del bloque.
                if ($0 ~ /\/\/[[:space:]]*SAFETY:/) found = 1
                if (!found) print NR
            }
        }' "$file")"
    for n in $out; do
        fail "$file:$n: bloque 'unsafe' sin '// SAFETY:' en la línea anterior"
        bad=1
    done
done < <(rust_files -path 'crates/mpv-backend/*')
[[ $bad -eq 0 ]] && ok "todos los bloques 'unsafe' documentados"

# ---------------------------------------------------------------------------
section "5. Sin frames en CPU (QImage / Vec<u8>) en crates/ui-qml"
bad=0
if [[ -d crates/ui-qml ]]; then
    if hits="$(grep -rnw 'QImage' crates/ui-qml --include='*.rs' --include='*.cpp' --include='*.cc' \
        --include='*.h' --include='*.hpp' --include='*.qml' --include='*.js' 2>/dev/null)"; then
        while IFS= read -r hit; do fail "${hit%%:*}:$(cut -d: -f2 <<<"$hit"): uso de QImage (§4 zero-copy)"; done <<<"$hits"
        bad=1
    fi
    # `Vec<u8>` en ui-qml solo con una marca explícita de que no son frames.
    if hits="$(grep -rnF 'Vec<u8>' crates/ui-qml --include='*.rs' 2>/dev/null | grep -v 'arch-allow: not-frame')"; then
        while IFS= read -r hit; do fail "${hit%%:*}:$(cut -d: -f2 <<<"$hit"): Vec<u8> en ui-qml (marca con '// arch-allow: not-frame' si no es un frame)"; done <<<"$hits"
        bad=1
    fi
fi
[[ $bad -eq 0 ]] && ok "sin QImage ni Vec<u8> de frames"

# ---------------------------------------------------------------------------
section "6. Sin canales no acotados (refuerzo textual de clippy.toml)"
bad=0
if hits="$(grep -rnP '^(?:(?!//).)*\bunbounded(_channel)?\s*(::<[^>]*>)?\s*\(' crates --include='*.rs' 2>/dev/null)"; then
    while IFS= read -r hit; do fail "${hit%%:*}:$(cut -d: -f2 <<<"$hit"): canal no acotado (§3)"; done <<<"$hits"
    bad=1
fi
[[ $bad -eq 0 ]] && ok "sin unbounded/unbounded_channel"

# ---------------------------------------------------------------------------
section "7. Procesos externos solo en crates/ytdl (yt-dlp)"
bad=0
# Excepciones: los tests de integración de la CLI lanzan su propio binario y los
# build.rs ejecutan herramientas de compilación (wayland-scanner, lrelease…).
if hits="$(grep -rnP '^(?:(?!//).)*\b(Command::new|tokio::process|process::Command)\b' crates --include='*.rs' 2>/dev/null |
    grep -v '^crates/ytdl/' | grep -v '^crates/cli/tests/' | grep -v '^crates/[^/]*/build\.rs:')"; then
    while IFS= read -r hit; do fail "${hit%%:*}:$(cut -d: -f2 <<<"$hit"): proceso externo fuera de crates/ytdl"; done <<<"$hits"
    bad=1
fi
[[ $bad -eq 0 ]] && ok "solo antea-ytdl lanza procesos"

# ---------------------------------------------------------------------------
echo
if [[ $failures -gt 0 ]]; then
    printf '%scheck-arch: %d violación(es)%s\n' "$RED" "$failures" "$RESET" >&2
    exit 1
fi
printf '%scheck-arch: OK%s\n' "$GREEN" "$RESET"
