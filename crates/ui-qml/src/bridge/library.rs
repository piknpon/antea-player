//! `LibraryModel`: playlists guardadas en la biblioteca (vista BIBLIOTECA del
//! cajón) y las operaciones sobre ella: abrir, guardar la lista actual,
//! renombrar y borrar.
//!
//! Las operaciones corren en tokio (E/S de disco) y su resultado vuelve al
//! hilo de Qt con `CxxQtThread::queue`: `done` al terminar bien (y la lista se
//! recarga) o `failed` con el motivo.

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
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qproperty(i32, count, READ, NOTIFY)]
        /// La biblioteca ya se leyó al menos una vez.
        #[qproperty(bool, ready, READ, NOTIFY)]
        type LibraryModel = super::LibraryModelRust;

        /// Vuelve a leer la biblioteca.
        #[qinvokable]
        fn refresh(self: &LibraryModel);
        /// Nombre de la fila (vacío si no existe).
        #[qinvokable]
        fn name_at(self: &LibraryModel, row: i32) -> QString;
        /// Fila de la playlist `name` o -1.
        #[qinvokable]
        fn index_of(self: &LibraryModel, name: &QString) -> i32;
        /// Abre la playlist de la fila.
        #[qinvokable]
        fn open(self: &LibraryModel, row: i32);
        /// Guarda la lista actual con `name` (reemplaza la que tenga ese nombre).
        #[qinvokable]
        fn save(self: &LibraryModel, name: &QString);
        /// Renombra la playlist de la fila.
        #[qinvokable]
        fn rename(self: &LibraryModel, row: i32, name: &QString);
        /// Borra la playlist de la fila.
        #[qinvokable]
        fn remove(self: &LibraryModel, row: i32);

        /// Una operación terminó bien. `action`: 0 guardada, 1 renombrada,
        /// 2 borrada; `name` es el nombre resultante.
        #[qsignal]
        fn done(self: Pin<&mut LibraryModel>, action: i32, name: QString);
        /// Una operación falló; `message` es el motivo.
        #[qsignal]
        fn failed(self: Pin<&mut LibraryModel>, message: QString);
    }

    // SAFETY: declara métodos heredados de `QAbstractListModel` y overrides con
    // sus firmas exactas de Qt (cxx-qt genera y comprueba el C++). Solo se
    // llaman desde el hilo de Qt y cada `begin*` va emparejado con su `end*`.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut LibraryModel>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut LibraryModel>);

        #[cxx_name = "data"]
        #[cxx_override]
        fn data(self: &LibraryModel, index: &QModelIndex, role: i32) -> QVariant;
        #[cxx_name = "roleNames"]
        #[cxx_override]
        fn role_names(self: &LibraryModel) -> QHash_i32_QByteArray;
        #[cxx_name = "rowCount"]
        #[cxx_override]
        fn row_count(self: &LibraryModel, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for LibraryModel {}
}

use std::future::Future;
use std::pin::Pin;

use antea_core::ports::PlaylistSummary;
use antea_core::service::PlayerService;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};

use crate::app::context;

const ROLE_NAME: i32 = 0x0301;
const ROLE_PATH: i32 = 0x0302;

/// Acciones de la señal `done`.
const SAVED: i32 = 0;
const RENAMED: i32 = 1;
const DELETED: i32 = 2;

/// Estado Rust del `LibraryModel`.
#[derive(Default)]
pub struct LibraryModelRust {
    count: i32,
    ready: bool,
    rows: Vec<PlaylistSummary>,
}

impl qobject::LibraryModel {
    pub fn refresh(&self) {
        self.run(None, |_| async { Ok(String::new()) });
    }

    pub fn open(&self, row: i32) {
        let (Some(summary), Some(ctx)) = (self.summary(row), context()) else {
            return;
        };
        ctx.service.open_playlist(summary.name);
    }

    pub fn save(&self, name: &QString) {
        let name = String::from(name).trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.run(Some(SAVED), move |service| async move {
            Ok(service.save_playlist(&name).await?.name)
        });
    }

    pub fn rename(&self, row: i32, name: &QString) {
        let Some(summary) = self.summary(row) else {
            return;
        };
        let to = String::from(name).trim().to_owned();
        if to.is_empty() || to == summary.name {
            return;
        }
        self.run(Some(RENAMED), move |service| async move {
            Ok(service.rename_playlist(&summary.name, &to).await?.name)
        });
    }

    pub fn remove(&self, row: i32) {
        let Some(summary) = self.summary(row) else {
            return;
        };
        self.run(Some(DELETED), move |service| async move {
            service.delete_playlist(&summary.name).await?;
            Ok(summary.name)
        });
    }

    pub fn name_at(&self, row: i32) -> QString {
        self.summary(row)
            .map(|s| QString::from(s.name.as_str()))
            .unwrap_or_default()
    }

    pub fn index_of(&self, name: &QString) -> i32 {
        let name = String::from(name);
        let name = name.trim();
        self.rust()
            .rows
            .iter()
            .position(|s| s.name == name)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1)
    }

    fn summary(&self, row: i32) -> Option<PlaylistSummary> {
        usize::try_from(row)
            .ok()
            .and_then(|r| self.rust().rows.get(r))
            .cloned()
    }

    /// Ejecuta `op` en tokio y, después, recarga la lista y avisa en el hilo
    /// de Qt (`done(action, nombre)` si `action` es `Some`, o `failed`).
    fn run<F, Fut>(&self, action: Option<i32>, op: F)
    where
        F: FnOnce(PlayerService) -> Fut + Send + 'static,
        Fut: Future<Output = antea_core::Result<String>> + Send + 'static,
    {
        let Some(ctx) = context() else { return };
        let service = ctx.service.clone();
        let thread = self.qt_thread();
        ctx.runtime.spawn(async move {
            let outcome = op(service.clone()).await;
            let rows = match service.list_playlists().await {
                Ok(rows) => Some(rows),
                Err(err) => {
                    tracing::warn!(%err, "no se pudo leer la biblioteca de playlists");
                    None
                }
            };
            let _ = thread.queue(move |mut model| {
                if let Some(rows) = rows {
                    model.as_mut().set_rows(rows);
                }
                match (outcome, action) {
                    (Ok(name), Some(action)) => {
                        model.as_mut().done(action, QString::from(name.as_str()));
                    }
                    (Ok(_), None) => {}
                    (Err(err), _) => {
                        tracing::warn!(%err, "operación de la biblioteca fallida");
                        model
                            .as_mut()
                            .failed(QString::from(err.to_string().as_str()));
                    }
                }
            });
        });
    }

    fn set_rows(mut self: Pin<&mut Self>, rows: Vec<PlaylistSummary>) {
        if !self.rust().ready {
            self.as_mut().rust_mut().ready = true;
            self.as_mut().ready_changed();
        }
        if rows == self.rust().rows {
            return;
        }
        self.as_mut().begin_reset_model();
        self.as_mut().rust_mut().rows = rows;
        self.as_mut().end_reset_model();
        let count = i32::try_from(self.rust().rows.len()).unwrap_or(i32::MAX);
        if count != self.rust().count {
            self.as_mut().rust_mut().count = count;
            self.as_mut().count_changed();
        }
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(row) = usize::try_from(index.row())
            .ok()
            .and_then(|r| self.rust().rows.get(r))
        else {
            return QVariant::default();
        };
        match role {
            ROLE_NAME => QVariant::from(&QString::from(row.name.as_str())),
            ROLE_PATH => QVariant::from(&QString::from(row.path.to_string_lossy().as_ref())),
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        roles.insert(ROLE_NAME, QByteArray::from("name"));
        roles.insert(ROLE_PATH, QByteArray::from("path"));
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rust().rows.len()).unwrap_or(i32::MAX)
    }
}
