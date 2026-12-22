#include "videoitem.h"

#include <QtCore/QByteArray>
#include <QtGui/QOpenGLContext>
#include <QtOpenGL/QOpenGLFramebufferObject>
#include <QtQuick/QQuickOpenGLUtils>

#include "antea-ui-qml/src/bridge/video.cxx.h"
#include "videobridge.h"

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

} // namespace antea

namespace {

// Vive en el hilo de render de Qt; se crea y se destruye allí, igual que el
// contexto de render de mpv que contiene.
class MpvRenderer final : public QQuickFramebufferObject::Renderer
{
public:
    MpvRenderer()
        : m_rust(antea::video_renderer_new())
    {
    }

    QOpenGLFramebufferObject *createFramebufferObject(const QSize &size) override
    {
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
    return new MpvRenderer();
}
