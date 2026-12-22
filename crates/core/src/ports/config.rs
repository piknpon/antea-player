use tokio::sync::watch;

use crate::config::Config;

/// Configuración con recarga reactiva.
pub trait ConfigStore: Send + Sync {
    /// Configuración vigente.
    fn current(&self) -> Config;

    /// Suscripción a cambios: cada recarga válida publica la nueva `Config`.
    fn watch(&self) -> watch::Receiver<Config>;
}
