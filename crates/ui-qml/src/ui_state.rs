//! Estado que la UI muestra y cálculo de cambios con control de frecuencia
//! (anti-spam a QML, §3): `position` como mucho cada 100 ms; el resto de
//! campos (eventos discretos) de inmediato.

use std::time::{Duration, Instant};

use antea_core::model::{MediaItem, PlaybackState, Status};

/// Intervalo mínimo entre actualizaciones de `position` hacia QML.
pub const POSITION_INTERVAL: Duration = Duration::from_millis(100);
/// Un salto de posición así se trata como *seek* y se envía ya.
const JUMP: f64 = 1.0;

/// Valores de las propiedades del `PlayerController`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UiState {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: i32,
    pub muted: bool,
    pub title: String,
    pub hwdec: String,
    pub status: i32,
}

impl UiState {
    pub fn from_playback(s: &PlaybackState) -> Self {
        Self {
            position: s.position.as_secs_f64(),
            duration: s.duration.map_or(0.0, |d| d.as_secs_f64()),
            paused: s.status == Status::Paused,
            volume: i32::from(s.volume),
            muted: s.muted,
            title: s
                .path
                .clone()
                .map(|p| MediaItem::from_path(p).display_title().into_owned())
                .unwrap_or_default(),
            hwdec: s.hwdec_active.clone().unwrap_or_else(|| "no".into()),
            status: status_code(s.status),
        }
    }
}

/// `Status` → entero para QML (0 inactivo, 1 cargando, 2 reproduciendo,
/// 3 en pausa, 4 terminado).
pub fn status_code(status: Status) -> i32 {
    match status {
        Status::Idle => 0,
        Status::Loading => 1,
        Status::Playing => 2,
        Status::Paused => 3,
        Status::Ended => 4,
    }
}

/// Campos que cambiaron (solo esos se envían al hilo de Qt).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UiDiff {
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub paused: Option<bool>,
    pub volume: Option<i32>,
    pub muted: Option<bool>,
    pub title: Option<String>,
    pub hwdec: Option<String>,
    pub status: Option<i32>,
}

impl UiDiff {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Recuerda lo último enviado a QML y decide qué enviar.
#[derive(Debug, Default)]
pub struct UiSync {
    sent: UiState,
    last_position_at: Option<Instant>,
    /// Posición retenida por el límite de frecuencia.
    pending_position: Option<f64>,
}

impl UiSync {
    /// Cambios respecto a lo último enviado. `position` se retiene si llegó
    /// hace menos de [`POSITION_INTERVAL`], salvo que acompañe a un evento
    /// discreto o sea un salto.
    pub fn diff(&mut self, next: &UiState, now: Instant) -> UiDiff {
        let mut diff = UiDiff {
            duration: (next.duration != self.sent.duration).then_some(next.duration),
            paused: (next.paused != self.sent.paused).then_some(next.paused),
            volume: (next.volume != self.sent.volume).then_some(next.volume),
            muted: (next.muted != self.sent.muted).then_some(next.muted),
            title: (next.title != self.sent.title).then(|| next.title.clone()),
            hwdec: (next.hwdec != self.sent.hwdec).then(|| next.hwdec.clone()),
            status: (next.status != self.sent.status).then_some(next.status),
            position: None,
        };
        if next.position != self.sent.position {
            let discrete = !diff.is_empty();
            let jump = (next.position - self.sent.position).abs() >= JUMP;
            let due = self
                .last_position_at
                .is_none_or(|at| now.saturating_duration_since(at) >= POSITION_INTERVAL);
            if discrete || jump || due {
                diff.position = Some(next.position);
                self.last_position_at = Some(now);
                self.pending_position = None;
            } else {
                self.pending_position = Some(next.position);
            }
        }
        self.record(&diff);
        diff
    }

    /// Instante en que puede enviarse la posición retenida, si la hay.
    pub fn pending_deadline(&self) -> Option<Instant> {
        self.pending_position?;
        Some(
            self.last_position_at
                .map_or_else(Instant::now, |at| at + POSITION_INTERVAL),
        )
    }

    /// Envía la posición retenida (al vencer [`pending_deadline`](Self::pending_deadline)).
    pub fn flush(&mut self, now: Instant) -> UiDiff {
        let Some(position) = self.pending_position.take() else {
            return UiDiff::default();
        };
        self.last_position_at = Some(now);
        let diff = UiDiff {
            position: Some(position),
            ..UiDiff::default()
        };
        self.record(&diff);
        diff
    }

    fn record(&mut self, diff: &UiDiff) {
        let s = &mut self.sent;
        if let Some(v) = diff.position {
            s.position = v;
        }
        if let Some(v) = diff.duration {
            s.duration = v;
        }
        if let Some(v) = diff.paused {
            s.paused = v;
        }
        if let Some(v) = diff.volume {
            s.volume = v;
        }
        if let Some(v) = diff.muted {
            s.muted = v;
        }
        if let Some(v) = &diff.title {
            s.title.clone_from(v);
        }
        if let Some(v) = &diff.hwdec {
            s.hwdec.clone_from(v);
        }
        if let Some(v) = diff.status {
            s.status = v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pos: f64) -> UiState {
        UiState {
            position: pos,
            ..UiState::default()
        }
    }

    #[test]
    fn position_is_limited_to_ten_per_second() {
        let mut sync = UiSync::default();
        let t0 = Instant::now();
        let sent = (0..100u64)
            .filter(|i| {
                let now = t0 + Duration::from_millis(i * 10);
                sync.diff(&at(*i as f64 * 0.01), now).position.is_some()
            })
            .count();
        assert!(sent <= 11, "{sent} actualizaciones en 1 s");
        assert!(sync.pending_deadline().is_some());
        assert_eq!(sync.flush(t0 + Duration::from_secs(2)).position, Some(0.99));
    }

    #[test]
    fn discrete_changes_are_immediate_and_carry_position() {
        let mut sync = UiSync::default();
        let t0 = Instant::now();
        sync.diff(&at(1.0), t0);
        let paused = UiState {
            position: 1.05,
            paused: true,
            status: 3,
            ..UiState::default()
        };
        let diff = sync.diff(&paused, t0 + Duration::from_millis(5));
        assert_eq!(diff.paused, Some(true));
        assert_eq!(diff.status, Some(3));
        assert_eq!(
            diff.position,
            Some(1.05),
            "la pausa lleva la posición exacta"
        );
    }

    #[test]
    fn seeks_and_unchanged_fields() {
        let mut sync = UiSync::default();
        let t0 = Instant::now();
        sync.diff(&at(1.0), t0);
        let diff = sync.diff(&at(30.0), t0 + Duration::from_millis(1));
        assert_eq!(diff.position, Some(30.0), "un salto se envía ya");
        assert!(sync
            .diff(&at(30.0), t0 + Duration::from_millis(2))
            .is_empty());
    }

    #[test]
    fn from_playback_state() {
        let state = PlaybackState {
            status: Status::Paused,
            path: Some("/v/Episodio 3.mkv".into()),
            position: Duration::from_millis(1_500),
            duration: Some(Duration::from_secs(60)),
            volume: 40,
            hwdec_active: None,
            ..PlaybackState::default()
        };
        let ui = UiState::from_playback(&state);
        assert_eq!(ui.title, "Episodio 3");
        assert!(ui.paused);
        assert_eq!((ui.position, ui.duration, ui.volume), (1.5, 60.0, 40));
        assert_eq!(ui.hwdec, "no");
        assert_eq!(ui.status, 3);
    }
}
