//! Opciones base de libmpv: aceleración por hardware y RAM acotada (§1, §2.2).

use std::collections::BTreeMap;

use antea_core::config::Config;

use crate::handle::MpvHandle;
use crate::Result;

/// Modo de salida de video del motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineMode {
    /// La GUI dibuja los frames con `mpv_render_context` (`vo=libmpv`).
    Gui,
    /// mpv abre su propia ventana (`vo=gpu`); útil para la CLI.
    Window,
    /// Sin video ni audio (`vo=null`, `ao=null`): tests e inspección.
    Headless,
}

/// Tope de caché de lectura hacia delante del demuxer.
pub(crate) const DEMUXER_MAX_BYTES: &str = "64MiB";
/// Tope de caché hacia atrás del demuxer.
pub(crate) const DEMUXER_MAX_BACK_BYTES: &str = "16MiB";

/// Opciones que el usuario nunca puede cambiar en cualquier modo.
const ALWAYS_BLOCKED: &[&str] = &["wid", "input-ipc-server"];
/// Opciones bloqueadas además en modo GUI (rompen el render embebido).
const GUI_BLOCKED: &[&str] = &["vo", "gpu-context", "gpu-api"];

/// Opciones efectivas que se fijan antes de `mpv_initialize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MpvSettings {
    mode: EngineMode,
    options: BTreeMap<String, String>,
    ignored: Vec<String>,
}

impl MpvSettings {
    /// Defaults obligatorios + `Config::effective_mpv_options()` encima,
    /// salvo las opciones de la lista negra (se ignoran con `warn!`).
    pub(crate) fn new(config: &Config, mode: EngineMode) -> Self {
        let mut options: BTreeMap<String, String> = defaults(mode)
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let mut ignored = Vec::new();
        for (name, value) in config.effective_mpv_options() {
            if is_blocked(mode, &name) {
                tracing::warn!(option = %name, ?mode, "opción de mpv no permitida; se ignora");
                ignored.push(name);
            } else {
                options.insert(name, value);
            }
        }
        Self {
            mode,
            options,
            ignored,
        }
    }

    /// Modo del motor.
    pub(crate) fn mode(&self) -> EngineMode {
        self.mode
    }

    /// Opciones efectivas (ordenadas por nombre).
    pub(crate) fn options(&self) -> &BTreeMap<String, String> {
        &self.options
    }

    /// Opciones de usuario descartadas por la lista negra.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn ignored(&self) -> &[String] {
        &self.ignored
    }

    /// Fija todas las opciones en un handle sin inicializar.
    pub(crate) fn apply(&self, handle: &MpvHandle) -> Result<()> {
        for (name, value) in &self.options {
            handle.set_option_string(name, value)?;
        }
        Ok(())
    }

    /// Filtra opciones para aplicarlas en caliente (`ApplyOptions`), con la
    /// misma lista negra que al arrancar. Las que pasan se aplican después con
    /// `mpv_set_property_async` sin reiniciar el contexto.
    pub(crate) fn runtime_options(
        &self,
        options: &BTreeMap<String, String>,
    ) -> Vec<(String, String)> {
        options
            .iter()
            .filter(|(name, _)| {
                let blocked = is_blocked(self.mode, name);
                if blocked {
                    tracing::warn!(option = %name, "opción de mpv no modificable en caliente; se ignora");
                }
                !blocked
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

fn is_blocked(mode: EngineMode, name: &str) -> bool {
    ALWAYS_BLOCKED.contains(&name) || (mode == EngineMode::Gui && GUI_BLOCKED.contains(&name))
}

fn defaults(mode: EngineMode) -> Vec<(&'static str, &'static str)> {
    let mut d = vec![
        ("hwdec", "auto-safe"),
        ("demuxer-max-bytes", DEMUXER_MAX_BYTES),
        ("demuxer-max-back-bytes", DEMUXER_MAX_BACK_BYTES),
        ("cache", "auto"),
        // No leer mpv.conf ni scripts del usuario salvo que se pida.
        ("config", "no"),
        ("load-scripts", "no"),
        ("ytdl", "no"),
        ("input-default-bindings", "no"),
        ("input-terminal", "no"),
        ("terminal", "no"),
        ("osc", "no"),
        ("idle", "yes"),
    ];
    match mode {
        EngineMode::Gui => d.push(("vo", "libmpv")),
        EngineMode::Window => {
            d.push(("vo", "gpu"));
            d.push(("force-window", "yes"));
            d.push(("input-vo-keyboard", "no"));
        }
        EngineMode::Headless => {
            d.push(("vo", "null"));
            d.push(("ao", "null"));
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(pairs: &[(&str, &str)]) -> Config {
        let mut config = Config::default();
        for (k, v) in pairs {
            config.mpv_options.insert((*k).into(), (*v).into());
        }
        config
    }

    #[test]
    fn mandatory_defaults() {
        let s = MpvSettings::new(&Config::default(), EngineMode::Gui);
        let o = s.options();
        assert_eq!(o["hwdec"], "auto-safe");
        assert_eq!(o["vo"], "libmpv");
        assert_eq!(o["demuxer-max-bytes"], "64MiB");
        assert_eq!(o["demuxer-max-back-bytes"], "16MiB");
        assert_eq!(o["config"], "no");
        let headless = MpvSettings::new(&Config::default(), EngineMode::Headless);
        assert_eq!(headless.options()["vo"], "null");
        assert_eq!(headless.options()["ao"], "null");
    }

    #[test]
    fn user_options_override_defaults() {
        let s = MpvSettings::new(
            &config(&[("hwdec", "no"), ("demuxer-max-bytes", "32MiB")]),
            EngineMode::Headless,
        );
        assert_eq!(s.options()["hwdec"], "no");
        assert_eq!(s.options()["demuxer-max-bytes"], "32MiB");
        assert!(s.ignored().is_empty());
    }

    #[test]
    fn blacklisted_user_options_are_ignored() {
        let user = config(&[("vo", "gpu"), ("wid", "1234"), ("volume", "50")]);
        let gui = MpvSettings::new(&user, EngineMode::Gui);
        assert_eq!(gui.options()["vo"], "libmpv");
        assert!(!gui.options().contains_key("wid"));
        assert_eq!(gui.options()["volume"], "50");
        assert_eq!(gui.ignored(), ["vo", "wid"]);

        // Fuera del modo GUI, `vo` sí es configurable; `wid` nunca.
        let window = MpvSettings::new(&user, EngineMode::Window);
        assert_eq!(window.options()["vo"], "gpu");
        assert_eq!(window.ignored(), ["wid"]);

        let runtime = gui.runtime_options(&user.mpv_options);
        assert_eq!(runtime, vec![("volume".to_owned(), "50".to_owned())]);
    }

    #[test]
    fn limits_are_applied_to_libmpv() {
        let s = MpvSettings::new(
            &config(&[("demuxer-max-back-bytes", "8MiB")]),
            EngineMode::Headless,
        );
        let handle = MpvHandle::new().unwrap();
        s.apply(&handle).unwrap();
        handle.initialize().unwrap();
        assert_eq!(
            handle.get_property_string("demuxer-max-bytes").as_deref(),
            Some("67108864")
        );
        assert_eq!(
            handle
                .get_property_string("demuxer-max-back-bytes")
                .as_deref(),
            Some("8388608")
        );
        assert_eq!(
            handle.get_property_string("hwdec").as_deref(),
            Some("auto-safe")
        );
    }
}
