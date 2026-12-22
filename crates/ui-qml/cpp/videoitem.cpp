#include "videoitem.h"

#include <QtCore/QByteArray>
#include <QtCore/QCoreApplication>
#include <QtCore/QMetaObject>
#include <QtGui/QOpenGLContext>
#include <QtOpenGL/QOpenGLFramebufferObject>
#include <QtQuick/QQuickOpenGLUtils>

// Incluye también videobridge.h (UpdateNotifier, gl_proc_address).
#include "antea-ui-qml/src/bridge/video.cxx.h"

namespace antea {

std::size_t gl_proc_address(rust::Str name)
{
    QOpenGLContext *context = QOpenGLContext::currentContext();
    if (context == nullptr) {
        return 0;
    }
    const QByteArray symbol(name.data(), static_cast<qsizetype>(name.size()));
    return reinterpret_cast<std::size_t>(context->getProcAddress(symbol));
}

UpdateNotifier::UpdateNotifier(QQuickItem *item)
    : m_item(item)
{
}

void UpdateNotifier::notify() const
{
    // Copiar un QPointer es seguro entre hilos (contador atómico); leerlo
    // solo se hace en el hilo de GUI, donde también se destruye el item.
    QPointer<QQuickItem> item = m_item;
    QCoreApplication *app = QCoreApplication::instance();
    if (app == nullptr) {
        return;
    }
    QMetaObject::invokeMethod(
        app,
        [item]() {
            if (item) {
                item->update();
            }
        },
        Qt::QueuedConnection);
}

} // namespace antea

namespace {

// Vive en el hilo de render de Qt; se crea y se destruye allí, igual que el
// contexto de render de mpv que contiene.
class MpvRenderer final : public QQuickFramebufferObject::Renderer
{
public:
    explicit MpvRenderer(QQuickItem *item)
        : m_rust(antea::video_renderer_new(std::make_unique<antea::UpdateNotifier>(item)))
    {
    }

    QOpenGLFramebufferObject *createFramebufferObject(const QSize &size) override
    {
        // `size` ya está en píxeles físicos (tamaño del item × devicePixelRatio).
        QOpenGLFramebufferObjectFormat format;
        format.setAttachment(QOpenGLFramebufferObject::CombinedDepthStencil);
        return new QOpenGLFramebufferObject(size, format);
    }

    void render() override
    {
        QOpenGLFramebufferObject *fbo = framebufferObject();
        m_rust->render(fbo->handle(), fbo->width(), fbo->height());
        // mpv cambia el estado de OpenGL: se restaura para el scene graph.
        QQuickOpenGLUtils::resetOpenGLState();
    }

private:
    rust::Box<antea::VideoRenderer> m_rust;
};

} // namespace

MpvVideoItem::MpvVideoItem(QQuickItem *parent)
    : QQuickFramebufferObject(parent)
{
}

QQuickFramebufferObject::Renderer *MpvVideoItem::createRenderer() const
{
    // `createRenderer` es const en Qt; el notificador solo encola `update()`.
    return new MpvRenderer(const_cast<MpvVideoItem *>(this));
}
