use serde::{Deserialize, Serialize};

/// Tipo de pista de un medio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Pista de video.
    Video,
    /// Pista de audio.
    Audio,
    /// Pista de subtítulos.
    Sub,
}

/// Descripción de una pista (audio, video o subtítulos).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackInfo {
    /// Identificador de la pista dentro de su tipo (el que entiende el motor).
    pub id: i64,
    /// Tipo de pista.
    pub kind: TrackKind,
    /// Título declarado en el contenedor.
    pub title: Option<String>,
    /// Idioma (p. ej. `spa`, `en`).
    pub lang: Option<String>,
    /// Códec (p. ej. `h264`, `opus`, `subrip`).
    pub codec: Option<String>,
    /// Marcada como pista por defecto en el contenedor.
    pub default: bool,
    /// Actualmente seleccionada.
    pub selected: bool,
    /// Cargada desde un archivo externo (p. ej. un `.srt`).
    pub external: bool,
}

impl TrackInfo {
    /// Pista mínima con `id` y tipo; el resto de campos vacíos.
    pub fn new(id: i64, kind: TrackKind) -> Self {
        Self {
            id,
            kind,
            title: None,
            lang: None,
            codec: None,
            default: false,
            selected: false,
            external: false,
        }
    }
}
