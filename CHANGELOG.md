# Changelog

Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/); versiones según
[SemVer](https://semver.org/lang/es/).

## [Sin publicar]

- Abrir varios archivos a la vez: por argumentos, con «Abrir con…» (`%F`), arrastrándolos o con
  `ctrl+o`. La lista son solo ellos, en ese orden y sin el resto de su carpeta; las playlists se
  sustituyen por sus entradas. En el cajón se ve como `SELECCIÓN`, editable y guardable.
  También en `antea-cli play`.
- Se abren los archivos cuyo nombre no es UTF-8 (antes, la GUI se cerraba al arrancar), y `--`
  permite los que empiezan por `-`.
- Abrir (`ctrl+o`), añadir a la lista y cargar subtítulos usan el selector de archivos del
  escritorio (xdg-desktop-portal), y empiezan en la carpeta del video actual. Si el equipo no tiene
  portal, sigue el diálogo de Qt.

## [0.2.0] — 2026-12-25

Videos en línea con yt-dlp y playlists `.m3u8` (Fase 08).

### Videos en línea (yt-dlp)
- Abrir URLs de YouTube y de los demás sitios que admite yt-dlp: por argumento, con `ctrl+u`
  (panel «Abrir URL», con la URL del portapapeles) o arrastrando el texto de la URL.
- La URL se resuelve antes de reproducir (aviso «Resolviendo…»): título, duración y, si es una
  playlist remota, sus entradas, empezando por el video indicado (`watch?v=…&list=…`). mpv
  reproduce cada entrada con su `ytdl_hook` y nunca expande playlists por su cuenta.
- Avisos claros si la URL no se puede resolver (motivo de yt-dlp traducido) o si falta yt-dlp;
  sin yt-dlp los enlaces directos a un archivo se siguen abriendo.
- Configuración `[ytdl]`: `enabled`, `path`, `format` (por defecto hasta 1080p) y `timeout_secs`.
- Crate nuevo `antea-ytdl` (único que lanza procesos: sin shell, con tiempo máximo y salida acotada).

### Playlists `.m3u8`
- Abrir `.m3u`/`.m3u8` (por argumento, `ctrl+o`, arrastre o «Abrir con»), con archivos locales
  y URLs; un manifiesto HLS se reproduce como un único stream.
- Cajón de la lista editable: reordenar (`J`/`K`), quitar (`d`), añadir URL (`a`) o archivos
  (`o`), con la píldora `SIN GUARDAR` y su origen (carpeta, biblioteca, archivo, remota).
- Biblioteca de listas en `$XDG_DATA_HOME/antea-player/playlists` (vista del cajón, `b`):
  guardar (`ctrl+s`), abrir, renombrar (`r`) y borrar (`x` dos veces).
- CLI: `play` acepta URLs y `.m3u8`; nuevos `resolve [--json]` y `playlist
  list|show|create|add|remove|move|rename|delete|import|export`; `probe` muestra la versión de yt-dlp.

### Distribución
- El paquete de Nix lleva yt-dlp en el `PATH` de los dos binarios; `shell.nix` también.
- La entrada de escritorio admite los tipos MIME de playlists (`audio/x-mpegurl`…).

### Calidad
- `check-arch.sh` comprueba que solo `antea-ytdl` lanza procesos externos.
- Interfaz revisada contra DESIGN.md (agente amazona); 233 tests.

## [0.1.0] — 2026-12-22

Primera versión estable.

### Reproducción
- Reproductor nativo sobre libmpv con decodificación por hardware (`hwdec=auto-safe`) y render
  **zero-copy**: mpv dibuja directamente en el scene graph de Qt Quick (`mpv_render_context`).
  - Wayland: recibe el display nativo y usa VA-API sin copia.
  - X11: fuerza EGL para la misma interop.
- Arranque instantáneo: el archivo empieza a reproducirse antes de escanear su carpeta. Primer
  frame en ~220 ms en el hardware de referencia, igual con 1 que con 5000 archivos en la carpeta.
- Playlist de la carpeta con orden natural, avance automático y salto de archivos ilegibles.
- Resume: recuerda la posición de cada archivo (guardado con debounce, también al cerrar).
- Volumen y silencio que se conservan entre sesiones (`session.toml`).
- Pistas de audio, video y subtítulos; subtítulos externos con recarga en caliente al editarlos.
- Límites de memoria de mpv y caché de miniaturas con tope en bytes (LRU, en disco).

### Interfaz (Qt 6 / QML)
- Diseño de Antea: tema con la paleta del fondo de pantalla (antea-colors, en caliente), iconos
  SVG y controles propios.
- OSD con estado, barra de tiempo, volumen (rueda y silencio), lista, pistas y pantalla completa.
- Lista de la carpeta con miniaturas perezosas, panel de pistas y panel de ayuda (`?` / `F1`),
  todos manejables con el teclado (atajos vim).
- Avisos de reanudación y de errores de reproducción (crítico: no caduca).
- Inhibe el salvapantallas mientras reproduce: Wayland idle-inhibit, con respaldo por D-Bus.
- Interfaz en español e inglés (`language` en config.toml o `ANTEA_LANG`).
- Atajos configurables en `config.toml`, con recarga en caliente de la configuración.

### CLI (`antea-cli`)
- `play` (con o sin ventana, controlado por stdin), `tracks [--json]` y `probe`.

### Distribución
- Flake de Nix (`nix run`, `nix build`, paquete para NixOS/home-manager con entrada de escritorio).
- `scripts/install.sh` para otras distribuciones (`~/.local`).
- Licencia MIT o Apache-2.0, a elección.

### Calidad
- Arquitectura hexagonal verificada (`scripts/check-arch.sh`, `docs/audit.md`).
- Presupuestos de rendimiento (`docs/performance.md`) y QA de release (`docs/qa-v0.1.md`).
- Pruebas: 158 tests y `scripts/smoke-gui.sh`.
