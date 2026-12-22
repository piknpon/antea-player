//! Modelo y política pura de *resume* (punto de reproducción guardado).

use std::path::Path;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// Clave estable de un archivo para su punto de reproducción.
///
/// Se deriva de la ruta **canónica**: la canonicalización real (symlinks,
/// `..`) la hace el adaptador y la pasa ya resuelta.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResumeKey(String);

impl ResumeKey {
    /// Clave a partir de una ruta ya canonicalizada (se eliminan separadores finales).
    pub fn from_path(path: &Path) -> Self {
        let s = path.to_string_lossy();
        let trimmed = s.trim_end_matches(std::path::MAIN_SEPARATOR);
        Self(if trimmed.is_empty() {
            s.into_owned()
        } else {
            trimmed.to_owned()
        })
    }

    /// Clave tal cual (p. ej. leída de disco).
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// Representación textual.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Punto de reproducción guardado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumePoint {
    /// Archivo al que pertenece.
    pub key: ResumeKey,
    /// Posición guardada.
    pub position: Duration,
    /// Duración del archivo cuando se guardó, si se conocía.
    pub duration: Option<Duration>,
    /// Momento del guardado.
    pub updated_at: SystemTime,
}

impl ResumePoint {
    /// Punto con `updated_at = ahora`.
    pub fn new(key: ResumeKey, position: Duration, duration: Option<Duration>) -> Self {
        Self {
            key,
            position,
            duration,
            updated_at: SystemTime::now(),
        }
    }
}

/// Qué hacer con la posición actual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveDecision {
    /// Guardar la posición.
    Save,
    /// Borrar el punto guardado (el archivo se considera visto).
    Clear,
    /// No tocar nada (demasiado cerca del inicio).
    Skip,
}

/// Reglas de guardado y aplicación del *resume*.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResumePolicy {
    /// Por debajo de esta posición no se guarda ni se aplica (por defecto 5 s).
    pub min_position: Duration,
    /// Por encima de esta fracción de la duración el archivo cuenta como visto
    /// (por defecto 0,95).
    pub max_ratio: f64,
}

impl Default for ResumePolicy {
    fn default() -> Self {
        Self {
            min_position: Duration::from_secs(5),
            max_ratio: 0.95,
        }
    }
}

impl ResumePolicy {
    /// Decide qué hacer con `position`. Con duración desconocida nunca
    /// devuelve [`SaveDecision::Clear`] por ratio.
    pub fn should_save(&self, position: Duration, duration: Option<Duration>) -> SaveDecision {
        if position < self.min_position {
            SaveDecision::Skip
        } else if self.beyond_ratio(position, duration) {
            SaveDecision::Clear
        } else {
            SaveDecision::Save
        }
    }

    /// Posición a la que saltar al abrir, o `None` si el punto no aplica
    /// (muy al inicio, más allá de la duración o en la zona de "visto").
    /// `duration` es la del archivo recién cargado; si se desconoce se usa la
    /// guardada en el punto.
    pub fn should_apply(
        &self,
        point: &ResumePoint,
        duration: Option<Duration>,
    ) -> Option<Duration> {
        let duration = duration.or(point.duration);
        if point.position < self.min_position {
            return None;
        }
        if let Some(d) = duration {
            if point.position >= d || self.beyond_ratio(point.position, Some(d)) {
                return None;
            }
        }
        Some(point.position)
    }

    fn beyond_ratio(&self, position: Duration, duration: Option<Duration>) -> bool {
        match duration {
            Some(d) if !d.is_zero() => position.as_secs_f64() / d.as_secs_f64() > self.max_ratio,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn point(pos: u64, dur: Option<u64>) -> ResumePoint {
        ResumePoint::new(ResumeKey::new("/v/a.mkv"), secs(pos), dur.map(secs))
    }

    #[test]
    fn save_decisions() {
        let p = ResumePolicy::default();
        assert_eq!(p.should_save(secs(4), Some(secs(100))), SaveDecision::Skip);
        assert_eq!(
            p.should_save(Duration::from_millis(4_999), None),
            SaveDecision::Skip
        );
        assert_eq!(p.should_save(secs(5), Some(secs(100))), SaveDecision::Save);
        assert_eq!(p.should_save(secs(95), Some(secs(100))), SaveDecision::Save);
        assert_eq!(
            p.should_save(secs(96), Some(secs(100))),
            SaveDecision::Clear
        );
        assert_eq!(
            p.should_save(secs(100), Some(secs(100))),
            SaveDecision::Clear
        );
    }

    #[test]
    fn unknown_duration_saves_but_never_clears() {
        let p = ResumePolicy::default();
        assert_eq!(p.should_save(secs(10_000), None), SaveDecision::Save);
        assert_eq!(
            p.should_save(secs(10_000), Some(Duration::ZERO)),
            SaveDecision::Save
        );
    }

    #[test]
    fn apply_rules() {
        let p = ResumePolicy::default();
        assert_eq!(
            p.should_apply(&point(30, Some(100)), Some(secs(100))),
            Some(secs(30))
        );
        assert_eq!(p.should_apply(&point(3, Some(100)), Some(secs(100))), None);
        assert_eq!(p.should_apply(&point(97, Some(100)), Some(secs(100))), None);
        assert_eq!(p.should_apply(&point(30, None), None), Some(secs(30)));
    }

    #[test]
    fn apply_ignores_points_beyond_duration() {
        let p = ResumePolicy::default();
        // El archivo cambió y ahora es más corto que el punto guardado.
        assert_eq!(
            p.should_apply(&point(500, Some(1000)), Some(secs(60))),
            None
        );
        assert_eq!(p.should_apply(&point(60, None), Some(secs(60))), None);
        // Sin duración actual se usa la guardada.
        assert_eq!(p.should_apply(&point(500, Some(400)), None), None);
    }

    #[test]
    fn key_from_path() {
        assert_eq!(
            ResumeKey::from_path(Path::new("/v/a.mkv")).as_str(),
            "/v/a.mkv"
        );
        assert_eq!(
            ResumeKey::from_path(Path::new("/v/dir/")).as_str(),
            "/v/dir"
        );
        assert_eq!(ResumeKey::from_path(Path::new("/")).as_str(), "/");
    }
}
