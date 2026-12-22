#include "graphics.h"

#include <QtCore/QLocale>
#include <QtCore/QTranslator>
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

bool install_translator(int language)
{
    const bool spanish = language == 1
        || (language == 0 && QLocale::system().language() == QLocale::Spanish);
    if (spanish)
        return false; // idioma fuente de los qsTr
    static QTranslator translator;
    if (!translator.load(QStringLiteral(":/qt/qml/org/antea/player/i18n/antea-player_en.qm")))
        return false;
    return QCoreApplication::installTranslator(&translator);
}

} // namespace antea
