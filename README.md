# antea-player

Reproductor de video nativo y pequeño: `libmpv` decodifica en GPU y renderiza directo sobre
QML (zero-copy). Especificación: [`docs/base/antea-player.md`](docs/base/antea-player.md) ·
Plan de tareas: [`docs/task/README.md`](docs/task/README.md).

## Estructura

| Crate | Paquete | Rol |
|---|---|---|
| `crates/core` | `antea-core` | Dominio, estado, puertos y casos de uso. Rust seguro y puro. |
| `crates/mpv-backend` | `antea-mpv-backend` | Adaptador `PlaybackEngine` sobre `libmpv` (único con FFI/`unsafe`). |
| `crates/storage` | `antea-storage` | Adaptador `MediaLibraryStore` / `ConfigStore` (disco, XDG, TOML). |
| `crates/cli` | `antea-cli` (bin `antea-cli`) | Adaptador primario de terminal. |
| `crates/ui-qml` | `antea-ui-qml` (bin `antea-player`) | Adaptador primario Qt 6 + QML. |

Dependencias unidireccionales: `adapters -> core`, nunca al revés.

## Comprobaciones (obligatorias en cada PR)

```sh
./scripts/check-arch.sh && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

`scripts/check-arch.sh` falla si:

- `antea-core` depende de `libmpv*`, `cxx`, `cxx-qt*`, `clap` o `bindgen`;
- algún crate usa `ffmpeg-next`, `cpal` o `gstreamer`;
- aparece `unsafe` fuera de `crates/mpv-backend` (salvo la lista blanca del script);
- un bloque `unsafe` de `crates/mpv-backend` no va precedido de `// SAFETY:`;
- aparece `QImage` o `Vec<u8>` (sin marca `// arch-allow: not-frame`) en `crates/ui-qml`;
- se usa un canal no acotado.

`clippy.toml` prohíbe además `tokio::sync::mpsc::unbounded_channel` y `std::sync::mpsc::channel`.

Convenciones de errores y logging: [`CONTRIBUTING.md`](CONTRIBUTING.md).
