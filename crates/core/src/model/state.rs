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
    /// Silencio.
    pub muted: bool,
    /// Pistas disponibles.
    pub tracks: Vec<TrackInfo>,
    /// Decodificador por hardware en uso (p. ej. `vaapi`), si hay alguno.
    pub hwdec_active: Option<String>,
    /// Pausa pedida al motor (independiente del archivo): mpv la conserva
    /// entre archivos, así que un `FileLoaded` en pausa no pasa a `Playing`.
    pub pause_requested: bool,
}

/// Preferencias que se conservan entre sesiones (no dependen del archivo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPrefs {
    /// Volumen `0..=100`.
    pub volume: u8,
    /// Silencio.
    #[serde(default)]
    pub muted: bool,
}

impl Default for SessionPrefs {
    fn default() -> Self {
        Self {
            volume: MAX_VOLUME,
            muted: false,
        }
    }
}

impl SessionPrefs {
    /// Preferencias actuales según el estado de reproducción.
    pub fn from_state(state: &PlaybackState) -> Self {
        Self {
            volume: state.volume.min(MAX_VOLUME),
            muted: state.muted,
        }
    }
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            status: Status::Idle,
            path: None,
            position: Duration::ZERO,
            duration: None,
            volume: MAX_VOLUME,
            muted: false,
            tracks: Vec::new(),
            hwdec_active: None,
            pause_requested: false,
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

    /// Pista a seleccionar al "pasar a la siguiente" de un tipo: el `id`
    /// siguiente al seleccionado, dando la vuelta. Para subtítulos, tras el
    /// último se desactivan (`Some(None)`). `None` si no hay pistas de ese tipo.
    pub fn next_track(&self, kind: TrackKind) -> Option<Option<i64>> {
        let ids: Vec<i64> = self.tracks_of(kind).map(|t| t.id).collect();
        if ids.is_empty() {
            return None;
        }
        let current = self.selected(kind).map(|t| t.id);
        let pos = current.and_then(|id| ids.iter().position(|&i| i == id));
        Some(match (pos, kind) {
            (None, _) => Some(ids[0]),
            (Some(p), _) if p + 1 < ids.len() => Some(ids[p + 1]),
            (Some(_), TrackKind::Sub) => None,
            (Some(_), _) => Some(ids[0]),
        })
    }

    /// Reductor puro: aplica un evento del motor al estado.
    pub fn apply(&mut self, event: &PlayerEvent) {
        match event {
            PlayerEvent::FileLoaded { path, duration } => {
                self.status = if self.pause_requested {
                    Status::Paused
                } else {
                    Status::Playing
                };
                self.path = Some(path.clone());
                self.position = Duration::ZERO;
                self.duration = *duration;
            }
            PlayerEvent::Position(position) => self.position = *position,
            PlayerEvent::Duration(duration) => self.duration = Some(*duration),
            PlayerEvent::Paused(paused) => {
                self.pause_requested = *paused;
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
            PlayerEvent::Muted(muted) => self.muted = *muted,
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
                    muted: self.muted,
                    pause_requested: self.pause_requested,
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
    fn next_track_cycles() {
        let mut s = PlaybackState {
            tracks: vec![
                track(1, TrackKind::Audio, true),
                track(2, TrackKind::Audio, false),
                track(5, TrackKind::Sub, false),
                track(6, TrackKind::Sub, true),
            ],
            ..PlaybackState::default()
        };
        assert_eq!(s.next_track(TrackKind::Audio), Some(Some(2)));
        assert_eq!(
            s.next_track(TrackKind::Sub),
            Some(None),
            "tras el último: desactivar"
        );
        assert_eq!(s.next_track(TrackKind::Video), None);
        s.tracks[1].selected = true;
        s.tracks[0].selected = false;
        assert_eq!(
            s.next_track(TrackKind::Audio),
            Some(Some(1)),
            "audio da la vuelta"
        );
        s.tracks[3].selected = false;
        assert_eq!(
            s.next_track(TrackKind::Sub),
            Some(Some(5)),
            "sin selección: el primero"
        );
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
    fn pause_before_load_survives_file_loaded() {
        // mpv arranca en pausa (o el usuario pausó antes de pasar al siguiente).
        let mut s = PlaybackState::default();
        s.apply(&PlayerEvent::Paused(true));
        assert_eq!(s.status, Status::Idle);
        s.apply(&PlayerEvent::FileLoaded {
            path: "/v/b.mkv".into(),
            duration: None,
        });
        assert_eq!(s.status, Status::Paused);
        s.apply(&PlayerEvent::Paused(false));
        assert_eq!(s.status, Status::Playing);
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
        s.apply(&PlayerEvent::Muted(true));
        assert!(s.muted);
        s.apply(&PlayerEvent::Shutdown);
        assert_eq!(
            s,
            PlaybackState {
                volume: 30,
                muted: true,
                ..PlaybackState::default()
            }
        );
    }
}
