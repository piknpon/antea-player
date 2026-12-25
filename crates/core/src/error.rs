//! Errores de dominio de `antea-core`.
//!
//! No envuelven tipos externos (`std::io::Error`, códigos de `libmpv`, …): los
//! adaptadores los convierten en variantes de dominio con un mensaje legible.

/// Error de dominio de antea-player.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// La cola acotada de comandos del motor está llena; reintentar más tarde.
    #[error("el motor de reproducción está ocupado (cola de comandos llena)")]
    EngineBusy,
    /// El motor ya se cerró y no acepta más comandos.
    #[error("el motor de reproducción está cerrado")]
    EngineClosed,
    /// Fallo reportado por el motor de reproducción.
    #[error("error del motor de reproducción: {0}")]
    Engine(String),
    /// El receptor de eventos del motor ya fue tomado por otro consumidor.
    #[error("el stream de eventos del motor ya fue tomado")]
    EventsAlreadyTaken,
    /// Fallo de entrada/salida reportado por un adaptador.
    #[error("error de E/S: {0}")]
    Io(String),
    /// El recurso solicitado no existe.
    #[error("no encontrado: {0}")]
    NotFound(String),
    /// Configuración inválida o ilegible.
    #[error("configuración no válida: {0}")]
    Config(String),
    /// Argumento fuera de dominio.
    #[error("entrada no válida: {0}")]
    InvalidInput(String),
    /// La operación se canceló antes de completarse.
    #[error("operación cancelada")]
    Cancelled,
    /// No hay herramienta para resolver URLs (p. ej. falta yt-dlp).
    #[error("no se pueden abrir URLs: no hay resolvedor disponible (¿está instalado yt-dlp?)")]
    ResolverUnavailable,
    /// No se pudo resolver una URL (no soportada, privada, sin red…).
    #[error("no se pudo resolver la URL: {0}")]
    Resolve(String),
    /// Playlist no válida (p. ej. un manifiesto HLS abierto como playlist).
    #[error("playlist no válida: {0}")]
    Playlist(String),
}

/// Resultado con el [`Error`] de dominio.
pub type Result<T> = std::result::Result<T, Error>;
