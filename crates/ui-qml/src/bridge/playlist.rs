//! `PlaylistModel`: filas de la playlist para el drawer, con inserciones
//! incrementales a medida que llegan lotes del escaneo y miniaturas
//! perezosas para las filas visibles.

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
        include!("cxx-qt-lib/qvector.h");
        type QVector_i32 = cxx_qt_lib::QVector<i32>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qproperty(i32, current_index, READ, NOTIFY)]
        #[qproperty(i32, count, READ, NOTIFY)]
        type PlaylistModel = super::PlaylistModelRust;

        /// Pide la miniatura de la fila (la llama el delegate al mostrarse).
        #[qinvokable]
        fn request_preview(self: &PlaylistModel, row: i32);
        /// Reproduce la fila.
        #[qinvokable]
        fn jump(self: &PlaylistModel, row: i32);
    }

    // SAFETY: declara métodos heredados de `QAbstractListModel` y overrides con
    // sus firmas exactas de Qt (cxx-qt genera y comprueba el C++). Solo se
    // llaman desde el hilo de Qt, y cada `begin*` va emparejado con su `end*`
    // con filas válidas para el estado del modelo.
    unsafe extern "RustQt" {
        #[inherit]
        #[cxx_name = "beginInsertRows"]
        fn begin_insert_rows(
            self: Pin<&mut PlaylistModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut PlaylistModel>);
        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut PlaylistModel>);
        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut PlaylistModel>);
        #[inherit]
        fn index(self: &PlaylistModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut PlaylistModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[cxx_name = "data"]
        #[cxx_override]
        fn data(self: &PlaylistModel, index: &QModelIndex, role: i32) -> QVariant;
        #[cxx_name = "roleNames"]
        #[cxx_override]
        fn role_names(self: &PlaylistModel) -> QHash_i32_QByteArray;
        #[cxx_name = "rowCount"]
        #[cxx_override]
        fn row_count(self: &PlaylistModel, parent: &QModelIndex) -> i32;
    }

    impl cxx_qt::Threading for PlaylistModel {}
    impl cxx_qt::Initialize for PlaylistModel {}
}

use std::path::PathBuf;
use std::pin::Pin;

use cxx_qt::{CxxQtType, Initialize, Threading};
use cxx_qt_lib::{
    QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QUrl, QVariant, QVector,
};
use tokio::sync::mpsc;

use crate::app::context;
use crate::intent::{self, UiIntent};
use crate::playlist_diff::{rows_change, RowsChange};
use crate::previews;

const ROLE_TITLE: i32 = 0x0201;
const ROLE_PATH: i32 = 0x0202;
const ROLE_PREVIEW: i32 = 0x0203;

#[derive(Debug, Clone, PartialEq)]
struct Row {
    path: PathBuf,
    title: String,
    preview: Option<PathBuf>,
}

/// Estado Rust del `PlaylistModel`.
#[derive(Default)]
pub struct PlaylistModelRust {
    current_index: i32,
    count: i32,
    rows: Vec<Row>,
    previews: Option<mpsc::Sender<PathBuf>>,
}

impl Initialize for qobject::PlaylistModel {
    fn initialize(mut self: Pin<&mut Self>) {
        let Some(ctx) = context() else { return };
        // Miniaturas: tarea propia con su instancia de mpv (perezosa).
        let (tx, rx) = mpsc::channel(previews::REQUEST_CAPACITY);
        self.as_mut().rust_mut().previews = Some(tx);
        let thread = self.qt_thread();
        ctx.runtime.spawn(previews::run(
            rx,
            ctx.cache_dir.clone(),
            ctx.preview_max_bytes,
            move |(video, image)| {
                thread
                    .queue(move |model| model.set_preview(&video, image))
                    .is_ok()
            },
            ctx.cancel.child_token(),
        ));

        // Filas: siguen al resumen de la playlist (versión + longitud + actual).
        let mut snapshots = ctx.service.subscribe_playlist();
        let service = ctx.service.clone();
        let thread = self.qt_thread();
        ctx.runtime.spawn(async move {
            loop {
                snapshots.borrow_and_update();
                let (rows, current) = service.with_playlist(|p| {
                    let rows: Vec<(PathBuf, String)> = p
                        .items()
                        .iter()
                        .map(|i| (i.path.clone(), i.display_title().into_owned()))
                        .collect();
                    (rows, p.current_index())
                });
                if thread
                    .queue(move |model| model.sync(rows, current))
                    .is_err()
                {
                    break;
                }
                if snapshots.changed().await.is_err() {
                    break;
                }
            }
        });
    }
}

impl qobject::PlaylistModel {
    /// Aplica la playlist nueva (hilo de Qt): inserta los tramos nuevos o
    /// reinicia si cambió de carpeta.
    fn sync(mut self: Pin<&mut Self>, rows: Vec<(PathBuf, String)>, current: Option<usize>) {
        let old: Vec<PathBuf> = self.rust().rows.iter().map(|r| r.path.clone()).collect();
        let new_paths: Vec<PathBuf> = rows.iter().map(|(p, _)| p.clone()).collect();
        let make_row = |(path, title): &(PathBuf, String)| Row {
            path: path.clone(),
            title: title.clone(),
            preview: None,
        };
        match rows_change(&old, &new_paths) {
            RowsChange::None => {}
            RowsChange::Insert(ranges) => {
                for (start, len) in ranges {
                    let (Ok(first), Ok(last)) =
                        (i32::try_from(start), i32::try_from(start + len - 1))
                    else {
                        continue;
                    };
                    self.as_mut()
                        .begin_insert_rows(&QModelIndex::default(), first, last);
                    let inserted: Vec<Row> =
                        rows[start..start + len].iter().map(make_row).collect();
                    self.as_mut().rust_mut().rows.splice(start..start, inserted);
                    self.as_mut().end_insert_rows();
                }
            }
            RowsChange::Reset => {
                self.as_mut().begin_reset_model();
                self.as_mut().rust_mut().rows = rows.iter().map(make_row).collect();
                self.as_mut().end_reset_model();
            }
        }
        let count = i32::try_from(self.rust().rows.len()).unwrap_or(i32::MAX);
        if count != self.rust().count {
            tracing::debug!(target: "ui", count, "filas de la playlist");
            self.as_mut().rust_mut().count = count;
            self.as_mut().count_changed();
        }
        let current = current.and_then(|c| i32::try_from(c).ok()).unwrap_or(-1);
        if current != self.rust().current_index {
            self.as_mut().rust_mut().current_index = current;
            self.as_mut().current_index_changed();
        }
    }

    /// Una miniatura está lista (hilo de Qt).
    fn set_preview(mut self: Pin<&mut Self>, video: &std::path::Path, image: PathBuf) {
        let Some(row) = self.rust().rows.iter().position(|r| r.path == video) else {
            return;
        };
        self.as_mut().rust_mut().rows[row].preview = Some(image);
        let Ok(row) = i32::try_from(row) else { return };
        let index = self.index(row, 0, &QModelIndex::default());
        let mut roles = QVector::<i32>::default();
        roles.append(ROLE_PREVIEW);
        self.as_mut().data_changed(&index, &index, &roles);
    }

    pub fn request_preview(&self, row: i32) {
        let Some(row) = usize::try_from(row)
            .ok()
            .and_then(|r| self.rust().rows.get(r))
        else {
            return;
        };
        if row.preview.is_some() {
            return;
        }
        if let Some(tx) = &self.rust().previews {
            // Sin bloquear el hilo de Qt; si la cola está llena se volverá a pedir.
            let _ = tx.try_send(row.path.clone());
        }
    }

    pub fn jump(&self, row: i32) {
        let (Ok(row), Some(ctx)) = (usize::try_from(row), context()) else {
            return;
        };
        intent::try_send(&ctx.intents, UiIntent::Jump(row));
    }

    pub fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(row) = usize::try_from(index.row())
            .ok()
            .and_then(|r| self.rust().rows.get(r))
        else {
            return QVariant::default();
        };
        match role {
            ROLE_TITLE => QVariant::from(&QString::from(row.title.as_str())),
            ROLE_PATH => QVariant::from(&QString::from(row.path.to_string_lossy().as_ref())),
            ROLE_PREVIEW => {
                let url = row.preview.as_ref().map_or_else(QString::default, |p| {
                    QUrl::from_local_file(&QString::from(p.to_string_lossy().as_ref())).to_qstring()
                });
                QVariant::from(&url)
            }
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        roles.insert(ROLE_TITLE, QByteArray::from("title"));
        roles.insert(ROLE_PATH, QByteArray::from("path"));
        roles.insert(ROLE_PREVIEW, QByteArray::from("preview"));
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rust().rows.len()).unwrap_or(i32::MAX)
    }
}
