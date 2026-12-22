use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{TrackInfo, TrackKind, MAX_VOLUME};

/// Destino de un salto.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SeekTarget {
    /// Posición absoluta desde el inicio.
    Absolute(Duration),
    /// Desplazamiento relativo en segundos (negativo = hacia atrás).
    Relative(f64),
}

/// Orden enviada al motor de reproducción.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlayerCommand {
    /// Cargar y reproducir un archivo (reemplaza al actual).
    Load(PathBuf),
    /// Reanudar.
    Play,
    /// Pausar.
    Pause,
    /// Alternar pausa.
    PlayPause,
    /// Saltar.
    Seek(SeekTarget),
    /// Fijar volumen `0..=100` (usar [`PlayerCommand::set_volume`] para acotar).
    SetVolume(u8),
    /// Silenciar (`true`) o quitar el silencio.
    SetMute(bool),
    /// Alternar el silencio.
    ToggleMute,
    /// Seleccionar pista; `id: None` la desactiva (p. ej. sin subtítulos).
    SelectTrack {
        /// Tipo de pista.
        kind: TrackKind,
        /// Pista a seleccionar o `None` para desactivar.
        id: Option<i64>,
    },
    /// Añadir un subtítulo externo.
    LoadExternalSub(PathBuf),
    /// Recargar los subtítulos externos (tras cambiar en disco).
    ReloadSubs,
    /// Aplicar opciones del motor en caliente (`clave = valor`).
    ApplyOptions(BTreeMap<String, String>),
    /// Detener la reproducción.
    Stop,
}

impl PlayerCommand {
    /// `SetVolume` acotado a `0..=100` a partir de cualquier entero
    /// (útil para pasos relativos: `set_volume(actual as i32 - 5)`).
    pub fn set_volume(level: i32) -> Self {
        Self::SetVolume(clamp_volume(level))
    }

    /// Normaliza argumentos fuera de dominio: volumen > 100 → 100 y saltos
    /// relativos no finitos → 0. Los motores deben aplicarlo antes de ejecutar.
    pub fn normalized(self) -> Self {
        match self {
            Self::SetVolume(v) => Self::SetVolume(v.min(MAX_VOLUME)),
            Self::Seek(SeekTarget::Relative(s)) if !s.is_finite() => {
                Self::Seek(SeekTarget::Relative(0.0))
            }
            other => other,
        }
    }
}

/// Acota un nivel de volumen a `0..=100`.
pub fn clamp_volume(level: i32) -> u8 {
    u8::try_from(level.clamp(0, i32::from(MAX_VOLUME))).unwrap_or(MAX_VOLUME)
}

/// Motivo de fin de archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EndReason {
    /// Se llegó al final del archivo.
    Eof,
    /// Se detuvo o reemplazó (p. ej. al cargar otro archivo).
    Stop,
    /// El motor se está cerrando.
    Quit,
    /// Error de reproducción.
    Error,
    /// El archivo redirigió a otro (p. ej. una playlist).
    Redirect,
}

/// Evento emitido por el motor de reproducción.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerEvent {
    /// Archivo cargado y listo; `path` es la misma ruta enviada en `Load`.
    FileLoaded {
        /// Ruta cargada.
        path: PathBuf,
        /// Duración, si ya se conoce.
        duration: Option<Duration>,
    },
    /// Posición actual (alta frecuencia).
    Position(Duration),
    /// Duración conocida o actualizada.
    Duration(Duration),
    /// Cambio de pausa.
    Paused(bool),
    /// Cambio de volumen.
    Volume(u8),
    /// Cambio de silencio.
    Muted(bool),
    /// Nueva lista de pistas.
    TracksChanged(Vec<TrackInfo>),
    /// Cambio del decodificador por hardware activo.
    HwdecChanged(Option<String>),
    /// Fin de archivo.
    EndOfFile {
        /// Motivo.
        reason: EndReason,
    },
    /// Error no fatal del motor.
    Error(String),
    /// El motor se cerró; siempre es el último evento.
    Shutdown,
}

impl PlayerEvent {
    /// `true` salvo para [`PlayerEvent::Position`], el único de alta frecuencia.
    pub fn is_discrete(&self) -> bool {
        !matches!(self, Self::Position(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_volume_clamps() {
        assert_eq!(PlayerCommand::set_volume(-20), PlayerCommand::SetVolume(0));
        assert_eq!(PlayerCommand::set_volume(55), PlayerCommand::SetVolume(55));
        assert_eq!(
            PlayerCommand::set_volume(130),
            PlayerCommand::SetVolume(100)
        );
        assert_eq!(
            PlayerCommand::set_volume(i32::MAX),
            PlayerCommand::SetVolume(100)
        );
    }

    #[test]
    fn normalized_fixes_out_of_range() {
        assert_eq!(
            PlayerCommand::SetVolume(200).normalized(),
            PlayerCommand::SetVolume(100)
        );
        assert_eq!(
            PlayerCommand::Seek(SeekTarget::Relative(f64::NAN)).normalized(),
            PlayerCommand::Seek(SeekTarget::Relative(0.0))
        );
        assert_eq!(PlayerCommand::Play.normalized(), PlayerCommand::Play);
    }

    #[test]
    fn only_position_is_high_frequency() {
        assert!(!PlayerEvent::Position(Duration::ZERO).is_discrete());
        assert!(PlayerEvent::Paused(true).is_discrete());
    }
}
