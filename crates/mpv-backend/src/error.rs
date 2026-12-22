//! Errores del adaptador `libmpv`.

/// Error del adaptador `libmpv`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// `libmpv` devolvió un código de error.
    #[error("libmpv falló en `{context}`: {message} (código {code})")]
    Mpv {
        /// Operación que falló (p. ej. `mpv_set_option_string(vo=foo)`).
        context: String,
        /// Código negativo `mpv_error`.
        code: i32,
        /// Texto de `mpv_error_string`.
        message: String,
    },
    /// `mpv_create` devolvió NULL (sin memoria).
    #[error("no se pudo crear el handle de mpv")]
    Create,
    /// Un argumento contiene un byte NUL y no puede pasarse a C.
    #[error("argumento no válido para libmpv: {0}")]
    InvalidArgument(String),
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
            Error::InvalidArgument(msg) => antea_core::Error::InvalidInput(msg),
            other => antea_core::Error::Engine(other.to_string()),
        }
    }
}
