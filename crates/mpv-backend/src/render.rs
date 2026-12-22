//! `RenderHandle`: render OpenGL de mpv directo sobre un FBO (zero-copy, §1).
//!
//! Los frames nunca pasan por la CPU: mpv decodifica (en GPU si hay hwdec) y
//! dibuja en el framebuffer que indique la UI. Ningún puntero de libmpv sale
//! de este módulo.
//!
//! # Hilo y orden de destrucción
//!
//! - Crear, renderizar y soltar el `RenderHandle` en el **hilo de render**, con
//!   el contexto OpenGL actual. No llamar a otras funciones de mpv desde ese
//!   hilo mientras se renderiza.
//! - El `RenderHandle` mantiene vivo el `mpv_handle` (Arc interno): al
//!   soltarlo se llama a `mpv_render_context_free` y solo después, si el
//!   motor ya se soltó, a `mpv_terminate_destroy`.
//! - El callback de actualización puede ejecutarse en cualquier hilo de mpv:
//!   solo debe *programar* un repintado (p. ej. `QQuickItem::update` en cola),
//!   nunca llamar a mpv ni renderizar.

use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::marker::PhantomData;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use crate::handle::{check, MpvHandle};
use crate::sys;
use crate::Result;

/// Resuelve funciones de OpenGL por nombre (p. ej. `QOpenGLContext::getProcAddress`).
pub type GetProcAddress = Box<dyn Fn(&CStr) -> *mut c_void + Send>;
/// Se invoca (desde cualquier hilo) cuando mpv tiene un frame nuevo.
pub type UpdateCallback = Box<dyn Fn() + Send + Sync>;

/// Conexión con el sistema de ventanas de la aplicación anfitriona.
///
/// mpv la necesita para la interop de hwdec: con un `wl_display` (Wayland) o
/// un `Display*` (X11) abre su display de VA-API y comparte los frames
/// decodificados con OpenGL mediante dmabuf/EGL, sin salir de la GPU. Sin ella
/// recurre a `vaapi-copy`: cada frame baja a la CPU y vuelve a subir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NativeDisplay(DisplayKind);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DisplayKind {
    #[default]
    None,
    Wayland(*mut c_void),
    X11(*mut c_void),
}

impl NativeDisplay {
    /// Sin display: mpv usará hwdec con copia (o software).
    pub const NONE: Self = Self(DisplayKind::None);

    /// `wl_display*` de la aplicación (`MPV_RENDER_PARAM_WL_DISPLAY`).
    ///
    /// # Safety
    /// `display` debe ser NULL o un `wl_display*` válido que siga vivo mientras
    /// exista el [`RenderHandle`] creado con él (p. ej. el de Qt, que vive tanto
    /// como la `QGuiApplication`).
    pub unsafe fn wayland(display: *mut c_void) -> Self {
        Self(if display.is_null() {
            DisplayKind::None
        } else {
            DisplayKind::Wayland(display)
        })
    }

    /// `Display*` de Xlib de la aplicación (`MPV_RENDER_PARAM_X11_DISPLAY`).
    ///
    /// # Safety
    /// Igual que [`wayland`](Self::wayland), con un `Display*` de Xlib.
    pub unsafe fn x11(display: *mut c_void) -> Self {
        Self(if display.is_null() {
            DisplayKind::None
        } else {
            DisplayKind::X11(display)
        })
    }

    /// Nombre del sistema de ventanas (para trazas).
    pub fn kind(&self) -> &'static str {
        match self.0 {
            DisplayKind::None => "ninguno",
            DisplayKind::Wayland(_) => "wayland",
            DisplayKind::X11(_) => "x11",
        }
    }

    fn param(self) -> Option<sys::mpv_render_param> {
        match self.0 {
            DisplayKind::None => None,
            DisplayKind::Wayland(display) => Some(sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_WL_DISPLAY,
                data: display,
            }),
            DisplayKind::X11(display) => Some(sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_X11_DISPLAY,
                data: display,
            }),
        }
    }
}

/// Contexto de render OpenGL de mpv. No es `Clone` ni `Sync`.
pub struct RenderHandle {
    ctx: NonNull<sys::mpv_render_context>,
    // Doble caja: mpv recibe un puntero fino y estable a cada closure.
    _get_proc_address: Box<GetProcAddress>,
    // Doble caja deliberada (ver arriba): cada closure necesita una dirección
    // fina y estable aunque el `Vec` se realoje.
    #[allow(clippy::vec_box)]
    callbacks: Vec<Box<UpdateCallback>>,
    _handle: Arc<MpvHandle>,
    _not_sync: PhantomData<Cell<()>>,
}

// SAFETY: render.h permite usar el contexto de render desde cualquier hilo
// siempre que las llamadas no sean concurrentes y el contexto GL esté actual;
// `RenderHandle` no es `Sync` (no admite uso concurrente) y sus closures son
// `Send`, así que moverlo de hilo es seguro.
unsafe impl Send for RenderHandle {}

impl RenderHandle {
    /// Crea el contexto de render (`MPV_RENDER_API_TYPE_OPENGL`, control
    /// avanzado). Requiere `vo=libmpv` y el contexto GL actual en este hilo.
    /// `display` habilita la interop de hwdec sin copia (ver [`NativeDisplay`]).
    pub(crate) fn new(
        handle: Arc<MpvHandle>,
        get_proc_address: GetProcAddress,
        display: NativeDisplay,
    ) -> Result<Self> {
        let get_proc_address: Box<GetProcAddress> = Box::new(get_proc_address);
        let mut init = sys::mpv_opengl_init_params {
            get_proc_address: Some(get_proc_address_trampoline),
            get_proc_address_ctx: ptr::from_ref::<GetProcAddress>(&get_proc_address)
                .cast_mut()
                .cast(),
        };
        let mut advanced_control: c_int = 1;
        let mut params = vec![
            sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_API_TYPE,
                data: sys::MPV_RENDER_API_TYPE_OPENGL.as_ptr().cast_mut().cast(),
            },
            sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: (&raw mut init).cast(),
            },
            sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_ADVANCED_CONTROL,
                data: (&raw mut advanced_control).cast(),
            },
        ];
        params.extend(display.param());
        params.push(sys::mpv_render_param {
            type_: sys::MPV_RENDER_PARAM_INVALID,
            data: ptr::null_mut(),
        });
        let mut ctx: *mut sys::mpv_render_context = ptr::null_mut();
        // SAFETY: handle válido (lo mantiene el Arc); `params` es un array
        // terminado en `MPV_RENDER_PARAM_INVALID` cuyos datos (`init`,
        // `advanced_control`, la cadena del tipo de API) viven durante la
        // llamada; `get_proc_address_ctx` apunta a una closure en caja que
        // guardamos en `Self` y sobrevive al contexto. El display nativo, si
        // lo hay, sobrevive al contexto (contrato de `NativeDisplay`). El
        // contexto GL está actual en este hilo (precondición documentada).
        let code = unsafe {
            sys::mpv_render_context_create(&raw mut ctx, handle.as_ptr(), params.as_mut_ptr())
        };
        check(code, || "mpv_render_context_create(opengl)".to_owned())?;
        let ctx = NonNull::new(ctx).ok_or_else(|| crate::Error::Mpv {
            context: "mpv_render_context_create(opengl)".into(),
            code: 0,
            message: "devolvió un contexto nulo".into(),
        })?;
        Ok(Self {
            ctx,
            _get_proc_address: get_proc_address,
            callbacks: Vec::new(),
            _handle: handle,
            _not_sync: PhantomData,
        })
    }

    /// Fija el callback de "frame nuevo". Los callbacks anteriores se
    /// conservan hasta soltar el handle (mpv podría estar ejecutándolos).
    pub fn set_update_callback(&mut self, callback: UpdateCallback) {
        let callback: Box<UpdateCallback> = Box::new(callback);
        let data = ptr::from_ref::<UpdateCallback>(&callback).cast_mut().cast();
        // SAFETY: contexto válido; `data` apunta a una closure en caja que se
        // guarda en `self.callbacks` y vive hasta después de
        // `mpv_render_context_free`, cuando mpv ya no la invoca.
        unsafe {
            sys::mpv_render_context_set_update_callback(
                self.ctx.as_ptr(),
                Some(update_trampoline),
                data,
            );
        }
        self.callbacks.push(callback);
    }

    /// `true` si hay un frame nuevo que dibujar (`mpv_render_context_update`).
    /// Con control avanzado debe llamarse tras cada callback de actualización.
    pub fn update_flags(&self) -> bool {
        // SAFETY: contexto válido, llamado desde el hilo de render.
        let flags = unsafe { sys::mpv_render_context_update(self.ctx.as_ptr()) };
        flags & u64::from(sys::MPV_RENDER_UPDATE_FRAME) != 0
    }

    /// Dibuja el frame actual en el framebuffer `fbo` (`0` = el de la
    /// ventana) de `width`×`height` píxeles. `flip_y` invierte el eje vertical
    /// (necesario para el framebuffer por defecto de OpenGL).
    pub fn render(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Result<()> {
        let mut target = sys::mpv_opengl_fbo {
            fbo,
            w: width,
            h: height,
            internal_format: 0,
        };
        let mut flip: c_int = c_int::from(flip_y);
        let mut params = [
            sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_OPENGL_FBO,
                data: (&raw mut target).cast(),
            },
            sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_FLIP_Y,
                data: (&raw mut flip).cast(),
            },
            sys::mpv_render_param {
                type_: sys::MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        // SAFETY: contexto válido en el hilo de render con GL actual; `params`
        // termina en `MPV_RENDER_PARAM_INVALID` y sus datos viven durante la
        // llamada.
        let code =
            unsafe { sys::mpv_render_context_render(self.ctx.as_ptr(), params.as_mut_ptr()) };
        check(code, || "mpv_render_context_render".to_owned())
    }

    /// Informa a mpv de que el frame se presentó (tras el *swap*).
    pub fn report_swap(&self) {
        // SAFETY: contexto válido, llamado desde el hilo de render.
        unsafe { sys::mpv_render_context_report_swap(self.ctx.as_ptr()) }
    }
}

impl Drop for RenderHandle {
    fn drop(&mut self) {
        // SAFETY: contexto válido y no compartido; tras `free` mpv no vuelve a
        // invocar los callbacks, que se sueltan después (campos de `self`), y
        // el `mpv_handle` sigue vivo gracias al Arc hasta el final de `drop`.
        unsafe { sys::mpv_render_context_free(self.ctx.as_ptr()) }
    }
}

impl std::fmt::Debug for RenderHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderHandle")
            .field("callbacks", &self.callbacks.len())
            .finish_non_exhaustive()
    }
}

/// Trampolín de `get_proc_address` para `mpv_render_context_create`.
///
/// # Safety
/// Solo lo llama libmpv: `ctx` es el `GetProcAddress` registrado en
/// [`RenderHandle::new`] (vivo mientras exista el contexto) o NULL, y `name`
/// es NULL o una cadena C terminada en NUL válida durante la llamada.
unsafe extern "C" fn get_proc_address_trampoline(
    ctx: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    if ctx.is_null() || name.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: `ctx` es el puntero a `GetProcAddress` que registramos en
    // `RenderHandle::new` y que vive mientras exista el contexto.
    let resolve = unsafe { &*ctx.cast_const().cast::<GetProcAddress>() };
    // SAFETY: mpv pasa una cadena C válida terminada en NUL.
    let name = unsafe { CStr::from_ptr(name) };
    // Un pánico no debe cruzar la frontera FFI.
    catch_unwind(AssertUnwindSafe(|| resolve(name))).unwrap_or(ptr::null_mut())
}

/// Trampolín del aviso de frame nuevo (`mpv_render_context_set_update_callback`).
///
/// # Safety
/// Solo lo llama libmpv: `ctx` es el `UpdateCallback` registrado en
/// `set_update_callback`, vivo hasta después de `mpv_render_context_free`, o NULL.
unsafe extern "C" fn update_trampoline(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` es el puntero a `UpdateCallback` registrado en
    // `set_update_callback`, vivo hasta después de `mpv_render_context_free`.
    let callback = unsafe { &*ctx.cast_const().cast::<UpdateCallback>() };
    let _ = catch_unwind(AssertUnwindSafe(callback));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_display_params() {
        assert_eq!(NativeDisplay::NONE.param().map(|p| p.type_), None);
        assert_eq!(NativeDisplay::default(), NativeDisplay::NONE);
        let mut fake = 0u8;
        let address: *mut c_void = (&raw mut fake).cast();
        // SAFETY: solo se construye el parámetro; nadie desreferencia el puntero.
        let wayland = unsafe { NativeDisplay::wayland(address) };
        let param = wayland.param().expect("parámetro de Wayland");
        assert_eq!(param.type_, sys::MPV_RENDER_PARAM_WL_DISPLAY);
        assert_eq!(param.data, address);
        assert_eq!(wayland.kind(), "wayland");
        // SAFETY: ídem.
        let x11 = unsafe { NativeDisplay::x11(address) };
        assert_eq!(
            x11.param().map(|p| p.type_),
            Some(sys::MPV_RENDER_PARAM_X11_DISPLAY)
        );
        // SAFETY: NULL es válido y equivale a no tener display.
        let null = unsafe { NativeDisplay::wayland(ptr::null_mut()) };
        assert_eq!(null, NativeDisplay::NONE);
    }
}
