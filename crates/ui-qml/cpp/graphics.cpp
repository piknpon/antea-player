#include "graphics.h"

#include <QtGui/QGuiApplication>
#include <QtGui/qguiapplication_platform.h>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGRendererInterface>

namespace antea {

void force_opengl_graphics_api()
{
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
}

std::size_t wayland_display()
{
#if QT_CONFIG(wayland)
    if (qGuiApp == nullptr)
        return 0;
    if (auto *wayland = qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>())
        return reinterpret_cast<std::size_t>(wayland->display());
#endif
    return 0;
}

std::size_t x11_display()
{
#if QT_CONFIG(xcb)
    if (qGuiApp == nullptr)
        return 0;
    if (auto *x11 = qGuiApp->nativeInterface<QNativeInterface::QX11Application>())
        return reinterpret_cast<std::size_t>(x11->display());
#endif
    return 0;
}

} // namespace antea
