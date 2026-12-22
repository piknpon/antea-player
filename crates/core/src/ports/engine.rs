use tokio::sync::mpsc;

use crate::model::{PlayerCommand, PlayerEvent};
use crate::Result;

/// Capacidad recomendada de la cola de comandos de un motor.
pub const DEFAULT_COMMAND_CAPACITY: usize = 64;
/// Capacidad recomendada del canal de eventos de un motor.
pub const DEFAULT_EVENT_CAPACITY: usize = 256;

/// Contrato mínimo del motor de reproducción.
///
/// **Decisión sobre el stream de eventos:** hay un único receptor acotado que
/// se toma una sola vez con [`PlaybackEngine::take_events`]. El estado derivado
/// se reparte después con `tokio::sync::watch` (ver
/// [`crate::coalesce::spawn_coalesced`]), de modo que la UI nunca consume el
/// stream crudo de alta frecuencia.
///
/// # Garantías que debe cumplir toda implementación
///
/// - [`send`](PlaybackEngine::send) **no bloquea** el hilo llamante: encola en
///   un canal acotado o usa la API asíncrona del motor. Si la cola está llena
///   devuelve [`Error::EngineBusy`](crate::Error::EngineBusy); si el motor se
///   cerró, [`Error::EngineClosed`](crate::Error::EngineClosed). Puede llamarse
///   desde cualquier hilo, incluido el de UI.
/// - Los comandos se ejecutan en el orden en que se enviaron. El motor aplica
///   [`PlayerCommand::normalized`] antes de ejecutarlos.
/// - Los eventos se entregan en el orden en que ocurrieron.
/// - Los eventos discretos ([`PlayerEvent::is_discrete`]) nunca se descartan;
///   [`PlayerEvent::Position`] sí puede descartarse si el canal está lleno.
/// - `FileLoaded.path` es exactamente la ruta recibida en `Load`.
/// - [`PlayerEvent::Shutdown`] es el último evento; después el canal se cierra.
pub trait PlaybackEngine: Send + Sync {
    /// Encola un comando sin bloquear.
    fn send(&self, cmd: PlayerCommand) -> Result<()>;

    /// Toma el receptor de eventos (acotado). La segunda llamada devuelve
    /// [`Error::EventsAlreadyTaken`](crate::Error::EventsAlreadyTaken).
    fn take_events(&self) -> Result<mpsc::Receiver<PlayerEvent>>;
}
