//! `KeymapModel`: atajos de `Config.keybindings` para QML, recargados en
//! caliente al cambiar `config.toml` (§3 Lazy Reload).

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
        type KeymapModel = super::KeymapModelRust;
    }

    // SAFETY: declara métodos heredados de `QAbstractListModel` y overrides con
    // sus firmas exactas de Qt (cxx-qt genera y comprueba el C++). Solo se
    // llaman desde el hilo de Qt, y cada `begin*` va emparejado con su `end*`
    // con filas válidas para el estado del modelo.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut KeymapModel>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut KeymapModel>);

        #[cxx_name = "data"]
        #[cxx_override]
        fn data(self: &KeymapModel, index: &QModelIndex, role: i32) -> QVariant;
        #[cxx_name = "roleNames"]
        #[cxx_override]
        fn role_names(self: &KeymapModel) -> QHash_i32_QByteArray;
        #[cxx_name = "rowCount"]
        #[cxx_override]
        fn row_count(self: &KeymapModel, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for KeymapModel {}
    impl cxx_qt::Initialize for KeymapModel {}
}

use std::pin::Pin;

use antea_core::config::{Action, Config};
use antea_core::model::TrackKind;
use antea_core::ports::ConfigStore;
use cxx_qt::{CxxQtType, Initialize, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};

use crate::app::context;

const ROLE_SEQUENCE: i32 = 0x0301;
const ROLE_ACTION: i32 = 0x0302;

/// Estado Rust del `KeymapModel`: (secuencia Qt, nombre de acción).
#[derive(Default)]
pub struct KeymapModelRust {
    rows: Vec<(String, String)>,
}

impl Initialize for qobject::KeymapModel {
    fn initialize(self: Pin<&mut Self>) {
        let Some(ctx) = context() else { return };
        let mut config = ctx.config.watch();
        let thread = self.qt_thread();
        ctx.runtime.spawn(async move {
            loop {
                let rows = keymap_rows(&config.borrow_and_update());
                if thread.queue(move |model| model.set_rows(rows)).is_err() {
                    break;
                }
                if config.changed().await.is_err() {
                    break;
                }
            }
        });
    }
}

impl qobject::KeymapModel {
    fn set_rows(mut self: Pin<&mut Self>, rows: Vec<(String, String)>) {
        if rows == self.rust().rows {
            return;
        }
        tracing::info!(atajos = rows.len(), "atajos de teclado cargados");
        self.as_mut().begin_reset_model();
        self.as_mut().rust_mut().rows = rows;
        self.as_mut().end_reset_model();
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some((sequence, action)) = usize::try_from(index.row())
            .ok()
            .and_then(|r| self.rust().rows.get(r))
        else {
            return QVariant::default();
        };
        match role {
            ROLE_SEQUENCE => QVariant::from(&QString::from(sequence.as_str())),
            ROLE_ACTION => QVariant::from(&QString::from(action.as_str())),
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        roles.insert(ROLE_SEQUENCE, QByteArray::from("keySequence"));
        roles.insert(ROLE_ACTION, QByteArray::from("actionName"));
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rust().rows.len()).unwrap_or(i32::MAX)
    }
}

/// Filas (secuencia, acción) ordenadas; las teclas ya vienen canónicas
/// (nombres de `QKeySequence`) desde `TomlConfigStore`.
pub fn keymap_rows(config: &Config) -> Vec<(String, String)> {
    config
        .keybindings
        .iter()
        .map(|(key, action)| (key.clone(), action_name(*action).to_owned()))
        .collect()
}

/// Nombre estable de cada acción (el que entiende `main.qml`).
pub fn action_name(action: Action) -> &'static str {
    match action {
        Action::PlayPause => "play-pause",
        Action::SeekForward => "seek-forward",
        Action::SeekBackward => "seek-backward",
        Action::VolumeUp => "volume-up",
        Action::VolumeDown => "volume-down",
        Action::NextTrack(TrackKind::Video) => "next-track-video",
        Action::NextTrack(TrackKind::Audio) => "next-track-audio",
        Action::NextTrack(TrackKind::Sub) => "next-track-sub",
        Action::ToggleFullscreen => "toggle-fullscreen",
        Action::NextItem => "next-item",
        Action::PrevItem => "prev-item",
        Action::ToggleMute => "toggle-mute",
        Action::TogglePlaylist => "toggle-playlist",
        Action::ShowTracks => "show-tracks",
        Action::Quit => "quit",
        Action::OpenUrl => "open-url",
        Action::SavePlaylist => "save-playlist",
        Action::ToggleLibrary => "toggle-library",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keymap() {
        let rows = keymap_rows(&Config::default());
        assert!(rows.contains(&("Space".into(), "play-pause".into())));
        assert!(rows.contains(&("Right".into(), "seek-forward".into())));
        assert!(rows.contains(&("A".into(), "next-track-audio".into())));
        assert!(rows.contains(&("Q".into(), "quit".into())));
        assert_eq!(rows.len(), Config::default().keybindings.len());
    }
}
