//! Utilidades internas de sincronización.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Bloquea un `Mutex` ignorando el envenenamiento: el estado protegido siempre
/// queda consistente porque ninguna sección crítica entra en pánico a medias.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
