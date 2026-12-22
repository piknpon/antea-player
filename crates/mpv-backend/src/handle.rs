//! Envoltorio seguro (RAII) de `mpv_handle`.

use std::ffi::{c_char, c_int, CStr, CString};
use std::ptr::NonNull;

use crate::sys;
use crate::{Error, Result};

/// Propietario único de un `mpv_handle`; lo destruye al soltarse.
///
/// Se comparte entre hilos con `Arc<MpvHandle>`: el último `Arc` en soltarse
/// (después de que el hilo de eventos y cualquier contexto de render hayan
/// terminado) llama a `mpv_terminate_destroy`.
pub(crate) struct MpvHandle(NonNull<sys::mpv_handle>);

// SAFETY: client.h: "The client API is generally fully thread-safe, unless
// otherwise noted." Las excepciones (`mpv_wait_event` en un único hilo a la
// vez y `mpv_terminate_destroy` sin llamadas concurrentes) las garantiza este
// crate: `wait_event` solo lo invoca el hilo de eventos y la destrucción ocurre
// en `Drop`, cuando ya no quedan otras referencias.
unsafe impl Send for MpvHandle {}
// SAFETY: ver la justificación de `Send`: la API es thread-safe para llamadas
// concurrentes sobre el mismo handle.
unsafe impl Sync for MpvHandle {}

/// libmpv rechaza crear un handle si `LC_NUMERIC` no es `"C"` ("Non-C locale
/// detected"), y Qt fija el locale del entorno al crear la aplicación: los
/// handles creados después (p. ej. el de miniaturas) fallarían sin esto.
fn ensure_c_numeric_locale() {
    // SAFETY: `setlocale` recibe una categoría válida y una cadena C estática
    // terminada en NUL; el puntero devuelto no se usa. Solo cambia
    // `LC_NUMERIC`, como exige la documentación de libmpv para apps Qt.
    unsafe {
        libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
    }
}

impl MpvHandle {
    /// Crea un handle sin inicializar (las opciones se fijan antes de
    /// [`initialize`](Self::initialize)).
    pub(crate) fn new() -> Result<Self> {
        ensure_c_numeric_locale();
        // SAFETY: `mpv_create` no tiene precondiciones; devuelve un handle
        // nuevo o NULL si falta memoria.
        let raw = unsafe { sys::mpv_create() };
        NonNull::new(raw).map(Self).ok_or(Error::Create)
    }

    /// Fija una opción como texto (`--name=value`).
    pub(crate) fn set_option_string(&self, name: &str, value: &str) -> Result<()> {
        let c_name = cstring(name)?;
        let c_value = cstring(value)?;
        // SAFETY: el handle es válido mientras exista `self`; `c_name` y
        // `c_value` son cadenas C terminadas en NUL que viven durante la
        // llamada (libmpv las copia).
        let code =
            unsafe { sys::mpv_set_option_string(self.as_ptr(), c_name.as_ptr(), c_value.as_ptr()) };
        check(code, || format!("mpv_set_option_string({name}={value})"))
    }

    /// Inicializa el núcleo de mpv con las opciones fijadas.
    pub(crate) fn initialize(&self) -> Result<()> {
        // SAFETY: el handle es válido y `mpv_initialize` se llama una vez,
        // antes de usar el handle para reproducir.
        let code = unsafe { sys::mpv_initialize(self.as_ptr()) };
        check(code, || "mpv_initialize".to_owned())
    }

    /// Lee una propiedad como texto. **Bloqueante:** solo para el hilo de
    /// eventos, la construcción del motor y tests; nunca desde el hilo de UI.
    pub(crate) fn get_property_string(&self, name: &str) -> Option<String> {
        let c_name = cstring(name).ok()?;
        // SAFETY: handle válido y `c_name` terminada en NUL durante la llamada;
        // devuelve NULL o una cadena reservada por libmpv que liberamos abajo.
        let raw = unsafe { sys::mpv_get_property_string(self.as_ptr(), c_name.as_ptr()) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: `raw` no es NULL y apunta a una cadena C válida de libmpv.
        let value = unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: `raw` lo reservó libmpv y no se usa después de liberarlo.
        unsafe { sys::mpv_free(raw.cast()) };
        Some(value)
    }

    /// `mpv_command_async`: encola un comando sin bloquear; la respuesta llega
    /// como `MPV_EVENT_COMMAND_REPLY` con `reply_userdata = id`.
    pub(crate) fn command_async(&self, id: u64, args: &[CString]) -> Result<()> {
        let mut argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        argv.push(std::ptr::null());
        // SAFETY: handle válido; `argv` es un array de cadenas C válidas
        // terminado en NULL que vive durante la llamada (libmpv lo copia).
        let code = unsafe { sys::mpv_command_async(self.as_ptr(), id, argv.as_mut_ptr()) };
        check(code, || format!("mpv_command_async({})", describe(args)))
    }

    /// `mpv_set_property_async` con `MPV_FORMAT_STRING`; la respuesta llega
    /// como `MPV_EVENT_SET_PROPERTY_REPLY` con `reply_userdata = id`.
    pub(crate) fn set_property_async(&self, id: u64, name: &CStr, value: &CStr) -> Result<()> {
        let mut data: *const c_char = value.as_ptr();
        // SAFETY: handle válido; `name` es una cadena C válida y `data` apunta a
        // un `char*` válido durante la llamada, como exige `MPV_FORMAT_STRING`
        // (libmpv copia el valor antes de volver).
        let code = unsafe {
            sys::mpv_set_property_async(
                self.as_ptr(),
                id,
                name.as_ptr(),
                sys::MPV_FORMAT_STRING,
                (&raw mut data).cast(),
            )
        };
        check(code, || {
            format!(
                "mpv_set_property_async({}={})",
                name.to_string_lossy(),
                value.to_string_lossy()
            )
        })
    }

    /// Lee una propiedad como bytes (p. ej. `path`, que puede no ser UTF-8).
    /// **Bloqueante:** solo para el hilo de eventos y tests.
    pub(crate) fn get_property_bytes(&self, name: &str) -> Option<Vec<u8>> {
        let c_name = cstring(name).ok()?;
        // SAFETY: handle válido y `c_name` terminada en NUL durante la llamada;
        // devuelve NULL o una cadena reservada por libmpv que liberamos abajo.
        let raw = unsafe { sys::mpv_get_property_string(self.as_ptr(), c_name.as_ptr()) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: `raw` no es NULL y apunta a una cadena C válida de libmpv.
        let value = unsafe { CStr::from_ptr(raw) }.to_bytes().to_vec();
        // SAFETY: `raw` lo reservó libmpv y no se usa después de liberarlo.
        unsafe { sys::mpv_free(raw.cast()) };
        Some(value)
    }

    /// Lee una propiedad `double`. **Bloqueante:** solo hilo de eventos y tests.
    pub(crate) fn get_property_f64(&self, name: &str) -> Option<f64> {
        let c_name = cstring(name).ok()?;
        let mut value: f64 = 0.0;
        // SAFETY: handle válido, `c_name` terminada en NUL y `value` es un
        // `double` escribible, como exige `MPV_FORMAT_DOUBLE`.
        let code = unsafe {
            sys::mpv_get_property(
                self.as_ptr(),
                c_name.as_ptr(),
                sys::MPV_FORMAT_DOUBLE,
                (&raw mut value).cast(),
            )
        };
        (code >= 0).then_some(value)
    }

    /// Suscribe cambios de una propiedad; llegan como `MPV_EVENT_PROPERTY_CHANGE`
    /// con `reply_userdata = id`.
    pub(crate) fn observe_property(
        &self,
        id: u64,
        name: &str,
        format: sys::mpv_format,
    ) -> Result<()> {
        let c_name = cstring(name)?;
        // SAFETY: handle válido y `c_name` terminada en NUL durante la llamada
        // (libmpv copia el nombre).
        let code = unsafe { sys::mpv_observe_property(self.as_ptr(), id, c_name.as_ptr(), format) };
        check(code, || format!("mpv_observe_property({name})"))
    }

    /// Pide los mensajes de log de mpv desde `level` (`warn`, `info`, …).
    pub(crate) fn request_log_messages(&self, level: &str) -> Result<()> {
        let c_level = cstring(level)?;
        // SAFETY: handle válido y `c_level` terminada en NUL durante la llamada.
        let code = unsafe { sys::mpv_request_log_messages(self.as_ptr(), c_level.as_ptr()) };
        check(code, || format!("mpv_request_log_messages({level})"))
    }

    /// Despierta a `mpv_wait_event` (lo usa el apagado del hilo de eventos).
    pub(crate) fn wakeup(&self) {
        // SAFETY: handle válido; `mpv_wakeup` es thread-safe y no tiene más
        // precondiciones.
        unsafe { sys::mpv_wakeup(self.as_ptr()) }
    }

    /// Puntero crudo para las llamadas FFI internas del crate. Nunca sale del
    /// crate ni sobrevive a `self`.
    pub(crate) fn as_ptr(&self) -> *mut sys::mpv_handle {
        self.0.as_ptr()
    }
}

impl Drop for MpvHandle {
    fn drop(&mut self) {
        // SAFETY: `Drop` corre una sola vez, cuando no quedan otras
        // referencias al handle (ni hilo de eventos ni contexto de render),
        // así que no hay llamadas concurrentes; después no se vuelve a usar.
        unsafe { sys::mpv_terminate_destroy(self.as_ptr()) }
    }
}

fn describe(args: &[CString]) -> String {
    args.iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Texto de un código `mpv_error`.
pub(crate) fn error_string(code: c_int) -> String {
    // SAFETY: `mpv_error_string` acepta cualquier entero y devuelve un puntero
    // a una cadena estática terminada en NUL (nunca NULL).
    let msg = unsafe { CStr::from_ptr(sys::mpv_error_string(code)) };
    msg.to_string_lossy().into_owned()
}

/// Convierte un código de retorno de libmpv en `Result`.
pub(crate) fn check(code: c_int, context: impl FnOnce() -> String) -> Result<()> {
    if code >= 0 {
        Ok(())
    } else {
        Err(Error::Mpv {
            context: context(),
            code,
            message: error_string(code),
        })
    }
}

/// `CString` sin `unwrap`: un NUL interior es un error de argumento.
pub(crate) fn cstring(value: impl Into<Vec<u8>>) -> Result<CString> {
    CString::new(value).map_err(|err| {
        Error::InvalidArgument(format!(
            "contiene un byte NUL en la posición {}",
            err.nul_position()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_initialize_drop_100_times() {
        for _ in 0..100 {
            let handle = MpvHandle::new().unwrap();
            handle.set_option_string("vo", "null").unwrap();
            handle.set_option_string("ao", "null").unwrap();
            handle.initialize().unwrap();
        }
    }

    #[test]
    fn invalid_option_is_a_readable_error() {
        let handle = MpvHandle::new().unwrap();
        let err = handle.set_option_string("no-such-option", "1").unwrap_err();
        let Error::Mpv {
            code, ref context, ..
        } = err
        else {
            panic!("se esperaba Error::Mpv, llegó {err:?}");
        };
        assert_eq!(code, sys::MPV_ERROR_OPTION_NOT_FOUND);
        assert!(context.contains("no-such-option"));
        let text = err.to_string();
        assert!(text.contains("no-such-option=1"), "{text}");
        assert!(text.contains("not found"), "{text}");
    }

    #[test]
    fn nul_bytes_are_rejected() {
        let handle = MpvHandle::new().unwrap();
        assert!(matches!(
            handle.set_option_string("vo", "nu\0ll"),
            Err(Error::InvalidArgument(_))
        ));
    }
}
