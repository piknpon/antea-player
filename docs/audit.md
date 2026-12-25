# Auditoría de restricciones (T06-02)

Fecha: 2026-12-22 · Estado auditado: tras T06-01 · Spec: la especificación de arquitectura del
proyecto (§1 visión, §2 hexagonal, §3 hilos y recursos, §4 restricciones), resumida regla a regla
en las tablas de abajo. Revisada para v0.1.0 (tras T07-07) y para v0.2 (Fase 08): ver las secciones finales.

Cada regla del spec lleva sus pruebas: un comando o un `archivo:símbolo`.
Si alguna se desvía, se indica la tarea que la recoge.

## Comandos

Todos pasan en `nix-shell`.

| Comando | Resultado |
|---|---|
| `cargo fmt --all --check` | ✅ |
| `./scripts/check-arch.sh` | ✅ las 7 secciones: dependencias de core, decodificadores, `unsafe`, `SAFETY`, frames en CPU, canales y procesos externos (v0.2) |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | ✅ sin avisos (incluye `disallowed-methods` de `clippy.toml`) |
| `cargo test --workspace` | ✅ 153 tests en T06-02; 158 en v0.1.0, 0 fallos |
| `scripts/smoke-gui.sh` (v0.1.0) | ✅ GUI en es y en: primer frame y sin avisos de QML |
| `cargo deny check` | ⏭️ no ejecutado (opcional): `cargo-deny` no está instalado; sustituido por `cargo tree -d` (abajo) |

`cargo tree -d -e normal` solo muestra duplicados transitivos de compilación:
`thiserror` 1.x lo trae `clang-format` (vía `cxx-qt-gen`), y `syn` 3.x lo
trae `clap_derive`. Ninguno llega al código de ejecución de `antea-core`.

## §1 Visión

| Regla | Pruebas | Estado |
|---|---|---|
| Arranque instantáneo | `docs/performance.md`: primer frame 193 ms; carga en CLI 83 ms | ✅ |
| `hwdec=auto-safe` | `mpv-backend/src/settings.rs` (opción base, con test); `antea-cli probe` muestra `vaapi`/`vaapi-copy` (T04-02) | ✅ |
| Pistas, playlist ligera, resume | T05-07, T05-08 y T05-10; tests de `core::service` y `storage::resume` | ✅ |
| Zero-copy: los frames nunca pasan por CPU en Rust ni por `QImage` | `ui-qml/cpp/videoitem.cpp`: `MpvRenderer` dibuja con `mpv_render_context_render` sobre el FBO de Qt (`video.rs: VideoRenderer::render`); `check-arch` §5. Corregido en T06-04: sin el display nativo, mpv no abría VA-API y usaba `vaapi-copy`, es decir, copia GPU → CPU → GPU dentro de mpv. Ahora el render context recibe el `wl_display` o `Display*` de Qt y el log de mpv confirma `Using hardware decoding (vaapi)` | ✅ |

## §2 Arquitectura hexagonal

| Regla | Pruebas | Estado |
|---|---|---|
| Dependencias `adapters → core`, nunca al revés | `crates/core/Cargo.toml`: solo `serde`, `thiserror`, `tracing`, `tokio`, `tokio-util` | ✅ |
| core: sin libmpv, FFI, `unsafe`, Qt ni clap | `core/src/lib.rs`: `#![forbid(unsafe_code)]`; `check-arch` §1 | ✅ |
| core: modelos `MediaItem`, `Playlist`, `PlaybackState`, `TrackInfo`, `PlayerCommand`, `PlayerEvent` | `core/src/model/{media,state,track,command}.rs`, `core/src/playlist.rs` | ✅ |
| Puertos `PlaybackEngine`, `MediaLibraryStore`, `ConfigStore` | `core/src/ports/{engine,library,config}.rs`; los fakes de `testutil` los implementan | ✅ |
| mpv-backend: único crate con libmpv y `unsafe`, siempre con `// SAFETY:` | `check-arch` §3 y §4. La lista blanca de ui-qml solo contiene los puentes cxx/cxx-qt (`bridge/*.rs`), donde la sintaxis exige `unsafe extern`; sus bloques también llevan `SAFETY` | ✅ |
| mpv-backend: implementa `PlaybackEngine` | `mpv-backend/src/engine.rs` (`MpvEngine`) | ✅ |
| mpv-backend: límites de memoria del demuxer | `settings.rs`: `demuxer-max-bytes=64MiB`, `demuxer-max-back-bytes=16MiB` (con test) | ✅ |
| mpv-backend: handle controlado para el render, sin puntero crudo hacia core | `render.rs`: `RenderHandle` (privado, lo crea `MpvEngine::create_render_handle`); core no lo conoce | ✅ |
| cli: reproducir, inspeccionar y probar sin GUI | `antea-cli play/inspect/tracks/probe`; `cli/tests/cli.rs` contra el binario real | ✅ |
| ui-qml: un item mínimo que solo renderiza cuando mpv avisa | `MpvVideoItem` (`QQuickFramebufferObject`): `UpdateNotifier` → `update()`; en pausa, 0 renders tras el primero (T05-03) | ✅ |
| ui-qml: OSD, barra, pistas y drawer en QML puro, alimentados por propiedades reactivas | `qml/Osd.qml`, `TrackPanel.qml`, `PlaylistDrawer.qml`; propiedades de `PlayerController`, `TrackListModel` y `PlaylistModel` | ✅ |

### Revisión de `// SAFETY:`

Revisados uno a uno:
- `mpv-backend`: `handle.rs`, `events.rs`, `node.rs`, `render.rs` y `sys.rs`;
- los puentes de `ui-qml`: `bridge/*.rs` y `cpp/videobridge.h`.

Cada justificación nombra la invariante concreta: validez del handle,
cadenas C terminadas en NUL, vida de los callbacks hasta
`mpv_render_context_free`, y un único hilo en `mpv_wait_event`. Cambios
hechos en esta auditoría:
- `render.rs`: sección `# Safety` en la documentación de los trampolines
  `extern "C"` (`get_proc_address_trampoline` y `update_trampoline`).
- `bridge/{playlist,tracks,keymap}.rs`: `SAFETY` en los bloques
  `unsafe extern "RustQt"`. Declaran métodos heredados de
  `QAbstractListModel` con sus firmas de Qt; solo se llaman desde el hilo de
  Qt y cada `begin*` va con su `end*`.
- `handle.rs`: `setlocale(LC_NUMERIC, "C")`, documentado al añadirlo
  (commit «mpv-backend: LC_NUMERIC=C al crear cada handle»).

## §3 Hilos, concurrencia y recursos

| Regla | Pruebas | Estado |
|---|---|---|
| `mpv_wait_event` en un `std::thread` dedicado, nunca en tokio | `mpv-backend/src/events.rs`: hilo `mpv-events` (`thread::Builder::name`); es la única llamada a `mpv_wait_event` | ✅ |
| tokio para la E/S: escaneo, subtítulos, guardado con debounce y watchers | Hilos `antea-tokio` (`ui-qml/src/runtime.rs`, `cli/src/main.rs`); `storage::{scan,watch,resume,palette}` son async | ✅ |
| Hilo de Qt: solo propiedades QML y render; sin libmpv bloqueante | Los invocables de `PlayerController` solo hacen `try_send` de un `UiIntent` (`controller.rs: send`). El estado llega con `CxxQtThread::queue`. El render (`mpv_render_context_*`) corre en el hilo de render de Qt, no en el de la UI. Las miniaturas usan su propio mpv desde tokio (`previews.rs`) | ✅ |
| Anti-spam hacia QML (≥ 100 ms o eventos discretos) | `ui-qml/src/ui_state.rs`: `POSITION_INTERVAL = 100 ms` (`UiSync`); `core::coalesce`; medido en T05-04: 10 actualizaciones/s | ✅ |
| Lazy loading: reproduce de inmediato y escanea después | `core::service`: `Load` antes del escaneo (lotes de 64). Miniaturas solo para filas visibles con el drawer abierto (`Loader active: position > 0`). Bench: 500 ≈ 1 archivo (±3 %) | ✅ |
| Lazy reload con debounce, sin reiniciar libmpv, cancelando con `CancellationToken` | `storage/src/watch.rs` (300 ms, cancela la recarga anterior); `core/src/reload.rs` (`options_diff` aplica opciones en caliente); la paleta usa el mismo patrón | ✅ |
| Solo canales acotados | `clippy.toml` (`disallowed-methods`: `unbounded_channel`, `std::sync::mpsc::channel`); `check-arch` §6; los `mpsc::channel(N)` llevan capacidades con nombre | ✅ |

Observación: `MpvEngine::new` (`mpv_create`, `mpv_initialize` y
`observe_property`) corre en el hilo principal antes de crear la aplicación
Qt, y el motor se destruye después de cerrar el bucle de eventos. Ninguna de
las dos cosas ocurre mientras la UI está activa, así que no bloquea la
interfaz. Es inicialización, no las llamadas a `mpv_command` o
`mpv_get_property` que prohíbe §4.

## §4 Restricciones negativas

| Regla | Pruebas | Estado |
|---|---|---|
| Sin `ffmpeg-next`, `cpal`, `gstreamer` ni decodificadores manuales | `check-arch` §2 (`cargo tree` de todo el workspace) | ✅ |
| Sin frames en `Vec<u8>` ni `QImage` | `check-arch` §5; las miniaturas son JPEG en disco que QML carga con `cache: false` | ✅ |
| Sin tipos de libmpv en core | core no depende de `antea-mpv-backend` (`check-arch` §1); el módulo `sys` (bindgen) es privado de mpv-backend (`mod sys;` en `lib.rs`) | ✅ |
| Sin `mpv_get_property` ni `mpv_command` bloqueantes desde el hilo de Qt | `grep` de `.property(` fuera del backend: solo `cli/src/cmd/inspect.rs`, dentro de `spawn_blocking`. Las órdenes van por `mpv_command_async` (`commands.rs: Dispatcher`) | ✅ |
| Cachés auxiliares con tope en bytes y LRU | `core/src/cache.rs` (`ByteLruCache`, con tests); `previews.rs` usa `Config.cache.preview_max_bytes` y borra el archivo al expulsar la entrada | ✅ |

## Desvíos abiertos

| Desvío | Tarea |
|---|---|
| ~~Memoria de la GUI reproduciendo 1080p: PSS 162 MiB, por encima del presupuesto de 150 MiB~~: resuelto, PSS 144 MiB (causa: `vaapi-copy` por falta del display nativo) | T06-04 ✅ |
| ~~`strip = true` aún no está en `[profile.release]`~~: resuelto en T06-03 | T06-03 ✅ |

No hay desvíos abiertos en §2, §3 ni §4.

## Revisión v0.1.0 (T07-08)

Cambios desde T06-02 que tocan reglas del spec, y su estado:

| Cambio | Regla | Pruebas | Estado |
|---|---|---|---|
| `NativeDisplay` (T06-04): `wl_display*`/`Display*` hacia `mpv_render_context` | §1 zero-copy, §2.2 FFI aislado | constructores `unsafe` con `# Safety` en `mpv-backend/src/render.rs`; la única conversión de puntero en ui-qml está en `bridge/graphics.rs` (lista blanca, con `SAFETY`); el log de mpv muestra `Using hardware decoding (vaapi)` | ✅ |
| X11 con EGL (`QT_XCB_GL_INTEGRATION=xcb_egl`, T07-07) | §1 zero-copy | `docs/qa-v0.1.md`: X11 con `vaapi` (antes `vaapi-copy`) | ✅ |
| Inhibidor de inactividad en C++ (T07-02) | §3 hilo de UI | Wayland: peticiones sin esperas en una cola propia (un *roundtrip* al iniciarse, en su cola). D-Bus: llamadas `asyncCall`; solo la comprobación `isServiceRegistered` del respaldo es síncrona y breve (no es libmpv, que es lo que prohíbe §4) | ✅ (nota) |
| Preferencias de sesión (T07-03) | §2.1 puertos, §3 debounce en tokio | `MediaLibraryStore::{load,save}_session`; `core/src/service/session_prefs.rs` con debounce y vaciado al apagar; tests con `start_paused` | ✅ |
| Fallos de reproducción visibles (T07-01) | §2.4 OSD reactivo | `PlayerService::subscribe_failures` (watch) → señal `playbackFailed` | ✅ |
| Traducción (T07-05) | §2.4 QML puro | las etiquetas se componen en QML; Rust solo expone datos (roles de `TrackListModel`) | ✅ |
| Miniaturas de 10 bits (T07-07) | §4 caché con tope | siguen en disco con el tope LRU; solo cambia el filtro (`format=yuv420p`) | ✅ |

Desvíos abiertos para después de v0.1.0 (P1, detallados en `docs/qa-v0.1.md`): diálogo de archivos sin
portal ni traducción de Qt, `sub-reload` en reposo y el salto único de memoria de una tanda de
resistencia (`docs/qa-v0.1.md` §4–§6). Ninguno incumple §2–§4.

## Revisión v0.2 (Fase 08: yt-dlp y playlists M3U8)

Cambios de la Fase 08 que tocan reglas del spec, y su estado:

| Cambio | Regla | Pruebas | Estado |
|---|---|---|---|
| Crate nuevo `antea-ytdl` (`YtDlpResolver`) | §2 adaptador secundario `→ core` | depende de `antea-core`, `tokio`, `serde_json`; sin `unsafe` (`check-arch` §3) | ✅ |
| Procesos externos (yt-dlp) | nueva regla: solo `antea-ytdl` lanza procesos | `check-arch` §7 (excepto `build.rs` y `cli/tests`); sin shell, la URL tras `--`, solo `http(s)`, `kill_on_drop`, tiempo máximo de `[ytdl]`, stdout acotado a 32 MiB y stderr a 64 KiB (tests con un yt-dlp falso: timeout, cancelación, salida enorme) | ✅ |
| Puertos `MediaResolver` y `PlaylistStore` | §2.1 puertos mínimos en core | `core/src/ports/{resolver,playlists}.rs`; dobles `FakeResolver` e `InMemoryPlaylists` en `testutil` | ✅ |
| Códec M3U/M3U8 | §2.1 core puro | `core/src/m3u.rs` sin E/S; la lectura con tope (8 MiB) y la escritura atómica están en `storage/src/playlists.rs` | ✅ |
| Abrir URLs y playlists en segundo plano | §3.2 E/S en tokio, §3 `CancellationToken` | `core/src/service/sources.rs`: resolver/leer en tokio, cancelación por un `open` posterior (test `a_new_open_cancels_a_pending_resolution`); el arranque instantáneo de archivos locales no cambia | ✅ |
| Edición de la lista y biblioteca en la GUI | §3.3 sin bloqueos en el hilo de Qt | `UiIntent::{AddItems,RemoveItem,MoveItem}` por el canal acotado; `LibraryModel` hace la E/S en tokio y vuelve con `CxxQtThread::queue` | ✅ |
| Filas remotas sin miniatura | §3 lazy loading, §4 caché con tope | `PlaylistModel::request_preview` ignora las URL (no se abre el stream para una miniatura) | ✅ |
| `ytdl_hook` de mpv | §2.2 opciones en el adaptador | `mpv-backend/src/settings.rs` (`ytdl`, `ytdl-format`, `ytdl-raw-options=no-playlist=`, `script-opts`), con tests y comprobado que `load-scripts=no` no lo desactiva | ✅ |

Desvío conocido (no incumple §2–§4): editar o guardar la lista de una carpeta cuyo escaneo no ha
terminado la deja incompleta (el escaneo se detiene al convertirla en lista del usuario).
