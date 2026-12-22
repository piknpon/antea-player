//! Genera los bindings FFI de libmpv con bindgen (privados al crate).
//!
//! Requiere `pkg-config`, las cabeceras de libmpv (API ≥ 2.0) y libclang.

use std::env;
use std::path::PathBuf;

/// Versión mínima de la API de libmpv (`mpv.pc` publica la versión de la API).
const MIN_API: &str = "2.0";

fn main() {
    println!("cargo:rerun-if-changed=wrapper.h");
    let lib = match pkg_config::Config::new()
        .atleast_version(MIN_API)
        .probe("mpv")
    {
        Ok(lib) => lib,
        Err(err) => panic!(
            "no se encontró libmpv >= {MIN_API} con pkg-config ({err}).\n\
             Instala las cabeceras de libmpv (Debian/Ubuntu: libmpv-dev; Fedora: mpv-devel; \
             Arch: mpv; NixOS: `nix-shell`)."
        ),
    };

    let mut builder = bindgen::Builder::default()
        .header("wrapper.h")
        .allowlist_function("mpv_.*")
        .allowlist_type("mpv_.*")
        .allowlist_var("MPV_.*")
        .prepend_enum_name(false)
        .default_enum_style(bindgen::EnumVariation::Consts)
        .layout_tests(false)
        .generate_comments(false)
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()));
    for path in &lib.include_paths {
        builder = builder.clang_arg(format!("-I{}", path.display()));
    }
    let bindings = builder
        .generate()
        .expect("bindgen no pudo generar los bindings de libmpv");

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    bindings
        .write_to_file(out.join("bindings.rs"))
        .expect("no se pudieron escribir los bindings");
}
