use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{EndReason, PlayerEvent, TrackInfo, TrackKind};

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

    /// Reductor puro: aplica un evento del motor al estado.
    pub fn apply(&mut self, event: &PlayerEvent) {
        match event {
            PlayerEvent::FileLoaded { path, duration } => {
                self.status = Status::Playing;
                self.path = Some(path.clone());
                self.position = Duration::ZERO;
                self.duration = *duration;
            }
            PlayerEvent::Position(position) => self.position = *position,
            PlayerEvent::Duration(duration) => self.duration = Some(*duration),
            PlayerEvent::Paused(paused) => {
                if matches!(
                    self.status,
                    Status::Playing | Status::Paused | Status::Loading
                ) {
                    self.status = if *paused {
                        Status::Paused
                    } else {
                        Status::Playing
                    };
                }
            }
            PlayerEvent::Volume(volume) => self.volume = (*volume).min(MAX_VOLUME),
            PlayerEvent::TracksChanged(tracks) => self.tracks.clone_from(tracks),
            PlayerEvent::HwdecChanged(hwdec) => self.hwdec_active.clone_from(hwdec),
            PlayerEvent::EndOfFile { reason } => {
                self.status = Status::Ended;
                // Fin natural: la posición queda al final aunque el último
                // `Position` coalescido llegara un poco antes.
                if *reason == EndReason::Eof {
                    if let Some(duration) = self.duration {
                        self.position = duration;
                    }
                }
            }
            PlayerEvent::Error(_) => {}
            PlayerEvent::Shutdown => {
                *self = Self {
                    volume: self.volume,
                    ..Self::default()
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn track(id: i64, kind: TrackKind, selected: bool) -> TrackInfo {
        TrackInfo {
            selected,
            ..TrackInfo::new(id, kind)
        }
    }

    fn loaded() -> PlaybackState {
        let mut s = PlaybackState::default();
        s.apply(&PlayerEvent::FileLoaded {
            path: "/v/a.mkv".into(),
            duration: Some(secs(100)),
        });
        s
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
    fn file_loaded_starts_playing() {
        let s = loaded();
        assert_eq!(s.status, Status::Playing);
        assert_eq!(s.path.as_deref(), Some(std::path::Path::new("/v/a.mkv")));
        assert_eq!(s.duration, Some(secs(100)));
        assert_eq!(s.position, Duration::ZERO);
    }

    #[test]
    fn paused_toggles_status() {
        let mut s = loaded();
        s.apply(&PlayerEvent::Paused(true));
        assert_eq!(s.status, Status::Paused);
        s.apply(&PlayerEvent::Paused(false));
        assert_eq!(s.status, Status::Playing);
    }

    #[test]
    fn paused_is_ignored_when_idle() {
        let mut s = PlaybackState::default();
        s.apply(&PlayerEvent::Paused(true));
        assert_eq!(s.status, Status::Idle);
    }

    #[test]
    fn end_of_file_ends() {
        let mut s = loaded();
        s.apply(&PlayerEvent::Position(secs(98)));
        s.apply(&PlayerEvent::EndOfFile {
            reason: EndReason::Eof,
        });
        assert_eq!(s.status, Status::Ended);
        assert_eq!(s.position, secs(100));
    }

    #[test]
    fn stop_keeps_position() {
        let mut s = loaded();
        s.apply(&PlayerEvent::Position(secs(40)));
        s.apply(&PlayerEvent::EndOfFile {
            reason: EndReason::Stop,
        });
        assert_eq!(s.status, Status::Ended);
        assert_eq!(s.position, secs(40));
    }

    #[test]
    fn tracks_changed_replaces_tracks() {
        let mut s = loaded();
        s.apply(&PlayerEvent::TracksChanged(vec![track(
            1,
            TrackKind::Audio,
            true,
        )]));
        s.apply(&PlayerEvent::TracksChanged(vec![track(
            7,
            TrackKind::Sub,
            false,
        )]));
        assert_eq!(s.tracks, vec![track(7, TrackKind::Sub, false)]);
    }

    #[test]
    fn scalar_events() {
        let mut s = loaded();
        s.apply(&PlayerEvent::Position(secs(5)));
        s.apply(&PlayerEvent::Duration(secs(120)));
        s.apply(&PlayerEvent::Volume(250));
        s.apply(&PlayerEvent::HwdecChanged(Some("vaapi".into())));
        assert_eq!(s.position, secs(5));
        assert_eq!(s.duration, Some(secs(120)));
        assert_eq!(s.volume, MAX_VOLUME);
        assert_eq!(s.hwdec_active.as_deref(), Some("vaapi"));
    }

    #[test]
    fn shutdown_resets_but_keeps_volume() {
        let mut s = loaded();
        s.apply(&PlayerEvent::Volume(30));
        s.apply(&PlayerEvent::Shutdown);
        assert_eq!(
            s,
            PlaybackState {
                volume: 30,
                ..PlaybackState::default()
            }
        );
    }
}
