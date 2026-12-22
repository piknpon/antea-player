//! Inicialización de trazas para el binario (solo binarios inicializan `tracing`).

use tracing_subscriber::EnvFilter;

/// Variable de entorno con el filtro de trazas (sintaxis `EnvFilter`).
pub const LOG_ENV: &str = "ANTEA_LOG";

/// Instala el suscriptor global; por defecto solo `warn`. Escribe en `stderr`
/// e incluye el nombre del hilo (para verificar los dominios de hilos).
pub fn init() {
    let filter = EnvFilter::try_from_env(LOG_ENV).unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(true)
        .with_thread_names(true)
        .init();
}
