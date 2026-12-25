# QA de release v0.2 (T08-13)

Fecha: 2026-12-25. Hardware de referencia: el de [`performance.md`](performance.md) (Ryzen 5
8600G, Radeon 760M, NixOS, niri en Wayland). yt-dlp 2026.11.23 (el de `shell.nix` y del paquete de
Nix). La CLI se probó con el binario de depuración salvo en los presupuestos (release). La GUI se
manejó con `wtype` en un sway *headless* aparte (sin tocar la sesión del usuario) y se comprobó con
capturas `grim`; los avisos de Qt se registraron con `QT_FORCE_STDERR_LOGGING=1`.

## Comprobaciones automáticas

| Comprobación | Resultado |
|---|---|
| `cargo fmt --check`, `check-arch.sh` (7 secciones), `clippy -D warnings` | ✅ |
| `cargo test --workspace` | ✅ 233 tests (158 en v0.1.0) |
| `scripts/smoke-gui.sh` (es, en) | ✅ primer frame, sin avisos de QML |
| `scripts/i18n-update.sh` | ✅ 153/153 cadenas traducidas |
| `nix build` | ✅ `antea-player` y `antea-cli` envueltos con yt-dlp en el `PATH`; `antea-cli probe` con un entorno limpio muestra `yt-dlp: 2026.11.23` |

## Videos en línea (red real)

| Caso | Orden / acción | Resultado |
|---|---|---|
| Video de YouTube | `antea-cli resolve https://www.youtube.com/watch?v=jNQXAC9IVRw` | ✅ «Me at the zoo», 0:19, en 2,5 s |
| Reproducirlo | `antea-cli --headless play <url>` | ✅ `FileLoaded` a los 4,5 s (resolver + `ytdl_hook`), termina con código 0 |
| Playlist pública | `resolve …/playlist?list=PL590L5WQmH8fJ54F369BLDSqIwcs-TCfs` | ✅ 19 entradas con título y duración |
| `watch?v=X&list=Y` y `youtu.be/X?list=Y` | `resolve` (texto y `--json`) | ✅ empieza en la 2.ª entrada (`start: 1`) |
| Reproducir la playlist remota | `play 'watch?v=q7o7R5BgWDY&list=…'` | ✅ carga esa entrada (120 s) |
| Playlist inexistente | `resolve …?list=<id borrado>` | ✅ código 1: «YouTube said: The playlist does not exist.» |
| URL no admitida | `resolve https://example.com/nada` · `resolve ftp://…` | ✅ código 1: «HTTP Error 404» · «URL no admitida» |
| Stream HLS | `play https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8` | ✅ carga, 634 s |
| `.m3u8` mixto (local + YouTube) | `playlist create mixto corto.mkv <url>` y `play mixto.m3u8` | ✅ reproduce el clip y después el video; código 0 |
| Sin yt-dlp: YouTube | `[ytdl] path = "/no/existe"`; `play <url>` | ✅ código 1 con la pista «hace falta yt-dlp (instálalo o indica su ruta en [ytdl] path)» |
| Sin yt-dlp: enlace directo | `play https://test-videos.co.uk/…/Big_Buck_Bunny_360_10s_1MB.mp4` | ✅ se reproduce (10 s) |
| Sin red | `unshare -rn antea-cli resolve <url>` | ✅ código 1: «Network is unreachable» (la GUI lo muestra como «sin conexión») |
| Resume de una URL | reproducir 12 s, salir y volver a abrir | ✅ `resume.toml` guarda la URL como clave; reanuda en 7,6 s |

## GUI

| Caso | Resultado |
|---|---|
| Abrir la playlist remota por argumento | ✅ «RESOLVIENDO…» y después reproduce el video de YouTube; el cajón muestra `REMOTA · Google - Year In Search (unofficial)`, `2 / 19`, títulos, duraciones e icono `link`; las entradas sin título (privadas o borradas) salen como URL sin esquema |
| Panel «Abrir URL» (`ctrl+u`) | ✅ portapapeles, `Esc` por capas, cursor fijo, `Enter` abre (añade `https://` si falta) |
| Errores de URL | ✅ «NO SE PUDO ABRIR LA URL» con el motivo traducido; «FALTA YT-DLP» con la pista |
| Cajón: mover, quitar, añadir URL/archivos, guardar, biblioteca, renombrar, borrar | ✅ flujo completo, sin cortar la reproducción; confirmaciones con la misma tecla; avisos en el pie |
| Reemplazar un nombre existente | ✅ confirma con `enter`; `esc` vuelve al campo con el nombre |
| Lista sin guardar y `ctrl+o` / arrastrar / abrir URL | ✅ aviso «LISTA SIN GUARDAR» o segundo `enter` antes de reemplazarla |

## Presupuestos (`scripts/bench-startup.sh 10`, niri, binarios release)

| Medida | v0.1.0 | v0.2 | Presupuesto |
|---|---|---|---|
| CLI headless: arranque → `FileLoaded` | 89 ms | 87 ms | < 300 ms ✅ |
| GUI: arranque → primer frame | 222 ms | 245 ms | < 300 ms ✅ |
| 500 archivos frente a 1 | ±3 % | CLI −1,1 % · GUI +2,0 % · hyperfine −0,5 % | ± 10 % ✅ |
| GUI en reposo (PSS) | 115 MiB | 117,7 MiB | < 150 MiB ✅ |
| GUI reproduciendo 1080p (PSS) | 147 MiB | 147,5 MiB | < 150 MiB ✅ (margen justo) |
| CLI headless reproduciendo 1080p (VmRSS) | 144 MiB | 143,9 MiB | < 150 MiB ✅ |
| Binarios release | 4,7 / 3,3 MiB | 5,3 / 3,8 MiB | — |

## Hallazgos y arreglos

1. **Memoria de la GUI por encima del presupuesto.** La primera medida dio PSS 150,2 MiB
   reproduciendo (+3,2 MiB respecto a v0.1.0, igual en reposo: coste fijo del QML nuevo). El panel
   «Abrir URL» y el diálogo «Añadir videos» se creaban al arrancar; ahora se cargan la primera vez
   que se usan (`Loader`): 147,5 MiB.
2. **Motivos de red sin traducir en la GUI.** yt-dlp dice «Unable to download API page …
   Network is unreachable» sin red; `resolveReason` reconoce ahora los motivos de red
   (`Network is unreachable`, fallo de DNS) como «sin conexión».
3. El primer frame de la GUI pasa de 222 a 245 ms (+23 ms), dentro del presupuesto; la causa
   probable es el QML que se compila al arrancar (cajón y avisos nuevos).

## No probado

- Videos que exigen iniciar sesión, con restricción de edad o en directo (dependen de yt-dlp y de
  la cuenta; el motivo se muestra tal cual).
- X11: la integración de yt-dlp no depende del sistema de ventanas; la ruta de render es la de v0.1.
- Distribuciones distintas de NixOS (`install.sh` no cambia; yt-dlp es una dependencia de
  ejecución opcional, documentada en el README).
