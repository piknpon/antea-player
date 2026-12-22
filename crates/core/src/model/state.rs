use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{TrackInfo, TrackKind};

/// Volumen máximo admitido por el dominio.
pub const MAX_VOLUME: u8 = 100;

/// Estado de alto nivel de la reproducción.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Sin archivo cargado.
    #[default]
    Idle,
    /// Cargando un archivo.
    Loading,
    /// Reproduciendo.
    Playing,
    /// En pausa.
    Paused,
    /// El archivo terminó.
    Ended,
}

/// Instantánea del estado de reproducción, derivada de los [`PlayerEvent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackState {
    /// Estado de alto nivel.
    pub status: Status,
    /// Archivo al que se refiere este estado (el de `FileLoaded`).
    pub path: Option<PathBuf>,
    /// Posición actual.
    pub position: Duration,
    /// Duración, si se conoce.
    pub duration: Option<Duration>,
    /// Volumen `0..=100`.
    pub volume: u8,
    /// Pistas disponibles.
    pub tracks: Vec<TrackInfo>,
    /// Decodificador por hardware en uso (p. ej. `vaapi`), si hay alguno.
    pub hwdec_active: Option<String>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            status: Status::Idle,
            path: None,
            position: Duration::ZERO,
            duration: None,
            volume: MAX_VOLUME,
            tracks: Vec::new(),
            hwdec_active: None,
        }
    }
}

impl PlaybackState {
    /// Pistas de un tipo, en el orden del motor.
    pub fn tracks_of(&self, kind: TrackKind) -> impl Iterator<Item = &TrackInfo> + '_ {
        self.tracks.iter().filter(move |t| t.kind == kind)
    }

    /// Pista seleccionada de un tipo, si la hay.
    pub fn selected(&self, kind: TrackKind) -> Option<&TrackInfo> {
        self.tracks_of(kind).find(|t| t.selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, kind: TrackKind, selected: bool) -> TrackInfo {
        TrackInfo {
            selected,
            ..TrackInfo::new(id, kind)
        }
    }

    #[test]
    fn tracks_of_and_selected() {
        let s = PlaybackState {
            tracks: vec![
                track(1, TrackKind::Video, true),
                track(1, TrackKind::Audio, false),
                track(2, TrackKind::Audio, true),
                track(1, TrackKind::Sub, false),
            ],
            ..PlaybackState::default()
        };
        let audio: Vec<i64> = s.tracks_of(TrackKind::Audio).map(|t| t.id).collect();
        assert_eq!(audio, [1, 2]);
        assert_eq!(s.selected(TrackKind::Audio).map(|t| t.id), Some(2));
        assert_eq!(s.selected(TrackKind::Video).map(|t| t.id), Some(1));
        assert!(s.selected(TrackKind::Sub).is_none());
    }

    #[test]
    fn default_state_is_idle_at_full_volume() {
        let s = PlaybackState::default();
        assert_eq!(s.status, Status::Idle);
        assert_eq!(s.volume, MAX_VOLUME);
        assert_eq!(s.position, Duration::ZERO);
    }
}
