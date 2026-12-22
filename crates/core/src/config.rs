//! Modelo de configuración (perfiles, atajos, opciones de `mpv`).

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::TrackKind;
use crate::resume::ResumePolicy;
use crate::{Error, Result};

/// Configuración completa de antea-player (se lee de `config.toml`).
///
/// Todos los campos tienen valor por defecto: un archivo vacío es válido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Perfil activo (clave de `profiles`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_profile: Option<String>,
    /// Opciones base de `mpv` (`clave = "valor"`).
    pub mpv_options: BTreeMap<String, String>,
    /// Perfiles con opciones que se aplican sobre las base.
    pub profiles: BTreeMap<String, Profile>,
    /// Atajos de teclado: nombre de tecla → acción.
    pub keybindings: BTreeMap<String, Action>,
    /// Ajustes de *resume*.
    pub resume: ResumeSettings,
    /// Topes de cachés auxiliares.
    pub cache: CacheSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            active_profile: None,
            mpv_options: BTreeMap::new(),
            profiles: BTreeMap::new(),
            keybindings: default_keybindings(),
            resume: ResumeSettings::default(),
            cache: CacheSettings::default(),
        }
    }
}

impl Config {
    /// Perfil activo, si existe.
    pub fn active(&self) -> Option<&Profile> {
        self.active_profile
            .as_ref()
            .and_then(|name| self.profiles.get(name))
    }

    /// Opciones de `mpv` efectivas: las base con el perfil activo encima.
    /// Un perfil activo inexistente se ignora (ver [`Config::validate`]).
    pub fn effective_mpv_options(&self) -> BTreeMap<String, String> {
        let mut options = self.mpv_options.clone();
        if let Some(profile) = self.active() {
            options.extend(
                profile
                    .mpv_options
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
        }
        options
    }

    /// Comprueba la coherencia interna.
    pub fn validate(&self) -> Result<()> {
        if let Some(name) = &self.active_profile {
            if !self.profiles.contains_key(name) {
                return Err(Error::Config(format!(
                    "el perfil activo `{name}` no existe"
                )));
            }
        }
        if !(0.0..=1.0).contains(&self.resume.max_ratio) {
            return Err(Error::Config(format!(
                "resume.max_ratio debe estar en 0..=1 (es {})",
                self.resume.max_ratio
            )));
        }
        Ok(())
    }
}

/// Conjunto de opciones de `mpv` con nombre. En TOML:
///
/// ```toml
/// [profiles.anime]
/// deband = "yes"
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Profile {
    /// Opciones del perfil.
    pub mpv_options: BTreeMap<String, String>,
}

/// Acción asignable a un atajo. En TOML: `"Space" = "play-pause"`,
/// `"a" = { next-track = "audio" }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    /// Alternar pausa.
    PlayPause,
    /// Saltar hacia delante.
    SeekForward,
    /// Saltar hacia atrás.
    SeekBackward,
    /// Subir volumen.
    VolumeUp,
    /// Bajar volumen.
    VolumeDown,
    /// Pasar a la siguiente pista del tipo indicado.
    NextTrack(TrackKind),
    /// Alternar pantalla completa.
    ToggleFullscreen,
    /// Siguiente ítem de la playlist.
    NextItem,
    /// Ítem anterior de la playlist.
    PrevItem,
    /// Salir.
    Quit,
}

fn default_keybindings() -> BTreeMap<String, Action> {
    [
        ("Space", Action::PlayPause),
        ("Right", Action::SeekForward),
        ("Left", Action::SeekBackward),
        ("Up", Action::VolumeUp),
        ("Down", Action::VolumeDown),
        ("a", Action::NextTrack(TrackKind::Audio)),
        ("s", Action::NextTrack(TrackKind::Sub)),
        ("f", Action::ToggleFullscreen),
        ("n", Action::NextItem),
        ("p", Action::PrevItem),
        ("q", Action::Quit),
    ]
    .into_iter()
    .map(|(k, a)| (k.to_owned(), a))
    .collect()
}

/// Ajustes de *resume*.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResumeSettings {
    /// Guardar y aplicar puntos de reproducción.
    pub enabled: bool,
    /// Posición mínima (s) para guardar/aplicar.
    pub min_position_secs: u64,
    /// Fracción a partir de la cual el archivo cuenta como visto.
    pub max_ratio: f64,
    /// Intervalo mínimo (s) entre guardados durante la reproducción.
    pub save_interval_secs: u64,
}

impl Default for ResumeSettings {
    fn default() -> Self {
        let policy = ResumePolicy::default();
        Self {
            enabled: true,
            min_position_secs: policy.min_position.as_secs(),
            max_ratio: policy.max_ratio,
            save_interval_secs: 5,
        }
    }
}

impl ResumeSettings {
    /// Política pura equivalente.
    pub fn policy(&self) -> ResumePolicy {
        ResumePolicy {
            min_position: Duration::from_secs(self.min_position_secs),
            max_ratio: self.max_ratio,
        }
    }

    /// Intervalo de guardado (mínimo 1 s).
    pub fn save_interval(&self) -> Duration {
        Duration::from_secs(self.save_interval_secs.max(1))
    }
}

/// Topes de memoria de cachés auxiliares (§4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheSettings {
    /// Tope en bytes de la caché de previews de la playlist.
    pub preview_max_bytes: u64,
}

impl Default for CacheSettings {
    fn default() -> Self {
        Self {
            preview_max_bytes: 32 * 1024 * 1024,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn default_roundtrips_through_toml() {
        let config = Config::default();
        let text = toml::to_string(&config).expect("serializa");
        let back: Config = toml::from_str(&text).expect("deserializa");
        assert_eq!(back, config);
    }

    #[test]
    fn full_config_roundtrips_through_toml() {
        let mut config = Config {
            active_profile: Some("anime".into()),
            mpv_options: opts(&[("hwdec", "auto-safe")]),
            ..Config::default()
        };
        config.profiles.insert(
            "anime".into(),
            Profile {
                mpv_options: opts(&[("deband", "yes")]),
            },
        );
        let text = toml::to_string(&config).expect("serializa");
        let back: Config = toml::from_str(&text).expect("deserializa");
        assert_eq!(back, config);
    }

    #[test]
    fn empty_file_is_default() {
        let config: Config = toml::from_str("").unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn readable_toml_syntax() {
        let text = r#"
            active_profile = "lowpower"
            [mpv_options]
            hwdec = "auto-safe"
            [profiles.lowpower]
            hwdec = "no"
            [keybindings]
            "Space" = "play-pause"
            "a" = { next-track = "audio" }
            [resume]
            save_interval_secs = 10
        "#;
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(
            config.keybindings.get("a"),
            Some(&Action::NextTrack(TrackKind::Audio))
        );
        assert_eq!(
            config.keybindings.len(),
            2,
            "una tabla explícita reemplaza los atajos"
        );
        assert_eq!(config.resume.save_interval(), Duration::from_secs(10));
        assert!(config.resume.enabled);
        assert_eq!(config.effective_mpv_options(), opts(&[("hwdec", "no")]));
    }

    #[test]
    fn effective_options_merge_active_profile() {
        let mut config = Config {
            mpv_options: opts(&[("hwdec", "auto-safe"), ("volume-max", "100")]),
            ..Config::default()
        };
        config.profiles.insert(
            "hq".into(),
            Profile {
                mpv_options: opts(&[("hwdec", "no"), ("scale", "ewa_lanczos")]),
            },
        );
        assert_eq!(config.effective_mpv_options(), config.mpv_options);

        config.active_profile = Some("hq".into());
        assert_eq!(
            config.effective_mpv_options(),
            opts(&[
                ("hwdec", "no"),
                ("scale", "ewa_lanczos"),
                ("volume-max", "100")
            ])
        );
        assert!(config.validate().is_ok());

        config.active_profile = Some("missing".into());
        assert_eq!(config.effective_mpv_options(), config.mpv_options);
        assert!(matches!(config.validate(), Err(Error::Config(_))));
    }
}
