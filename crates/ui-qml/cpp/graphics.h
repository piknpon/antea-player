// Shim mínimo: API gráfica de Qt Quick (no expuesta por cxx-qt-lib).
#pragma once

namespace antea {

// Fuerza el backend OpenGL del scene graph (necesario para mpv_render_context
// con MPV_RENDER_API_TYPE_OPENGL). Llamar antes de crear QGuiApplication.
void force_opengl_graphics_api();

} // namespace antea
