//! Bindings FFI crudos de libmpv generados por bindgen. **Privados al crate.**
#![allow(
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    dead_code,
    unused_imports,
    unreachable_pub,
    clippy::all,
    clippy::pedantic
)]

include!(concat!(env!("OUT_DIR"), "/bindings.rs"));

/// `MPV_MAKE_VERSION(major, minor)` (macro de función que bindgen no traduce).
pub(crate) const fn make_version(major: u32, minor: u32) -> u64 {
    ((major as u64) << 16) | minor as u64
}

/// Versión mínima de la API de libmpv que soporta este crate.
pub(crate) const MIN_CLIENT_API_VERSION: u64 = make_version(2, 0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_api_version_is_supported() {
        // SAFETY: `mpv_client_api_version` no tiene precondiciones; solo
        // devuelve la versión de la biblioteca enlazada.
        let version = unsafe { mpv_client_api_version() };
        assert!(
            u64::from(version) >= MIN_CLIENT_API_VERSION,
            "libmpv {}.{} es demasiado antigua",
            version >> 16,
            version & 0xffff
        );
    }

    #[test]
    fn create_and_destroy() {
        // SAFETY: `mpv_create` no tiene precondiciones; devuelve un handle
        // nuevo o NULL si falta memoria.
        let handle = unsafe { mpv_create() };
        assert!(!handle.is_null());
        // SAFETY: `handle` es válido (no NULL, recién creado), no se comparte
        // con otro hilo y no se vuelve a usar después de destruirlo.
        unsafe { mpv_terminate_destroy(handle) };
    }
}
