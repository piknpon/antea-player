//! Copia segura de `mpv_node` a un árbol propio y parseo de `track-list`.
//!
//! El árbol [`Node`] no contiene punteros: se construye dentro del evento y
//! ningún tipo de libmpv sale de este crate (§4).

use std::ffi::{c_char, CStr};

use antea_core::model::{TrackInfo, TrackKind};

use crate::sys;

/// Árbol de valores de mpv, sin punteros.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    /// Sin valor (`MPV_FORMAT_NONE`) o formato no soportado.
    None,
    /// Texto.
    Str(String),
    /// Booleano.
    Flag(bool),
    /// Entero.
    Int(i64),
    /// Real.
    Double(f64),
    /// Lista.
    Array(Vec<Node>),
    /// Mapa (en el orden de mpv).
    Map(Vec<(String, Node)>),
}

impl Node {
    /// Copia recursivamente un `mpv_node`.
    ///
    /// # Safety
    /// `raw` debe ser un `mpv_node` válido entregado por libmpv (p. ej. el
    /// `data` de un `MPV_EVENT_PROPERTY_CHANGE` con formato NODE) y vivo
    /// durante la llamada.
    pub(crate) unsafe fn from_raw(raw: &sys::mpv_node) -> Self {
        match raw.format {
            sys::MPV_FORMAT_STRING => {
                // SAFETY: con formato STRING el miembro activo es `string`, una
                // cadena C válida o NULL (contrato de la función).
                let ptr = unsafe { raw.u.string };
                Self::Str(c_str(ptr))
            }
            // SAFETY: con formato FLAG el miembro activo es `flag`.
            sys::MPV_FORMAT_FLAG => Self::Flag(unsafe { raw.u.flag } != 0),
            // SAFETY: con formato INT64 el miembro activo es `int64`.
            sys::MPV_FORMAT_INT64 => Self::Int(unsafe { raw.u.int64 }),
            // SAFETY: con formato DOUBLE el miembro activo es `double_`.
            sys::MPV_FORMAT_DOUBLE => Self::Double(unsafe { raw.u.double_ }),
            sys::MPV_FORMAT_NODE_ARRAY | sys::MPV_FORMAT_NODE_MAP => {
                // SAFETY: con formato NODE_ARRAY/NODE_MAP el miembro activo es
                // `list`, un `mpv_node_list` válido o NULL.
                let list = unsafe { raw.u.list };
                if list.is_null() {
                    return if raw.format == sys::MPV_FORMAT_NODE_MAP {
                        Self::Map(Vec::new())
                    } else {
                        Self::Array(Vec::new())
                    };
                }
                // SAFETY: `list` no es NULL y apunta a un `mpv_node_list` válido.
                let list = unsafe { &*list };
                let len = usize::try_from(list.num).unwrap_or(0);
                let values: &[sys::mpv_node] = if len == 0 || list.values.is_null() {
                    &[]
                } else {
                    // SAFETY: libmpv garantiza `num` elementos contiguos en `values`.
                    unsafe { std::slice::from_raw_parts(list.values, len) }
                };
                // SAFETY: cada elemento es un `mpv_node` válido del mismo árbol.
                let children = values.iter().map(|v| unsafe { Self::from_raw(v) });
                if raw.format == sys::MPV_FORMAT_NODE_MAP && !list.keys.is_null() {
                    // SAFETY: en un mapa, `keys` tiene `num` cadenas C válidas.
                    let keys = unsafe { std::slice::from_raw_parts(list.keys, len) };
                    Self::Map(keys.iter().map(|k| c_str(*k)).zip(children).collect())
                } else {
                    Self::Array(children.collect())
                }
            }
            _ => Self::None,
        }
    }

    /// Valor de una clave en un mapa.
    pub(crate) fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Self::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            _ => None,
        }
    }

    fn as_flag(&self) -> bool {
        matches!(self, Self::Flag(true))
    }
}

fn c_str(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: los llamadores solo pasan NULL (descartado arriba) o punteros a
    // cadenas C válidas de un `mpv_node` vivo.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

/// Convierte el árbol de `track-list` en pistas de dominio (función pura).
/// Ignora entradas sin `id` o de tipo desconocido.
pub(crate) fn tracks_from_node(node: &Node) -> Vec<TrackInfo> {
    let Node::Array(entries) = node else {
        return Vec::new();
    };
    entries.iter().filter_map(track_from_entry).collect()
}

fn track_from_entry(entry: &Node) -> Option<TrackInfo> {
    let kind = match entry.get("type")?.as_str()? {
        "video" => TrackKind::Video,
        "audio" => TrackKind::Audio,
        "sub" => TrackKind::Sub,
        _ => return None,
    };
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(Node::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let flag = |key: &str| entry.get(key).is_some_and(Node::as_flag);
    Some(TrackInfo {
        id: entry.get("id")?.as_int()?,
        kind,
        title: text("title"),
        lang: text("lang"),
        codec: text("codec"),
        default: flag("default"),
        selected: flag("selected"),
        external: flag("external"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[(&str, Node)]) -> Node {
        Node::Map(
            entries
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    }

    fn s(v: &str) -> Node {
        Node::Str(v.to_owned())
    }

    #[test]
    fn audio_tracks() {
        let node = Node::Array(vec![
            map(&[
                ("id", Node::Int(1)),
                ("type", s("audio")),
                ("lang", s("spa")),
                ("title", s("Castellano")),
                ("codec", s("opus")),
                ("default", Node::Flag(true)),
                ("selected", Node::Flag(true)),
                ("external", Node::Flag(false)),
                ("demux-channel-count", Node::Int(2)),
            ]),
            map(&[
                ("id", Node::Int(2)),
                ("type", s("audio")),
                ("lang", s("eng")),
            ]),
        ]);
        let tracks = tracks_from_node(&node);
        assert_eq!(tracks.len(), 2);
        assert_eq!(
            tracks[0],
            TrackInfo {
                title: Some("Castellano".into()),
                lang: Some("spa".into()),
                codec: Some("opus".into()),
                default: true,
                selected: true,
                ..TrackInfo::new(1, TrackKind::Audio)
            }
        );
        assert_eq!(tracks[1].lang.as_deref(), Some("eng"));
        assert!(!tracks[1].selected);
    }

    #[test]
    fn external_subtitles() {
        let node = Node::Array(vec![map(&[
            ("id", Node::Int(3)),
            ("type", s("sub")),
            ("title", s("movie.es.srt")),
            ("external", Node::Flag(true)),
            ("external-filename", s("/v/movie.es.srt")),
            ("selected", Node::Flag(true)),
        ])]);
        let track = &tracks_from_node(&node)[0];
        assert_eq!(track.kind, TrackKind::Sub);
        assert!(track.external && track.selected);
    }

    #[test]
    fn missing_fields_and_unknown_entries() {
        let node = Node::Array(vec![
            map(&[("id", Node::Int(1)), ("type", s("video")), ("title", s(""))]),
            map(&[("type", s("audio"))]),                      // sin id
            map(&[("id", Node::Int(9)), ("type", s("data"))]), // tipo desconocido
            Node::Int(42),
        ]);
        assert_eq!(
            tracks_from_node(&node),
            vec![TrackInfo::new(1, TrackKind::Video)]
        );
        assert!(tracks_from_node(&Node::None).is_empty());
    }
}
