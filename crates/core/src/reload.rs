//! Recarga en caliente sin reiniciar el motor (§3 Lazy Reload).
//!
//! Los adaptadores vigilan el disco (con *debounce*) y publican la nueva
//! [`Config`] en un `watch` o un [`SubtitleChanged`] en un canal acotado; este
//! caso de uso los traduce a órdenes del motor.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::model::PlayerCommand;
use crate::ports::PlaybackEngine;

/// Un subtítulo externo vigilado cambió en disco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleChanged(pub PathBuf);

/// Opciones de mpv efectivas nuevas o modificadas entre dos configuraciones.
/// Las eliminadas no pueden deshacerse en caliente y se ignoran.
pub fn options_diff(old: &Config, new: &Config) -> BTreeMap<String, String> {
    let before = old.effective_mpv_options();
    new.effective_mpv_options()
        .into_iter()
        .filter(|(k, v)| before.get(k) != Some(v))
        .collect()
}

/// Lanza la tarea que aplica `ApplyOptions(diff)` al cambiar la configuración
/// y `ReloadSubs` al cambiar un subtítulo. Termina al cancelarse `cancel` o
/// al cerrarse ambas fuentes.
///
/// # Panics
/// Si se llama fuera de un runtime de `tokio`.
pub fn spawn_hot_reload(
    engine: Arc<dyn PlaybackEngine>,
    mut config: watch::Receiver<Config>,
    mut subtitles: mpsc::Receiver<SubtitleChanged>,
    cancel: CancellationToken,
) -> JoinHandle<()> {
    // Instantánea tomada ya, no dentro de la tarea: un cambio publicado antes
    // de que la tarea arranque se compara contra el estado previo correcto.
    let mut last = config.borrow_and_update().clone();
    tokio::spawn(async move {
        let (mut config_open, mut subs_open) = (true, true);
        while config_open || subs_open {
            tokio::select! {
                biased;
                () = cancel.cancelled() => break,
                changed = config.changed(), if config_open => {
                    if changed.is_err() {
                        config_open = false;
                        continue;
                    }
                    let next = config.borrow_and_update().clone();
                    let diff = options_diff(&last, &next);
                    let removed: Vec<_> = last
                        .effective_mpv_options()
                        .into_keys()
                        .filter(|k| !next.effective_mpv_options().contains_key(k))
                        .collect();
                    if !removed.is_empty() {
                        tracing::info!(?removed, "opciones de mpv eliminadas: se aplican al reiniciar");
                    }
                    last = next;
                    if !diff.is_empty() {
                        tracing::info!(options = ?diff, "aplicando opciones de mpv en caliente");
                        if let Err(err) = engine.send(PlayerCommand::ApplyOptions(diff)) {
                            tracing::warn!(%err, "no se pudieron aplicar las opciones");
                        }
                    }
                }
                changed = subtitles.recv(), if subs_open => match changed {
                    Some(SubtitleChanged(path)) => {
                        tracing::info!(path = %path.display(), "subtítulo modificado; recargando");
                        if let Err(err) = engine.send(PlayerCommand::ReloadSubs) {
                            tracing::warn!(%err, "no se pudieron recargar los subtítulos");
                        }
                    }
                    None => subs_open = false,
                },
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Profile;
    use crate::ports::ConfigStore;
    use crate::testutil::{FakeEngine, StaticConfig};

    fn with_options(pairs: &[(&str, &str)]) -> Config {
        let mut c = Config::default();
        for (k, v) in pairs {
            c.mpv_options.insert((*k).into(), (*v).into());
        }
        c
    }

    #[test]
    fn diff_contains_new_and_changed_only() {
        let old = with_options(&[("a", "1"), ("b", "2"), ("gone", "x")]);
        let mut new = with_options(&[("a", "1"), ("b", "3"), ("c", "4")]);
        let diff = options_diff(&old, &new);
        assert_eq!(
            diff,
            BTreeMap::from([("b".into(), "3".into()), ("c".into(), "4".into())])
        );
        // Activar un perfil también cuenta como cambio de opciones efectivas.
        new.profiles.insert(
            "hq".into(),
            Profile {
                mpv_options: BTreeMap::from([("a".into(), "9".into())]),
            },
        );
        new.active_profile = Some("hq".into());
        assert_eq!(options_diff(&old, &new)["a"], "9");
        assert!(options_diff(&new, &new).is_empty());
    }

    #[tokio::test]
    async fn config_and_subtitle_changes_become_commands() {
        let engine = Arc::new(FakeEngine::new());
        let store = StaticConfig::new(with_options(&[("deband", "no")]));
        let (subs_tx, subs_rx) = mpsc::channel(4);
        let cancel = CancellationToken::new();
        let task = spawn_hot_reload(engine.clone(), store.watch(), subs_rx, cancel.clone());

        store.set(with_options(&[("deband", "yes")]));
        let cmds = engine.wait_for_commands(1).await;
        assert_eq!(
            cmds,
            vec![PlayerCommand::ApplyOptions(BTreeMap::from([(
                "deband".into(),
                "yes".into()
            )]))]
        );

        // Una recarga sin cambios de opciones no envía nada.
        let mut same = with_options(&[("deband", "yes")]);
        same.resume.enabled = false;
        store.set(same);
        subs_tx
            .send(SubtitleChanged("/v/a.srt".into()))
            .await
            .unwrap();
        let cmds = engine.wait_for_commands(2).await;
        assert_eq!(cmds[1], PlayerCommand::ReloadSubs);
        assert_eq!(cmds.len(), 2);

        cancel.cancel();
        task.await.unwrap();
    }
}
