//! Modelo de configuración (perfiles, atajos, opciones de `mpv`).

use std::collections::BTreeMap;
use std::path::PathBuf;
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
    /// Idioma de la interfaz gráfica (se aplica al arrancar).
    pub language: Language,
    /// Videos en línea con yt-dlp.
    pub ytdl: YtdlSettings,
}

/// Idioma de la interfaz. En TOML: `language = "auto"` (por defecto), `"es"` o `"en"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Según el sistema: español si el locale es español; si no, inglés.
    #[default]
    Auto,
    /// Español.
    Es,
    /// Inglés.
    En,
}

impl Language {
    /// Interpreta un valor (p. ej. de `ANTEA_LANG`): `es`, `es_ES.UTF-8`, `en`…
    pub fn parse(value: &str) -> Option<Self> {
        let lang = value.trim().to_ascii_lowercase();
        match lang.get(..2) {
            Some("es") => Some(Self::Es),
            Some("en") => Some(Self::En),
            _ if lang == "auto" => Some(Self::Auto),
            _ => None,
        }
    }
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
            language: Language::Auto,
            ytdl: YtdlSettings::default(),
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
    /// Alternar el silencio.
    ToggleMute,
    /// Abrir o cerrar la lista de la carpeta (solo GUI).
    TogglePlaylist,
    /// Abrir el panel de pistas (solo GUI).
    ShowTracks,
    /// Salir.
    Quit,
    /// Abrir una URL (solo GUI).
    OpenUrl,
    /// Guardar la playlist actual en la biblioteca (solo GUI).
    SavePlaylist,
    /// Abrir o cerrar la biblioteca de playlists (solo GUI).
    ToggleLibrary,
}

fn default_keybindings() -> BTreeMap<String, Action> {
    [
        ("Space", Action::PlayPause),
        ("Right", Action::SeekForward),
        ("Left", Action::SeekBackward),
        ("Up", Action::VolumeUp),
        ("Down", Action::VolumeDown),
        ("M", Action::ToggleMute),
        ("A", Action::NextTrack(TrackKind::Audio)),
        ("S", Action::NextTrack(TrackKind::Sub)),
        ("F", Action::ToggleFullscreen),
        ("N", Action::NextItem),
        ("P", Action::PrevItem),
        ("Q", Action::Quit),
        // Atajos vim (DESIGN §8): h/l saltan, k/j suben/bajan el volumen.
        ("H", Action::SeekBackward),
        ("L", Action::SeekForward),
        ("K", Action::VolumeUp),
        ("J", Action::VolumeDown),
        ("Tab", Action::TogglePlaylist),
        ("T", Action::ShowTracks),
        ("Ctrl+U", Action::OpenUrl),
        ("Ctrl+S", Action::SavePlaylist),
        ("B", Action::ToggleLibrary),
    ]
    .into_iter()
    .map(|(k, a)| (k.to_owned(), a))
    .collect()
}

/// Normaliza un atajo a su forma canónica (texto portable de `QKeySequence`):
/// modificadores en orden fijo `Ctrl+Alt+Shift+Meta+` y la tecla con su
/// nombre Qt (`Space`, `Left`, `Esc`, `PgUp`, `F5`, …); las letras van en
/// mayúscula, como en Qt. Devuelve `None` si no es un atajo válido.
///
/// ```
/// use antea_core::config::canonical_key;
/// assert_eq!(canonical_key("shift+ctrl+a").as_deref(), Some("Ctrl+Shift+A"));
/// assert_eq!(canonical_key("pageup").as_deref(), Some("PgUp"));
/// assert_eq!(canonical_key("Ctrl++").as_deref(), Some("Ctrl++"));
/// assert_eq!(canonical_key("Ctrl+Nada"), None);
/// ```
pub fn canonical_key(text: &str) -> Option<String> {
    let text = text.trim();
    let (mods, key) = match text.strip_suffix("++") {
        Some(rest) => (rest, "+"),
        None if text == "+" => ("", "+"),
        None => match text.rsplit_once('+') {
            Some((mods, key)) => (mods, key),
            None => ("", text),
        },
    };
    let mut flags = [false; 4];
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        let idx = match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 0,
            "alt" => 1,
            "shift" => 2,
            "meta" | "super" | "win" => 3,
            _ => return None,
        };
        if std::mem::replace(&mut flags[idx], true) {
            return None;
        }
    }
    let key = key_name(key)?;
    let mut out = String::new();
    for (on, name) in flags.iter().zip(["Ctrl+", "Alt+", "Shift+", "Meta+"]) {
        if *on {
            out.push_str(name);
        }
    }
    out.push_str(&key);
    Some(out)
}

fn key_name(key: &str) -> Option<String> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (!c.is_whitespace() && !c.is_control()).then(|| c.to_uppercase().collect());
    }
    let lower = key.to_ascii_lowercase();
    let named = match lower.as_str() {
        "space" => "Space",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        "return" | "enter" => "Return",
        "esc" | "escape" => "Esc",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "del" | "delete" => "Del",
        "ins" | "insert" => "Ins",
        "home" => "Home",
        "end" => "End",
        "pgup" | "pageup" => "PgUp",
        "pgdown" | "pagedown" => "PgDown",
        "plus" => "+",
        "minus" => "-",
        _ => {
            let n: u8 = lower.strip_prefix('f')?.parse().ok()?;
            return (1..=24).contains(&n).then(|| format!("F{n}"));
        }
    };
    Some(named.to_owned())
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

/// Videos en línea (yt-dlp). En TOML:
///
/// ```toml
/// [ytdl]
/// enabled = true
/// path = "/usr/bin/yt-dlp"   # opcional; por defecto se busca en el PATH
/// format = "bestvideo[height<=?1080]+bestaudio/best"
/// timeout_secs = 20
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct YtdlSettings {
    /// Permitir abrir URLs con yt-dlp.
    pub enabled: bool,
    /// Ejecutable de yt-dlp; `None` lo busca en el `PATH`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// Selector de formato de yt-dlp (lo aplica mpv al reproducir).
    pub format: String,
    /// Tiempo máximo (s) para resolver una URL.
    pub timeout_secs: u64,
}

/// Selector de formato por defecto: hasta 1080p.
pub const DEFAULT_YTDL_FORMAT: &str = "bestvideo[height<=?1080]+bestaudio/best";

impl Default for YtdlSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            path: None,
            format: DEFAULT_YTDL_FORMAT.to_owned(),
            timeout_secs: 20,
        }
    }
}

impl YtdlSettings {
    /// Tiempo máximo para resolver una URL (mínimo 1 s).
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.max(1))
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
    fn language_values() {
        assert_eq!(Language::parse("es"), Some(Language::Es));
        assert_eq!(Language::parse("es_ES.UTF-8"), Some(Language::Es));
        assert_eq!(Language::parse("EN"), Some(Language::En));
        assert_eq!(Language::parse("auto"), Some(Language::Auto));
        assert_eq!(Language::parse("fr"), None);
        let config: Config = toml::from_str("language = \"en\"").unwrap();
        assert_eq!(config.language, Language::En);
        assert_eq!(Config::default().language, Language::Auto);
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
    fn partial_ytdl_section_keeps_defaults() {
        let config: Config = toml::from_str("[ytdl]\npath = \"/opt/yt-dlp\"\n").unwrap();
        assert_eq!(
            config.ytdl,
            YtdlSettings {
                path: Some("/opt/yt-dlp".into()),
                ..YtdlSettings::default()
            }
        );
        assert!(config.ytdl.enabled);
        assert_eq!(config.ytdl.format, DEFAULT_YTDL_FORMAT);
        assert_eq!(config.ytdl.timeout(), Duration::from_secs(20));

        let config: Config = toml::from_str("[ytdl]\nenabled = false\ntimeout_secs = 0").unwrap();
        assert!(!config.ytdl.enabled);
        assert_eq!(config.ytdl.timeout(), Duration::from_secs(1), "mínimo 1 s");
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
    fn canonical_keys() {
        let ok = [
            ("a", "A"),
            ("A", "A"),
            ("space", "Space"),
            ("Right", "Right"),
            ("ctrl+o", "Ctrl+O"),
            ("Shift+Ctrl+Left", "Ctrl+Shift+Left"),
            ("meta+alt+f11", "Alt+Meta+F11"),
            ("+", "+"),
            ("Ctrl++", "Ctrl++"),
            ("Shift+plus", "Shift++"),
            ("escape", "Esc"),
            ("[", "["),
        ];
        for (input, expected) in ok {
            assert_eq!(canonical_key(input).as_deref(), Some(expected), "{input}");
        }
        for bad in [
            "",
            "Ctrl+",
            "Hyper+a",
            "Ctrl+Ctrl+a",
            "F25",
            "F0",
            "ab",
            "Nada",
        ] {
            assert_eq!(canonical_key(bad), None, "{bad:?}");
        }
        for key in default_keybindings().keys() {
            assert!(
                canonical_key(key).is_some(),
                "atajo por defecto no válido: {key}"
            );
        }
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
