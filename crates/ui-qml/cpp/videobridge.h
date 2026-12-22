// Funciones C++ que usa el puente `src/bridge/video.rs`.
#pragma once

#include <cstddef>

#include "rust/cxx.h"

namespace antea {

// Dirección de una función OpenGL del contexto actual (0 si no existe).
// Solo válida en el hilo de render con el contexto GL actual.
std::size_t gl_proc_address(rust::Str name);

} // namespace antea
