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
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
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
        /// Origen: 0 carpeta, 1 biblioteca, 2 archivo .m3u8, 3 sin nombre, 4 remota,
        /// 5 selección (varios archivos abiertos a la vez).
        #[qproperty(i32, origin_kind, READ, NOTIFY)]
        /// Carpeta, nombre en la biblioteca o título remoto (vacío si no hay, o si la
        /// selección es de varias carpetas).
        #[qproperty(QString, origin_name, READ, NOTIFY)]
        /// Hay cambios del usuario sin guardar (o la lista no tiene nombre).
        #[qproperty(bool, unsaved, READ, NOTIFY)]
        type PlaylistModel = super::PlaylistModelRust;

        /// Pide la miniatura de la fila (la llama el delegate al mostrarse).
        #[qinvokable]
        fn request_preview(self: &PlaylistModel, row: i32);
        /// Reproduce la fila.
        #[qinvokable]
        fn jump(self: &PlaylistModel, row: i32);
        /// Quita la fila (si era la actual se carga la siguiente).
        #[qinvokable]
        fn remove(self: &PlaylistModel, row: i32);
        /// Mueve la fila `from` a la posición `to`.
        #[qinvokable]
        fn move_row(self: &PlaylistModel, from: i32, to: i32);
        /// Añade archivos: URLs `file://` (o rutas) separadas por saltos de línea.
        #[qinvokable]
        fn add_files(self: &PlaylistModel, urls: &QString);
        /// Añade una URL escrita (sin esquema se supone `https://`).
        #[qinvokable]
        fn add_url(self: &PlaylistModel, text: &QString);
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
        #[cxx_name = "beginRemoveRows"]
        fn begin_remove_rows(
            self: Pin<&mut PlaylistModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut PlaylistModel>);
        #[inherit]
        #[cxx_name = "beginMoveRows"]
        fn begin_move_rows(
            self: Pin<&mut PlaylistModel>,
            source_parent: &QModelIndex,
            source_first: i32,
            source_last: i32,
            destination_parent: &QModelIndex,
            destination_child: i32,
        ) -> bool;
        #[inherit]
        #[cxx_name = "endMoveRows"]
        fn end_move_rows(self: Pin<&mut PlaylistModel>);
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

use antea_core::model::MediaItem;
use antea_core::playlist::{Playlist, PlaylistOrigin};

use crate::app::context;
use crate::bridge::controller::{local_paths, web_url};
use crate::intent::{self, UiIntent};
use crate::playlist_diff::{rows_change, RowsChange};
use crate::previews;

const ROLE_TITLE: i32 = 0x0201;
const ROLE_PATH: i32 = 0x0202;
const ROLE_PREVIEW: i32 = 0x0203;
const ROLE_REMOTE: i32 = 0x0204;
const ROLE_DURATION: i32 = 0x0205;

#[derive(Debug, Clone, PartialEq)]
struct Row {
    path: PathBuf,
    title: String,
    /// Segundos; negativo si no se conoce.
    duration: f64,
    /// URL (sin miniatura).
    remote: bool,
    preview: Option<PathBuf>,
}

/// Lo que el modelo copia de cada ítem de la playlist.
#[derive(Debug, Clone, PartialEq)]
struct RowData {
    path: PathBuf,
    title: String,
    duration: f64,
    remote: bool,
}

impl RowData {
    fn from_item(item: &MediaItem) -> Self {
        let remote = item.is_remote();
        // Una URL sin título va vacía: QML muestra la ruta sin esquema.
        let title = match (&item.title, remote) {
            (Some(title), _) => title.clone(),
            (None, true) => String::new(),
            (None, false) => item.display_title().into_owned(),
        };
        Self {
            path: item.path.clone(),
            title,
            duration: item.duration.map_or(-1.0, |d| d.as_secs_f64()),
            remote,
        }
    }

    fn row(&self) -> Row {
        Row {
            path: self.path.clone(),
            title: self.title.clone(),
            duration: self.duration,
            remote: self.remote,
            preview: None,
        }
    }
}

/// `m:ss` o `h:mm:ss` (como `Osd.formatTime`); vacío si no se conoce.
fn duration_text(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return String::new();
    }
    // Segundos enteros: el redondeo hacia abajo es intencionado.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let total = seconds as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Origen de la playlist para la cabecera del cajón. `kind`: 0 carpeta,
/// 1 biblioteca, 2 archivo `.m3u8`, 3 lista sin nombre, 4 remota.
#[derive(Debug, Clone, PartialEq, Default)]
struct OriginData {
    kind: i32,
    name: String,
    unsaved: bool,
}

impl OriginData {
    fn from_playlist(playlist: &Playlist) -> Self {
        let modified = playlist.is_modified();
        match playlist.origin() {
            PlaylistOrigin::Folder => Self {
                kind: 0,
                name: playlist
                    .current()
                    .and_then(|i| i.path.parent())
                    .and_then(|d| d.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                unsaved: false,
            },
            // Su carpeta, si es la misma para todos.
            PlaylistOrigin::Selection => {
                let mut folders = playlist.items().iter().map(|i| i.path.parent());
                let first = folders.next().flatten();
                let name = first
                    .filter(|_| folders.all(|folder| folder == first))
                    .and_then(|d| d.file_name())
                    .map(|n| n.to_string_lossy().into_owned());
                Self {
                    kind: 5,
                    name: name.unwrap_or_default(),
                    unsaved: modified,
                }
            }
            PlaylistOrigin::Manual {
                name: Some(name), ..
            } => Self {
                kind: 1,
                name: name.clone(),
                unsaved: modified,
            },
            PlaylistOrigin::Manual {
                name: None,
                file: Some(file),
            } => Self {
                kind: 2,
                name: file
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                unsaved: modified,
            },
            PlaylistOrigin::Manual {
                name: None,
                file: None,
            } => Self {
                kind: 3,
                name: String::new(),
                unsaved: true,
            },
            PlaylistOrigin::Remote { url, title } => Self {
                kind: 4,
                name: title
                    .clone()
                    .unwrap_or_else(|| strip_scheme(url).to_owned()),
                unsaved: modified,
            },
        }
    }
}

fn strip_scheme(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, rest)| rest)
}

/// Estado Rust del `PlaylistModel`.
#[derive(Default)]
pub struct PlaylistModelRust {
    current_index: i32,
    count: i32,
    origin_kind: i32,
    origin_name: QString,
    unsaved: bool,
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
                let (rows, current, origin) = service.with_playlist(|p| {
                    let rows: Vec<RowData> = p.items().iter().map(RowData::from_item).collect();
                    (rows, p.current_index(), OriginData::from_playlist(p))
                });
                if thread
                    .queue(move |model| model.sync(rows, current, origin))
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
    /// Aplica la playlist nueva (hilo de Qt): inserta los tramos nuevos,
    /// reinicia si cambió de otra forma (otra carpeta, quitar, mover) y avisa
    /// de los títulos y duraciones que se completaron (URLs resueltas).
    fn sync(
        mut self: Pin<&mut Self>,
        rows: Vec<RowData>,
        current: Option<usize>,
        origin: OriginData,
    ) {
        let old: Vec<PathBuf> = self.rust().rows.iter().map(|r| r.path.clone()).collect();
        let new_paths: Vec<PathBuf> = rows.iter().map(|r| r.path.clone()).collect();
        let make_row = RowData::row;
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
            RowsChange::Remove(idx) => {
                if let Ok(row) = i32::try_from(idx) {
                    self.as_mut()
                        .begin_remove_rows(&QModelIndex::default(), row, row);
                    self.as_mut().rust_mut().rows.remove(idx);
                    self.as_mut().end_remove_rows();
                }
            }
            RowsChange::Move { from, to } => {
                // Qt pide el destino como «antes de qué fila» en la lista vieja.
                let dest = if to > from { to + 1 } else { to };
                if let (Ok(src), Ok(dest)) = (i32::try_from(from), i32::try_from(dest)) {
                    let root = QModelIndex::default();
                    if self.as_mut().begin_move_rows(&root, src, src, &root, dest) {
                        let moved = self.as_mut().rust_mut().rows.remove(from);
                        self.as_mut().rust_mut().rows.insert(to, moved);
                        self.as_mut().end_move_rows();
                    }
                }
            }
            RowsChange::Reset => {
                self.as_mut().begin_reset_model();
                self.as_mut().rust_mut().rows = rows.iter().map(make_row).collect();
                self.as_mut().end_reset_model();
            }
        }
        // Mismas filas, metadatos nuevos.
        for (idx, data) in rows.iter().enumerate() {
            let Some(row) = self.rust().rows.get(idx) else {
                break;
            };
            if row.path != data.path || (row.title == data.title && row.duration == data.duration) {
                continue;
            }
            {
                let mut this = self.as_mut();
                let mut rust = this.as_mut().rust_mut();
                rust.rows[idx].title = data.title.clone();
                rust.rows[idx].duration = data.duration;
            }
            let Ok(row) = i32::try_from(idx) else {
                continue;
            };
            let index = self.index(row, 0, &QModelIndex::default());
            let mut roles = QVector::<i32>::default();
            roles.append(ROLE_TITLE);
            roles.append(ROLE_DURATION);
            self.as_mut().data_changed(&index, &index, &roles);
        }
        if origin.kind != self.rust().origin_kind {
            self.as_mut().rust_mut().origin_kind = origin.kind;
            self.as_mut().origin_kind_changed();
        }
        let name = QString::from(origin.name.as_str());
        if name != self.rust().origin_name {
            self.as_mut().rust_mut().origin_name = name;
            self.as_mut().origin_name_changed();
        }
        if origin.unsaved != self.rust().unsaved {
            self.as_mut().rust_mut().unsaved = origin.unsaved;
            self.as_mut().unsaved_changed();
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
        // Las URL no tienen miniatura (sería abrir el stream por la red).
        if row.preview.is_some() || row.remote {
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

    pub fn remove(&self, row: i32) {
        let (Ok(row), Some(ctx)) = (usize::try_from(row), context()) else {
            return;
        };
        intent::try_send(&ctx.intents, UiIntent::RemoveItem(row));
    }

    pub fn move_row(&self, from: i32, to: i32) {
        let (Ok(from), Ok(to), Some(ctx)) = (usize::try_from(from), usize::try_from(to), context())
        else {
            return;
        };
        intent::try_send(&ctx.intents, UiIntent::MoveItem { from, to });
    }

    pub fn add_files(&self, urls: &QString) {
        let Some(ctx) = context() else { return };
        let paths = local_paths(urls);
        if !paths.is_empty() {
            intent::try_send(&ctx.intents, UiIntent::AddItems(paths));
        }
    }

    pub fn add_url(&self, text: &QString) {
        let (Some(url), Some(ctx)) = (web_url(&String::from(text)), context()) else {
            return;
        };
        intent::try_send(&ctx.intents, UiIntent::AddItems(vec![PathBuf::from(url)]));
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
            ROLE_REMOTE => QVariant::from(&row.remote),
            ROLE_DURATION => QVariant::from(&QString::from(duration_text(row.duration).as_str())),
            _ => QVariant::default(),
        }
    }

    pub fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut roles = QHash::<QHashPair_i32_QByteArray>::default();
        roles.insert(ROLE_TITLE, QByteArray::from("title"));
        roles.insert(ROLE_PATH, QByteArray::from("path"));
        roles.insert(ROLE_PREVIEW, QByteArray::from("preview"));
        roles.insert(ROLE_REMOTE, QByteArray::from("remote"));
        roles.insert(ROLE_DURATION, QByteArray::from("durationText"));
        roles
    }

    pub fn row_count(&self, _parent: &QModelIndex) -> i32 {
        i32::try_from(self.rust().rows.len()).unwrap_or(i32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn durations_like_the_osd() {
        assert_eq!(duration_text(-1.0), "");
        assert_eq!(duration_text(f64::NAN), "");
        assert_eq!(duration_text(0.0), "0:00");
        assert_eq!(duration_text(61.9), "1:01");
        assert_eq!(duration_text(3_725.0), "1:02:05");
    }

    #[test]
    fn origins_for_the_header() {
        let folder = Playlist::with_current(MediaItem::from_path("/v/Serie/a.mkv"));
        assert_eq!(
            OriginData::from_playlist(&folder),
            OriginData {
                kind: 0,
                name: "Serie".into(),
                unsaved: false
            }
        );
        let selection = |paths: &[&str]| {
            let items = paths.iter().map(MediaItem::from_path);
            Playlist::from_items(PlaylistOrigin::Selection, items, Some(0))
        };
        let mut chosen = selection(&["/v/Serie/b.mkv", "/v/Serie/a.mkv"]);
        let origin = OriginData::from_playlist(&chosen);
        assert_eq!((origin.kind, origin.name.as_str()), (5, "Serie"));
        assert!(!origin.unsaved, "abrir otra cosa no la pierde");
        chosen.remove(0);
        assert!(OriginData::from_playlist(&chosen).unsaved);
        let spread = OriginData::from_playlist(&selection(&["/v/Serie/b.mkv", "/v/a.mkv"]));
        assert_eq!((spread.kind, spread.name.as_str()), (5, ""));

        let item = || MediaItem::from_path("/v/a.mkv");
        let library = PlaylistOrigin::Manual {
            name: Some("favoritos".into()),
            file: None,
        };
        let mut list = Playlist::from_items(library, [item()], Some(0));
        assert_eq!(OriginData::from_playlist(&list).kind, 1);
        assert!(!OriginData::from_playlist(&list).unsaved);
        list.push(MediaItem::from_path("/v/b.mkv"));
        assert!(OriginData::from_playlist(&list).unsaved, "editada");

        let file = PlaylistOrigin::Manual {
            name: None,
            file: Some("/l/lista.m3u8".into()),
        };
        let origin = OriginData::from_playlist(&Playlist::from_items(file, [item()], Some(0)));
        assert_eq!((origin.kind, origin.name.as_str()), (2, "lista"));
        let unnamed = OriginData::from_playlist(&Playlist::from_items(
            PlaylistOrigin::manual(),
            [item()],
            None,
        ));
        assert_eq!((unnamed.kind, unnamed.unsaved), (3, true));
        let remote = PlaylistOrigin::Remote {
            url: "https://youtu.be/x".into(),
            title: None,
        };
        let origin = OriginData::from_playlist(&Playlist::from_items(remote, [item()], None));
        assert_eq!((origin.kind, origin.name.as_str()), (4, "youtu.be/x"));
    }

    #[test]
    fn untitled_urls_have_an_empty_title() {
        let row = RowData::from_item(&MediaItem::from_path("https://youtu.be/x"));
        assert!(row.remote);
        assert_eq!(row.title, "");
        let row = RowData::from_item(&MediaItem::remote(
            "https://youtu.be/x",
            Some("Charla".into()),
            Some(Duration::from_secs(90)),
        ));
        assert_eq!((row.title.as_str(), row.duration), ("Charla", 90.0));
    }
}
