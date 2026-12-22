// Inhibidor de inactividad: impide que el salvapantallas o el bloqueo salten
// mientras se reproduce. Con vo=libmpv, la opción stop-screensaver de mpv no
// actúa (mpv no tiene ventana propia), así que lo hace la aplicación.
//
// Mecanismos, en orden:
//   1. Wayland: zwp_idle_inhibit_manager_v1 sobre el wl_surface de la ventana
//      (niri, sway, Hyprland, KDE…). El compositor solo lo respeta mientras la
//      superficie es visible.
//   2. D-Bus: org.freedesktop.ScreenSaver.Inhibit o, si no existe,
//      org.freedesktop.portal.Inhibit (X11, GNOME…). Llamadas asíncronas.
#pragma once

#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QString>
#include <QtGui/QWindow>
#include <QtQml/qqmlregistration.h>

#include <memory>

class IdleInhibitor : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    /// Inhibir mientras sea true (p. ej. `player.status === 2`).
    Q_PROPERTY(bool active READ active WRITE setActive NOTIFY activeChanged)
    /// Ventana cuya superficie se usa en Wayland.
    Q_PROPERTY(QWindow *window READ window WRITE setWindow NOTIFY windowChanged)
    /// Mecanismo en uso: "wayland", "screensaver", "portal" o "" si ninguno.
    Q_PROPERTY(QString backend READ backend NOTIFY backendChanged)

public:
    explicit IdleInhibitor(QObject *parent = nullptr);
    ~IdleInhibitor() override;

    bool active() const { return m_active; }
    void setActive(bool active);
    QWindow *window() const { return m_window; }
    void setWindow(QWindow *window);
    QString backend() const { return m_backend; }

Q_SIGNALS:
    void activeChanged();
    void windowChanged();
    void backendChanged();

private:
    void update();
    void inhibit();
    void release();
    void setBackend(const QString &backend);

    bool inhibitWayland();
    void releaseWayland();
    void inhibitDbus();
    void releaseDbus();

    struct Wayland;
    std::unique_ptr<Wayland> m_wayland;

    bool m_active = false;
    bool m_inhibited = false;
    QPointer<QWindow> m_window;
    QMetaObject::Connection m_visibleConnection;
    QString m_backend;

    // D-Bus: la respuesta llega después; `m_wantDbus` dice si sigue haciendo falta.
    bool m_wantDbus = false;
    bool m_dbusPending = false;
    uint m_cookie = 0;    // org.freedesktop.ScreenSaver
    QString m_portalHandle; // org.freedesktop.portal.Request
};
