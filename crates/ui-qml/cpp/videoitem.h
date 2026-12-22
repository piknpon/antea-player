// Superficie de video: QQuickFramebufferObject mínimo cuyo renderer delega en
// Rust (`VideoRenderer`), que llama a mpv_render_context_render sobre el FBO.
// Zero-copy: ningún frame pasa por la CPU (§1, §4).
#pragma once

#include <QtQml/qqmlregistration.h>
#include <QtQuick/QQuickFramebufferObject>

class MpvVideoItem : public QQuickFramebufferObject
{
    Q_OBJECT
    QML_ELEMENT

public:
    explicit MpvVideoItem(QQuickItem *parent = nullptr);
    Renderer *createRenderer() const override;
};
