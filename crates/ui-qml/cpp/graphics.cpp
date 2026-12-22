#include "graphics.h"

#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGRendererInterface>

namespace antea {

void force_opengl_graphics_api()
{
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
}

} // namespace antea
