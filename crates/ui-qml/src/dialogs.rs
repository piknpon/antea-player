//! Diálogos de archivos del escritorio.
//!
//! Qt Quick trae los suyos, que no se parecen a nada del escritorio ni salen
//! traducidos. Con el tema de plataforma `xdgdesktopportal`, Qt se los pide al
//! portal: se abre el selector que tenga configurado el usuario, hijo de la
//! ventana del reproductor.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use antea_core::model::is_remote;

/// Lo que declara quien instala `xdg-desktop-portal`.
const SERVICE: &str = "dbus-1/services/org.freedesktop.portal.Desktop.service";

/// Tema de plataforma de Qt que usa el portal, si el equipo lo tiene. Sin él,
/// Qt no abriría nada, así que se dejan sus diálogos (`None`).
///
/// Solo mira si está instalado (unos cuantos `stat`): preguntar por D-Bus
/// retrasaría el arranque.
pub fn platform_theme() -> Option<&'static str> {
    let dirs = data_dirs(
        std::env::var_os("XDG_DATA_HOME"),
        std::env::var_os("XDG_DATA_DIRS"),
    );
    has_portal(&dirs).then_some("xdgdesktopportal")
}

/// Carpeta donde empieza un diálogo si se está viendo `path`. Una URL no tiene,
/// y Qt no sabe nombrar las que no son UTF-8: ahí decide el selector.
pub fn folder_of(path: &Path) -> Option<&str> {
    if is_remote(path) || !path.is_absolute() {
        return None;
    }
    path.parent()?.to_str()
}

fn data_dirs(home: Option<OsString>, shared: Option<OsString>) -> Vec<PathBuf> {
    let shared = shared
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .map(PathBuf::from)
        .chain(std::env::split_paths(&shared))
        .filter(|dir| dir.is_absolute())
        .collect()
}

fn has_portal(dirs: &[PathBuf]) -> bool {
    dirs.iter().any(|dir| dir.join(SERVICE).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portal_is_used_only_if_it_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let (empty, full) = (dir.path().join("vacía"), dir.path().join("llena"));
        std::fs::create_dir_all(full.join("dbus-1/services")).unwrap();
        std::fs::write(full.join(SERVICE), "").unwrap();
        assert!(!has_portal(&[]));
        assert!(!has_portal(std::slice::from_ref(&empty)));
        assert!(has_portal(&[empty, full]));
    }

    #[test]
    fn dialogs_start_next_to_the_current_video() {
        use std::os::unix::ffi::OsStrExt;
        let of = |path: &str| folder_of(Path::new(path)).map(str::to_owned);
        assert_eq!(of("/v/Serie ñ/1.mkv").as_deref(), Some("/v/Serie ñ"));
        assert_eq!(of("https://example.com/v/1.mkv"), None);
        assert_eq!(of("suelto.mkv"), None);
        let odd = std::ffi::OsStr::from_bytes(b"/v/\xff/1.mkv");
        assert_eq!(folder_of(Path::new(odd)), None);
    }

    #[test]
    fn data_dirs_have_the_usual_defaults() {
        let usual = ["/usr/local/share", "/usr/share"].map(PathBuf::from);
        assert_eq!(data_dirs(None, None), usual);
        assert_eq!(data_dirs(None, Some("".into())), usual);
        assert_eq!(
            data_dirs(Some("/casa/datos".into()), Some("relativa:/a:/b".into())),
            ["/casa/datos", "/a", "/b"].map(PathBuf::from)
        );
    }
}
