//! Errores de la CLI y códigos de salida.

use std::fmt;
use std::process::ExitCode;

/// Códigos de salida de `antea-cli`.
///
/// | Código | Significado |
/// |---|---|
/// | 0 | Éxito |
/// | 1 | Error durante la ejecución (archivo ilegible, E/S…) |
/// | 2 | Uso incorrecto (argumentos; lo emite `clap`) |
/// | 3 | Configuración inválida |
/// | 4 | No se pudo iniciar o controlar mpv |
/// | 5 | Tiempo de espera agotado |
/// | 130 | Interrumpido (Ctrl-C) |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Failure = 1,
    Config = 3,
    Engine = 4,
    // TEMPORAL: lo usa `tracks` (T04-02).
    #[allow(dead_code)]
    Timeout = 5,
    Interrupted = 130,
}

/// Error que termina la CLI con un código concreto.
#[derive(Debug)]
pub struct CliError {
    pub code: Code,
    pub message: String,
}

impl CliError {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(self.code as u8)
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<antea_core::Error> for CliError {
    fn from(err: antea_core::Error) -> Self {
        use antea_core::Error as E;
        let code = match err {
            E::Engine(_) | E::EngineBusy | E::EngineClosed | E::EventsAlreadyTaken => Code::Engine,
            E::Config(_) => Code::Config,
            _ => Code::Failure,
        };
        Self::new(code, err.to_string())
    }
}

impl From<antea_storage::Error> for CliError {
    fn from(err: antea_storage::Error) -> Self {
        let code = match err {
            antea_storage::Error::Parse { .. } => Code::Config,
            _ => Code::Failure,
        };
        Self::new(code, err.to_string())
    }
}

pub type CliResult<T> = Result<T, CliError>;
