# antea-player

Reproductor de video nativo y pequeño: `libmpv` decodifica en GPU y renderiza directo sobre
QML (zero-copy). Reglas de arquitectura y su verificación: [`docs/audit.md`](docs/audit.md) ·
rendimiento: [`docs/performance.md`](docs/performance.md) · QA: [`docs/qa-v0.2.md`](docs/qa-v0.2.md) (v0.1: [`qa-v0.1.md`](docs/qa-v0.1.md)) ·
cambios: [`CHANGELOG.md`](CHANGELOG.md).

## Estructura

| Crate | Paquete | Rol |
|---|---|---|
| `crates/core` | `antea-core` | Dominio, estado, puertos y casos de uso. Rust seguro y puro. |
| `crates/mpv-backend` | `antea-mpv-backend` | Adaptador `PlaybackEngine` sobre `libmpv` (único con FFI/`unsafe`). |
| `crates/storage` | `antea-storage` | Adaptador `MediaLibraryStore` / `ConfigStore` / `PlaylistStore` (disco, XDG, TOML, `.m3u8`). |
| `crates/ytdl` | `antea-ytdl` | Adaptador `MediaResolver` sobre yt-dlp (único que lanza procesos). |
| `crates/cli` | `antea-cli` (bin `antea-cli`) | Adaptador primario de terminal. |
| `crates/ui-qml` | `antea-ui-qml` (bin `antea-player`) | Adaptador primario Qt 6 + QML. |

Dependencias unidireccionales: `adapters -> core`, nunca al revés.

## Dependencias de sistema

- Rust estable (ver `rust-toolchain.toml`).
- **libmpv ≥ API 2.0** con cabeceras y `mpv.pc`, más `pkg-config`.
- **libclang** (lo usa `bindgen` para generar los bindings de libmpv).
- **Qt 6** (`Core`, `Gui`, `Qml`, `Quick`, `OpenGL`) con `qmake6` y un compilador C++17, para
  `crates/ui-qml` (cxx-qt localiza Qt con `qmake`; usa `QMAKE=/ruta/a/qmake6` si no está en el PATH).
  En ejecución, la GUI usa además los módulos QML `QtQuick.Controls`, `QtQuick.Layouts`,
  `QtQuick.Dialogs` y `QtQuick.Window`, el plugin de imágenes **SVG** (iconos) y, en Wayland,
  la plataforma **qtwayland**. Para no dejar que salte el salvapantallas reproduciendo se usa
  `wayland-client` + `wayland-protocols` (protocolo idle-inhibit; opcional: sin ellos se compila
  solo el respaldo por D-Bus).
- **yt-dlp** (opcional, en ejecución) para abrir videos en línea (YouTube y los demás sitios que
  admite). Sin él solo se abren enlaces directos a un archivo. El paquete de Nix ya lo incluye.

| Distro | Paquetes |
|---|---|
| Debian/Ubuntu | `libmpv-dev pkg-config libclang-dev qt6-base-dev qt6-declarative-dev qmake6 qt6-svg-dev qt6-wayland libwayland-dev wayland-protocols qml6-module-qtquick qml6-module-qtquick-window qml6-module-qtquick-controls qml6-module-qtquick-layouts qml6-module-qtquick-dialogs qml6-module-qtquick-templates qml6-module-qtqml-workerscript` (+ `yt-dlp`) |
| Fedora | `mpv-devel pkgconf clang-devel qt6-qtbase-devel qt6-qtdeclarative-devel qt6-qtsvg qt6-qtwayland` (+ `yt-dlp`) |
| Arch | `mpv pkgconf clang qt6-base qt6-declarative qt6-svg qt6-wayland` (+ `yt-dlp`) |
| NixOS / nix | `nix-shell` (usa el `shell.nix` del repositorio) |

En NixOS, todas las órdenes de compilación se ejecutan dentro de `nix-shell`
(p. ej. `nix-shell --run "cargo test --workspace"`). El `shell.nix` fusiona los módulos de Qt en
un único prefijo (`qt6.env`) para que `qmake` los encuentre.

La GUI fuerza el backend OpenGL de Qt Quick (mpv dibuja con OpenGL). Para comprobarlo:
`QT_FORCE_STDERR_LOGGING=1 QSG_INFO=1 cargo run -p antea-ui-qml` debe mostrar
`Creating QRhi with backend OpenGL`.

## Compilar e instalar

### NixOS / Nix (flake)

```sh
nix run .                          # prueba la GUI sin instalar (desde el repositorio)
nix run .#cli -- probe video.mkv   # la CLI
nix build                          # ./result/bin/{antea-player,antea-cli}
nix develop                        # entorno de desarrollo (equivale a nix-shell)
```

Para instalarlo de forma permanente, añade el flake a tu configuración:

```nix
# flake.nix del sistema: inputs.antea-player.url = "git+file:///ruta/a/antea-player";
# NixOS (configuration.nix):
environment.systemPackages = [ inputs.antea-player.packages.${pkgs.stdenv.hostPlatform.system}.default ];
# o home-manager:
home.packages = [ inputs.antea-player.packages.${pkgs.stdenv.hostPlatform.system}.default ];
```

El paquete trae la entrada de escritorio y el icono. NixOS y home-manager regeneran la caché de tipos
MIME, así que antea-player aparece en «Abrir con…». Con `nix profile add .` también se instala,
pero los gestores de archivos GTK no lo listarán en «Abrir con…»: ese perfil no genera la caché.

### Otras distribuciones

```sh
cargo build --release            # target/release/antea-player y target/release/antea-cli
./scripts/install.sh             # instala en ~/.local (--prefix DIR para otro prefijo)
./scripts/install.sh --uninstall # desinstala (conserva la configuración y el resume)
```

`install.sh` copia los dos binarios a `<prefijo>/bin`. También instala la entrada de escritorio
`antea-player.desktop` (tipos MIME de video habituales: aparece en «Abrir con…» del gestor de
archivos, sin cambiar la aplicación predeterminada) y el icono en `share/icons/hicolor`. En NixOS
es preferible el flake. Si se usa `install.sh`, hay que ejecutarlo dentro de `nix-shell`, que hace dos
cosas más:

- instala la GUI tras un *wrapper* que fija las rutas de plugins y módulos QML de Qt;
- registra *GC roots* en `<prefijo>/share/antea-player/gcroots`, para que `nix-collect-garbage` no
  borre las bibliotecas con las que se enlazó.

Binarios release (`lto = "thin"`, `strip = true`, enlazados dinámicamente con libmpv y Qt):
`antea-player` 5,3 MiB y `antea-cli` 3,8 MiB. Rendimiento medido en
[`docs/performance.md`](docs/performance.md).

## Uso

### GUI

```sh
antea-player [--config RUTA] [--no-resume] [--version] [ARCHIVO | PLAYLIST.m3u8 | URL]...
```

Al abrir un archivo empieza a reproducirlo enseguida. El resto de su carpeta se carga en segundo
plano como playlist. Si había un punto guardado, reanuda en él y muestra un aviso. También se
puede abrir con `ctrl+o` o arrastrando un archivo a la ventana. Con varios archivos a la vez, la
lista son solo ellos, en ese orden (en el cajón, `SELECCIÓN`). Al mover el ratón aparece el OSD:
reproducir y pausar, barra de tiempo, volumen (también con la rueda), lista, pistas y pantalla
completa.

**Selector de archivos.** Es el del escritorio (`xdg-desktop-portal`) y empieza en la carpeta del
video actual. Si no hay portal instalado, se usa el diálogo de Qt. Con portal se ignora
`QT_QPA_PLATFORMTHEME`.

**Videos en línea.** `ctrl+u` (o arrastrar el texto de una URL) abre una URL de YouTube o de otro
sitio que admita yt-dlp. Se resuelve antes de reproducir («Resolviendo…»): si es una playlist
remota, sus entradas forman la lista y se empieza por el video de la URL (`watch?v=…&list=…`).

**Playlists `.m3u8`.** Un `.m3u`/`.m3u8` (por argumento, `ctrl+o`, arrastre o «Abrir con») se
abre como lista y puede mezclar archivos locales y URLs; un manifiesto HLS se reproduce como un
stream. En el cajón de la lista (`tab`) se edita la lista actual y en su vista **Biblioteca**
(`b`) se guardan, abren, renombran y borran las listas propias.

| Tecla | Acción |
|---|---|
| `espacio` | Reproducir / pausar |
| `←` `→` · `h` `l` | Saltar 5 s atrás / adelante |
| `↑` `↓` · `k` `j` | Volumen ±5 |
| `n` / `p` | Siguiente / anterior de la playlist |
| `a` / `s` | Siguiente pista de audio / subtítulos |
| `tab` | Cajón de la lista (`j` `k` mover · `g` `G` primero/último · `enter` reproducir · `J` `K` reordenar · `d` quitar · `a` añadir URL · `o` añadir archivos · `tab`/`b` biblioteca) |
| `b` | Biblioteca de listas (`enter` abrir · `r` renombrar · `x` dos veces borrar) |
| `ctrl+s` | Guardar la lista en la biblioteca |
| `ctrl+u` | Abrir una URL |
| `t` | Panel de pistas (`tab` cambia de sección · `o` carga un subtítulo externo) |
| `f` · doble clic | Pantalla completa (`esc` sale) |
| `shift+r` | Volver al inicio tras reanudar |
| `q` | Salir (guarda el punto de reproducción) |

Con un panel abierto solo funcionan sus teclas: `q` o `esc` lo cierran. Los atajos se cambian en
`[keybindings]` de `config.toml` y se aplican en caliente.

La interfaz está en español e inglés: por defecto sigue el idioma del sistema (español si el locale
es español; si no, inglés). Para fijarlo, `language = "es"` o `"en"` en `config.toml`, o la variable
`ANTEA_LANG=es`.

### CLI

```sh
antea-cli play ARCHIVO…          # reproduce con ventana de mpv; órdenes por stdin (p, +, -, n, b, a, s, v N, q)
antea-cli play URL|LISTA.m3u8    # también URLs (resueltas con yt-dlp) y playlists
antea-cli --headless play ARCHIVO  # sin video ni audio (pruebas, scripts)
antea-cli tracks [--json] ARCHIVO  # lista las pistas
antea-cli probe ARCHIVO            # duración, pistas, hwdec, límites de memoria y versión de yt-dlp
antea-cli resolve [--json] URL     # lo que yt-dlp sabe de una URL (título, duración, entradas)
antea-cli playlist list|show N|create N [ITEM…]|add N ITEM…|remove N POS|move N DE A|rename A B|delete N|import ARCHIVO [N]|export N ARCHIVO
```

En `playlist`, cada `ITEM` es una ruta, un `.m3u8` (se sustituye por sus entradas) o una URL (se
resuelve con yt-dlp para el título; `--no-resolve` lo evita). Las posiciones empiezan en 1, como
las muestra `show`. Estos subcomandos no arrancan mpv.

Opciones globales: `--config RUTA`, `--no-resume`, `--headless`. Los diagnósticos van a stderr y su
nivel se controla con `ANTEA_LOG` (por ejemplo, `ANTEA_LOG=debug`).

### Archivos

| Qué | Dónde |
|---|---|
| Configuración | `$ANTEA_CONFIG_DIR/config.toml` o `$XDG_CONFIG_HOME/antea-player/config.toml` (por defecto `~/.config/antea-player/config.toml`; plantilla comentada en [`docs/config.example.toml`](docs/config.example.toml)). Se recarga en caliente |
| Puntos de reproducción | `$XDG_STATE_HOME/antea-player/resume.toml` (`~/.local/state/…`) |
| Biblioteca de playlists (`<nombre>.m3u8`) | `$XDG_DATA_HOME/antea-player/playlists` (`~/.local/share/…`) |
| Miniaturas (caché con tope LRU en bytes) | `$XDG_CACHE_HOME/antea-player/previews` (`~/.cache/…`) |
| Paleta del escritorio Antea (opcional, solo lectura) | `$XDG_CACHE_HOME/antea/colors/current.json`: los colores de la GUI siguen al fondo de pantalla |

## Comprobaciones (obligatorias en cada PR)

```sh
./scripts/check-arch.sh && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Antes de una release, además:

```sh
./scripts/smoke-gui.sh          # arranca la GUI (es y en): primer frame y sin avisos de QML
./scripts/i18n-update.sh        # traducción al inglés completa
./scripts/bench-startup.sh 10   # presupuestos de docs/performance.md
```

`scripts/check-arch.sh` falla si:

- `antea-core` depende de `libmpv*`, `cxx`, `cxx-qt*`, `clap` o `bindgen`;
- algún crate usa `ffmpeg-next`, `cpal` o `gstreamer`;
- aparece `unsafe` fuera de `crates/mpv-backend` (salvo la lista blanca del script);
- un bloque `unsafe` de `crates/mpv-backend` no va precedido de `// SAFETY:`;
- aparece `QImage` o `Vec<u8>` (sin marca `// arch-allow: not-frame`) en `crates/ui-qml`;
- se usa un canal no acotado;
- se lanza un proceso externo fuera de `crates/ytdl` (salvo `build.rs` y los tests de la CLI).

`clippy.toml` prohíbe además `tokio::sync::mpsc::unbounded_channel` y `std::sync::mpsc::channel`.

Convenciones de errores y logging: [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Licencia

A elección, [MIT](LICENSE-MIT) o [Apache-2.0](LICENSE-APACHE). Cambios por versión en
[`CHANGELOG.md`](CHANGELOG.md).
