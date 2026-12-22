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

// Instala la traducción de la interfaz. `language`: 0 según el sistema (español
// si el locale es español; si no, inglés), 1 español (idioma fuente), 2 inglés.
// Devuelve true si instaló una. Llamar con la QGuiApplication creada y antes de
// cargar el QML.
bool install_translator(int language);

} // namespace antea
