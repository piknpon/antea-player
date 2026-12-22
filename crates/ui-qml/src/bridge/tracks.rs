//! `TrackListModel`: pistas de un tipo para los menús de audio/subtítulos.
//!
//! Se reinicia entero al cambiar la lista (son pocas pistas).

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;

        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        /// 0 video, 1 audio, 2 subtítulos.
        #[qproperty(i32, kind_filter)]
        /// Id de la pista seleccionada, o -1 si ninguna (p. ej. subtítulos desactivados).
        #[qproperty(i32, selected_id, READ, NOTIFY)]
        type TrackListModel = super::TrackListModelRust;
    }

    // SAFETY: declara métodos heredados de `QAbstractListModel` y overrides con
    // sus firmas exactas de Qt (cxx-qt genera y comprueba el C++). Solo se
    // llaman desde el hilo de Qt, y cada `begin*` va emparejado con su `end*`
    // con filas válidas para el estado del modelo.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut TrackListModel>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut TrackListModel>);

        #[cxx_name = "data"]
        #[cxx_override]
        fn data(self: &TrackListModel, index: &QModelIndex, role: i32) -> QVariant;
        #[cxx_name = "roleNames"]
        #[cxx_override]
        fn role_names(self: &TrackListModel) -> QHash_i32_QByteArray;
        #[cxx_name = "rowCount"]
        #[cxx_override]
        fn row_count(self: &TrackListModel, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for TrackListModel {}
    impl cxx_qt::Initialize for TrackListModel {}
}

use std::pin::Pin;

use antea_core::model::{TrackInfo, TrackKind};
use cxx_qt::{CxxQtType, Initialize, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};

use crate::app::context;

const ROLE_TRACK_ID: i32 = 0x0101;
const ROLE_KIND: i32 = 0x0102;
const ROLE_SELECTED: i32 = 0x0104;
// La etiqueta visible la compone QML (traducible) a partir de estos roles.
const ROLE_LANG: i32 = 0x0105;
const ROLE_TITLE: i32 = 0x0106;
const ROLE_CODEC: i32 = 0x0107;
const ROLE_EXTERNAL: i32 = 0x0108;

/// Estado Rust del `TrackListModel`.
pub struct TrackListModelRust {
    kind_filter: i32,
    selected_id: i32,
    rows: Vec<TrackInfo>,
}

impl Default for TrackListModelRust {
    fn default() -> Self {
        Self {
            kind_filter: 0,
            selected_id: -1,
            rows: Vec::new(),
        }
    }
}

impl Initialize for qobject::TrackListModel {
    fn initialize(self: Pin<&mut Self>) {
        let Some(ctx) = context() else { return };
        let mut tracks = ctx.tracks.subscribe();
        let thread = self.qt_thread();
        ctx.runtime.spawn(async move {
            loop {
                let list = tracks.borrow_and_update().clone();
                if thread.queue(move |model| model.set_tracks(list)).is_err() {
                    break; // el modelo se destruyó
                }
                if tracks.changed().await.is_err() {
                    break;
                }
            }
        });
    }
}

impl qobject::TrackListModel {
    /// Reemplaza las filas por las pistas del tipo filtrado (hilo de Qt).
    fn set_tracks(mut self: Pin<&mut Self>, all: Vec<TrackInfo>) {
        let kind = kind_from_code(self.rust().kind_filter);
        let rows: Vec<TrackInfo> = all.into_iter().filter(|t| Some(t.kind) == kind).collect();
        if rows == self.rust().rows {
            return;
        }
        let selected = selected_id(&rows);
        self.as_mut().begin_reset_model();
        self.as_mut().rust_mut().rows = rows;
        self.as_mut().end_reset_model();
        if self.rust().selected_id != selected {
            self.as_mut().rust_mut().selected_id = selected;
            self.as_mut().selected_id_changed();
        }
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(track) = usize::try_from(index.row())
            .ok()
            .and_then(|row| self.rust().rows.get(row))
        else {
            return QVariant::default();
        };
        match role {
            ROLE_TRACK_ID => QVariant::from(&i32::try_from(track.id).unwrap_or(-1)),
            ROLE_KIND => QVariant::from(&kind_code(track.kind)),
            ROLE_LANG => text(track.lang.as_deref()),
            ROLE_TITLE => text(track.title.as_deref()),
            ROLE_CODEC => text(track.codec.as_deref()),
            ROLE_EXTERNAL => QVariant::from(&track.external),
            ROLE_SELECTED => QVariant::from(&track.selected),
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        roles.insert(ROLE_TRACK_ID, QByteArray::from("trackId"));
        roles.insert(ROLE_KIND, QByteArray::from("kind"));
        roles.insert(ROLE_LANG, QByteArray::from("lang"));
        roles.insert(ROLE_TITLE, QByteArray::from("title"));
        roles.insert(ROLE_CODEC, QByteArray::from("codec"));
        roles.insert(ROLE_EXTERNAL, QByteArray::from("external"));
        roles.insert(ROLE_SELECTED, QByteArray::from("selected"));
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rust().rows.len()).unwrap_or(i32::MAX)
    }
}

/// Id de la primera pista seleccionada, o -1.
fn selected_id(rows: &[TrackInfo]) -> i32 {
    rows.iter()
        .find(|t| t.selected)
        .and_then(|t| i32::try_from(t.id).ok())
        .unwrap_or(-1)
}

fn kind_code(kind: TrackKind) -> i32 {
    match kind {
        TrackKind::Video => 0,
        TrackKind::Audio => 1,
        TrackKind::Sub => 2,
    }
}

fn kind_from_code(code: i32) -> Option<TrackKind> {
    match code {
        0 => Some(TrackKind::Video),
        1 => Some(TrackKind::Audio),
        2 => Some(TrackKind::Sub),
        _ => None,
    }
}

/// Texto opcional como `QString` (vacío si falta).
fn text(value: Option<&str>) -> QVariant {
    QVariant::from(&QString::from(value.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_track_id() {
        let mut rows = vec![
            TrackInfo::new(1, TrackKind::Sub),
            TrackInfo::new(3, TrackKind::Sub),
        ];
        assert_eq!(selected_id(&rows), -1);
        rows[1].selected = true;
        assert_eq!(selected_id(&rows), 3);
    }

    #[test]
    fn kind_codes_roundtrip() {
        for kind in [TrackKind::Video, TrackKind::Audio, TrackKind::Sub] {
            assert_eq!(kind_from_code(kind_code(kind)), Some(kind));
        }
        assert_eq!(kind_from_code(7), None);
    }
}
