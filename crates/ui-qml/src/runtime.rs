//! Runtime de `tokio` en hilos propios (`antea-tokio`), nunca en el de Qt (§3).

use std::time::Duration;

use tokio::runtime::{Handle, Runtime};

/// Runtime de la GUI. El hilo de Qt solo conserva el `Handle` para lanzar
/// tareas; jamás hace `block_on` ni ejecuta tareas.
pub struct AppRuntime {
    runtime: Runtime,
}

impl AppRuntime {
    pub fn new() -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("antea-tokio")
            .enable_all()
            .build()?;
        Ok(Self { runtime })
    }

    pub fn handle(&self) -> Handle {
        self.runtime.handle().clone()
    }

    /// Cierra el runtime sin esperar indefinidamente a tareas bloqueantes.
    pub fn shutdown(self) {
        self.runtime.shutdown_timeout(Duration::from_millis(500));
    }
}
