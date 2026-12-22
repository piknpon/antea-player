//! Traducción de `PlayerCommand` a operaciones de mpv y envío asíncrono.
//!
//! Nunca se usan `mpv_command` ni `mpv_get_property` síncronos en este camino
//! (§3.3, §4): todo va por `mpv_command_async` / `mpv_set_property_async`, y
//! las respuestas se correlacionan en el hilo de eventos por `reply_userdata`.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use antea_core::model::{PlayerCommand, SeekTarget, TrackKind};

use crate::handle::{cstring, MpvHandle};
use crate::{Error, Result};

/// Operación de bajo nivel equivalente a un `PlayerCommand`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MpvOp {
    /// `mpv_command_async` con estos argumentos (bytes, admite rutas no UTF-8).
    Command(Vec<Vec<u8>>),
    /// `mpv_set_property_async(name, MPV_FORMAT_STRING, value)`.
    SetProperty {
        /// Propiedad.
        name: String,
        /// Valor como texto.
        value: String,
    },
    /// Varias operaciones en orden.
    Batch(Vec<MpvOp>),
}

/// Traducción pura (testeable sin libmpv).
pub(crate) fn translate(cmd: &PlayerCommand) -> MpvOp {
    match cmd {
        PlayerCommand::Load(path) => command([b"loadfile", os_bytes(path.as_os_str()), b"replace"]),
        PlayerCommand::Play => set("pause", "no"),
        PlayerCommand::Pause => set("pause", "yes"),
        PlayerCommand::PlayPause => command([b"cycle".as_slice(), b"pause"]),
        PlayerCommand::Seek(SeekTarget::Absolute(pos)) => {
            command([b"seek", secs(*pos).as_bytes(), b"absolute"])
        }
        PlayerCommand::Seek(SeekTarget::Relative(delta)) => {
            command([b"seek", format!("{delta:.3}").as_bytes(), b"relative"])
        }
        PlayerCommand::SetVolume(volume) => set("volume", &volume.to_string()),
        PlayerCommand::SetMute(muted) => set("mute", if *muted { "yes" } else { "no" }),
        PlayerCommand::ToggleMute => command([b"cycle".as_slice(), b"mute"]),
        PlayerCommand::SelectTrack { kind, id } => {
            let property = match kind {
                TrackKind::Video => "vid",
                TrackKind::Audio => "aid",
                TrackKind::Sub => "sid",
            };
            set(
                property,
                &id.map_or_else(|| "no".to_owned(), |id| id.to_string()),
            )
        }
        PlayerCommand::LoadExternalSub(path) => {
            command([b"sub-add", os_bytes(path.as_os_str()), b"select"])
        }
        PlayerCommand::ReloadSubs => command([b"sub-reload".as_slice()]),
        PlayerCommand::ApplyOptions(options) => {
            MpvOp::Batch(options.iter().map(|(k, v)| set(k, v)).collect())
        }
        PlayerCommand::Stop => command([b"stop".as_slice()]),
    }
}

fn command<'a>(args: impl IntoIterator<Item = &'a [u8]>) -> MpvOp {
    MpvOp::Command(args.into_iter().map(<[u8]>::to_vec).collect())
}

fn set(name: &str, value: &str) -> MpvOp {
    MpvOp::SetProperty {
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

fn secs(d: Duration) -> String {
    format!("{:.3}", d.as_secs_f64())
}

#[cfg(unix)]
fn os_bytes(s: &OsStr) -> &[u8] {
    use std::os::unix::ffi::OsStrExt;
    s.as_bytes()
}

#[cfg(not(unix))]
fn os_bytes(s: &OsStr) -> &[u8] {
    // En plataformas no Unix libmpv espera UTF-8.
    s.to_str().map_or(b"", str::as_bytes)
}

/// Envía operaciones con un `reply_userdata` incremental y recuerda cuáles
/// esperan respuesta, para correlacionar errores en el hilo de eventos.
///
/// La cantidad de operaciones en vuelo está acotada: si se supera,
/// [`Error::Busy`] (el motor la convierte en `EngineBusy`).
pub(crate) struct Dispatcher {
    handle: Arc<MpvHandle>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, String>>,
    capacity: usize,
}

impl Dispatcher {
    pub(crate) fn new(handle: Arc<MpvHandle>, capacity: usize) -> Self {
        Self {
            handle,
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            capacity: capacity.max(1),
        }
    }

    /// Envía `op` sin bloquear. `label` describe la orden en los errores.
    pub(crate) fn dispatch(&self, op: &MpvOp, label: &str) -> Result<()> {
        let needed = count(op);
        {
            let pending = self.lock();
            if pending.len() + needed > self.capacity {
                return Err(Error::Busy);
            }
        }
        self.dispatch_inner(op, label)
    }

    /// Marca como respondida la operación `id` y devuelve su descripción.
    pub(crate) fn complete(&self, id: u64) -> Option<String> {
        self.lock().remove(&id)
    }

    /// Operaciones enviadas aún sin respuesta.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn in_flight(&self) -> usize {
        self.lock().len()
    }

    fn dispatch_inner(&self, op: &MpvOp, label: &str) -> Result<()> {
        match op {
            MpvOp::Batch(ops) => ops.iter().try_for_each(|op| self.dispatch_inner(op, label)),
            MpvOp::Command(args) => {
                let args = args
                    .iter()
                    .map(|a| cstring(a.clone()))
                    .collect::<Result<Vec<_>>>()?;
                let id = self.register(label);
                self.handle
                    .command_async(id, &args)
                    .inspect_err(|_| self.forget(id))
            }
            MpvOp::SetProperty { name, value } => {
                let c_name = cstring(name.as_str())?;
                let c_value = cstring(value.as_str())?;
                let id = self.register(label);
                self.handle
                    .set_property_async(id, &c_name, &c_value)
                    .inspect_err(|_| self.forget(id))
            }
        }
    }

    fn register(&self, label: &str) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.lock().insert(id, label.to_owned());
        id
    }

    fn forget(&self, id: u64) {
        self.lock().remove(&id);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, String>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn count(op: &MpvOp) -> usize {
    match op {
        MpvOp::Batch(ops) => ops.iter().map(count).sum(),
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::*;

    fn cmd(args: &[&str]) -> MpvOp {
        MpvOp::Command(args.iter().map(|a| a.as_bytes().to_vec()).collect())
    }

    #[test]
    fn translate_every_variant() {
        use PlayerCommand as C;
        let cases = [
            (
                C::Load("/v/a b.mkv".into()),
                cmd(&["loadfile", "/v/a b.mkv", "replace"]),
            ),
            (C::Play, set("pause", "no")),
            (C::Pause, set("pause", "yes")),
            (C::PlayPause, cmd(&["cycle", "pause"])),
            (
                C::Seek(SeekTarget::Absolute(Duration::from_millis(1_500))),
                cmd(&["seek", "1.500", "absolute"]),
            ),
            (
                C::Seek(SeekTarget::Relative(-10.0)),
                cmd(&["seek", "-10.000", "relative"]),
            ),
            (C::SetVolume(30), set("volume", "30")),
            (C::SetMute(true), set("mute", "yes")),
            (C::SetMute(false), set("mute", "no")),
            (C::ToggleMute, command([b"cycle".as_slice(), b"mute"])),
            (
                C::SelectTrack {
                    kind: TrackKind::Audio,
                    id: Some(2),
                },
                set("aid", "2"),
            ),
            (
                C::SelectTrack {
                    kind: TrackKind::Sub,
                    id: None,
                },
                set("sid", "no"),
            ),
            (
                C::SelectTrack {
                    kind: TrackKind::Video,
                    id: Some(1),
                },
                set("vid", "1"),
            ),
            (
                C::LoadExternalSub("/v/a.srt".into()),
                cmd(&["sub-add", "/v/a.srt", "select"]),
            ),
            (C::ReloadSubs, cmd(&["sub-reload"])),
            (C::Stop, cmd(&["stop"])),
        ];
        for (command, expected) in cases {
            assert_eq!(translate(&command), expected, "{command:?}");
        }
        let options = BTreeMap::from([("deband".to_owned(), "yes".to_owned())]);
        assert_eq!(
            translate(&C::ApplyOptions(options)),
            MpvOp::Batch(vec![set("deband", "yes")])
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_keep_their_bytes() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        let raw = b"/v/caf\xe9.mkv".to_vec();
        let path = PathBuf::from(OsString::from_vec(raw.clone()));
        let MpvOp::Command(args) = translate(&PlayerCommand::Load(path)) else {
            panic!("se esperaba un comando");
        };
        assert_eq!(args[1], raw);
    }

    fn headless() -> Arc<MpvHandle> {
        let handle = MpvHandle::new().unwrap();
        handle.set_option_string("vo", "null").unwrap();
        handle.set_option_string("ao", "null").unwrap();
        handle.initialize().unwrap();
        Arc::new(handle)
    }

    #[test]
    fn dispatch_tracks_replies_and_bounds_in_flight() {
        let dispatcher = Dispatcher::new(headless(), 2);
        dispatcher
            .dispatch(&translate(&PlayerCommand::Pause), "Pause")
            .unwrap();
        dispatcher
            .dispatch(&translate(&PlayerCommand::Play), "Play")
            .unwrap();
        assert_eq!(dispatcher.in_flight(), 2);
        assert_eq!(
            dispatcher.dispatch(&translate(&PlayerCommand::Stop), "Stop"),
            Err(Error::Busy)
        );
        assert_eq!(dispatcher.complete(1).as_deref(), Some("Pause"));
        assert_eq!(dispatcher.complete(1), None);
        dispatcher
            .dispatch(&translate(&PlayerCommand::Stop), "Stop")
            .unwrap();
    }

    #[test]
    fn nul_in_argument_is_rejected_without_registering() {
        let dispatcher = Dispatcher::new(headless(), 8);
        let err = dispatcher
            .dispatch(&translate(&PlayerCommand::Load("/v/a\0b".into())), "Load")
            .unwrap_err();
        assert!(matches!(err, Error::InvalidArgument(_)));
        assert_eq!(dispatcher.in_flight(), 0);
    }
}
