//! `PaletteSource`: la paleta de antea-colors para el singleton `Theme` de QML.
//!
//! Expone los roles como un objeto JSON (`{"bg":"#0d0d0d",…}`) que `Theme.qml`
//! convierte con `JSON.parse`; cambia en caliente cuando antea-colors reescribe
//! `current.json` (sin sondeo: lo vigila `antea_storage::PaletteWatcher`).

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        /// Roles → colores en JSON; `"{}"` hasta que haya paleta.
        #[qproperty(QString, colors_json, READ, NOTIFY)]
        type PaletteSource = super::PaletteSourceRust;
    }

    impl cxx_qt::Threading for PaletteSource {}
    impl cxx_qt::Initialize for PaletteSource {}
}

use std::pin::Pin;

use antea_storage::Palette;
use cxx_qt::{CxxQtType, Initialize, Threading};
use cxx_qt_lib::QString;

use crate::app::context;

/// Estado Rust del `PaletteSource`.
pub struct PaletteSourceRust {
    colors_json: QString,
}

impl Default for PaletteSourceRust {
    fn default() -> Self {
        Self {
            colors_json: QString::from("{}"),
        }
    }
}

impl Initialize for qobject::PaletteSource {
    fn initialize(self: Pin<&mut Self>) {
        let Some(ctx) = context() else { return };
        let mut palette = ctx.palette.clone();
        let thread = self.qt_thread();
        ctx.runtime.spawn(async move {
            loop {
                let json = palette_json(&palette.borrow_and_update());
                if thread.queue(move |source| source.set_json(json)).is_err() {
                    break; // el objeto se destruyó
                }
                if palette.changed().await.is_err() {
                    break;
                }
            }
        });
    }
}

impl qobject::PaletteSource {
    fn set_json(mut self: Pin<&mut Self>, json: String) {
        let json = QString::from(json.as_str());
        if self.rust().colors_json == json {
            return;
        }
        self.as_mut().rust_mut().colors_json = json;
        self.as_mut().colors_json_changed();
    }
}

/// `{"bg":"#0d0d0d",…}` (los valores ya están validados como colores).
pub fn palette_json(palette: &Palette) -> String {
    serde_json::to_string(palette).unwrap_or_else(|_| "{}".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_object() {
        let mut palette = Palette::new();
        assert_eq!(palette_json(&palette), "{}");
        palette.insert("bg".into(), "#0d0d0d".into());
        palette.insert("surface_high".into(), "#222222".into());
        assert_eq!(
            palette_json(&palette),
            r##"{"bg":"#0d0d0d","surface_high":"#222222"}"##
        );
    }
}
