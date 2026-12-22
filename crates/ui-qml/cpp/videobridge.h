// Tipos y funciones C++ que usa el puente `src/bridge/video.rs`.
#pragma once

#include <cstddef>
#include <memory>

#include <QtCore/QPointer>
#include <QtQuick/QQuickItem>

#include "rust/cxx.h"

namespace antea {

// Dirección de una función OpenGL del contexto actual (0 si no existe).
// Solo válida en el hilo de render con el contexto GL actual.
std::size_t gl_proc_address(rust::Str name);

// Pide un repintado del item desde cualquier hilo (p. ej. el callback de
// actualización de mpv). Nunca toca el item fuera del hilo de GUI: encola
// `update()` en el hilo de la aplicación, donde se comprueba que el item
// siga vivo (QPointer).
class UpdateNotifier
{
public:
    explicit UpdateNotifier(QQuickItem *item);
    void notify() const;

private:
    QPointer<QQuickItem> m_item;
};

} // namespace antea
