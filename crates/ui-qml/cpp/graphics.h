// Shim mínimo: API gráfica de Qt Quick y display nativo (no expuestos por cxx-qt-lib).
#pragma once

#include <cstddef>

namespace antea {

// Fuerza el backend OpenGL del scene graph (necesario para mpv_render_context
// con MPV_RENDER_API_TYPE_OPENGL). Llamar antes de crear QGuiApplication.
void force_opengl_graphics_api();

// `wl_display*` de la QGuiApplication como dirección (0 si no es Wayland).
// Vive tanto como la aplicación. Llamar con la QGuiApplication ya creada.
std::size_t wayland_display();

// `Display*` de Xlib de la QGuiApplication como dirección (0 si no es X11).
std::size_t x11_display();

} // namespace antea
