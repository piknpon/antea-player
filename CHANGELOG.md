# Changelog

Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/); versiones según
[SemVer](https://semver.org/lang/es/).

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
