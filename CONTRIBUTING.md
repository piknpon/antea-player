# Contribuir a antea-player

Antes de abrir un PR:

```sh
./scripts/check-arch.sh && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Ramas: `main` es la versión estable (cada release lleva su etiqueta, p. ej. `v0.1.0`) y el trabajo
se hace en `dev`. Un PR por tarea, contra `dev`.

## Convenciones

### Errores

- Cada crate de biblioteca expone `pub enum Error` (con `thiserror`) y
  `pub type Result<T> = std::result::Result<T, Error>` en su raíz.
- `antea-core` define **solo errores de dominio**: nunca envuelve tipos externos
  (`std::io::Error`, códigos `mpv_error`, errores de `toml`, …). Las variantes llevan un
  `String` descriptivo (`Error::Io(String)`, `Error::Engine(String)`, …).
- Los adaptadores tienen errores ricos (con `#[source]`) e implementan
  `From<adaptador::Error> for antea_core::Error`, de modo que la conversión ocurre en el
  borde y ningún tipo de `libmpv` llega a `core` (§2, §4).
- Los binarios (`antea-cli`, `antea-player`) pueden usar `Box<dyn Error>` o equivalente
  en `main`.

### Logging

- Las bibliotecas usan solo la fachada `tracing` (`tracing::debug!`, `warn!`, …); nunca
  inicializan un suscriptor.
- `tracing-subscriber` se inicializa **únicamente** en `crates/cli` y `crates/ui-qml`, con
  `EnvFilter` leído de la variable `ANTEA_LOG` (por defecto `warn`), escribiendo en `stderr`:

  ```sh
  ANTEA_LOG=debug cargo run -p antea-cli -- --help
  ANTEA_LOG=antea_core=trace,antea_mpv_backend=debug cargo run -p antea-cli
  ```

- Nada de `println!` para diagnósticos en bibliotecas.
- Niveles: `error` = fallo que el usuario nota; `warn` = degradación recuperable;
  `info` = hitos (archivo abierto, config recargada); `debug` = flujo interno;
  `trace` = alta frecuencia (posición, eventos de mpv).

### Concurrencia

- Canales siempre acotados (`mpsc::channel(N)`, `watch`, `oneshot`); `clippy.toml` prohíbe
  `unbounded_channel` y `std::sync::mpsc::channel`.
- Nunca se mantiene un `std::sync::Mutex` bloqueado a través de un `.await`.
- Las tareas en segundo plano reciben un `CancellationToken` hijo del servicio dueño.
