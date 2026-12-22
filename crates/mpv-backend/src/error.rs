//! Errores del adaptador `libmpv`.

/// Error del adaptador `libmpv`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// `libmpv` devolvió un código de error.
    #[error("libmpv falló en `{context}`: {message} (código {code})")]
    Mpv {
        /// Operación que falló (p. ej. `mpv_initialize`).
        context: &'static str,
        /// Código negativo `mpv_error`.
        code: i32,
        /// Texto de `mpv_error_string`.
        message: String,
    },
    /// La cola acotada de comandos está llena.
    #[error("cola de comandos de mpv llena")]
    Busy,
    /// El handle de mpv ya se destruyó.
    #[error("el handle de mpv está cerrado")]
    Closed,
}

/// Resultado con el [`Error`] del adaptador.
pub type Result<T> = std::result::Result<T, Error>;

impl From<Error> for antea_core::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::Busy => antea_core::Error::EngineBusy,
            Error::Closed => antea_core::Error::EngineClosed,
            other => antea_core::Error::Engine(other.to_string()),
        }
    }
}
