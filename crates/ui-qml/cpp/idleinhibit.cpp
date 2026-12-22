#include "idleinhibit.h"

#include "antea_config.h"

#include <QtCore/QDebug>
#include <QtCore/QVariantMap>
#include <QtDBus/QDBusConnection>
#include <QtDBus/QDBusConnectionInterface>
#include <QtDBus/QDBusMessage>
#include <QtDBus/QDBusObjectPath>
#include <QtDBus/QDBusPendingCallWatcher>
#include <QtDBus/QDBusPendingReply>
#include <QtGui/QGuiApplication>
#include <QtGui/qguiapplication_platform.h>

#include <cstring>

#ifdef ANTEA_IDLE_INHIBIT_WAYLAND
#include <QtGui/qpa/qplatformnativeinterface.h>
#include <wayland-client.h>

#include "idle-inhibit-unstable-v1-client-protocol.h"
#endif

namespace {

const char *const kScreenSaverService = "org.freedesktop.ScreenSaver";
const char *const kPortalService = "org.freedesktop.portal.Desktop";
const char *const kReason = "Reproduciendo video";

} // namespace

#ifdef ANTEA_IDLE_INHIBIT_WAYLAND

// Objetos de Wayland en una cola propia: el registro y el roundtrip no tocan
// la cola de Qt. Todo se usa desde el hilo de la GUI.
struct IdleInhibitor::Wayland
{
    wl_display *display = nullptr;
    wl_event_queue *queue = nullptr;
    wl_display *wrapper = nullptr;
    wl_registry *registry = nullptr;
    zwp_idle_inhibit_manager_v1 *manager = nullptr;
    zwp_idle_inhibitor_v1 *inhibitor = nullptr;

    static void global(void *data, wl_registry *registry, uint32_t name, const char *interface,
                       uint32_t /*version*/)
    {
        auto *self = static_cast<Wayland *>(data);
        if (std::strcmp(interface, zwp_idle_inhibit_manager_v1_interface.name) == 0) {
            self->manager = static_cast<zwp_idle_inhibit_manager_v1 *>(
                wl_registry_bind(registry, name, &zwp_idle_inhibit_manager_v1_interface, 1));
        }
    }
    static void globalRemove(void *, wl_registry *, uint32_t) {}

    // Busca el gestor de inhibidores; false si el compositor no lo ofrece.
    bool init(wl_display *qtDisplay)
    {
        static const wl_registry_listener listener = {&Wayland::global, &Wayland::globalRemove};
        display = qtDisplay;
        queue = wl_display_create_queue(display);
        wrapper = static_cast<wl_display *>(wl_proxy_create_wrapper(display));
        wl_proxy_set_queue(reinterpret_cast<wl_proxy *>(wrapper), queue);
        registry = wl_display_get_registry(wrapper);
        wl_registry_add_listener(registry, &listener, this);
        wl_display_roundtrip_queue(display, queue);
        return manager != nullptr;
    }

    ~Wayland()
    {
        if (inhibitor)
            zwp_idle_inhibitor_v1_destroy(inhibitor);
        if (manager)
            zwp_idle_inhibit_manager_v1_destroy(manager);
        if (registry)
            wl_registry_destroy(registry);
        if (wrapper)
            wl_proxy_wrapper_destroy(wrapper);
        if (queue)
            wl_event_queue_destroy(queue);
        if (display)
            wl_display_flush(display);
    }
};

#else

struct IdleInhibitor::Wayland
{
};

#endif

IdleInhibitor::IdleInhibitor(QObject *parent) : QObject(parent) {}

IdleInhibitor::~IdleInhibitor()
{
    release();
}

void IdleInhibitor::setActive(bool active)
{
    if (m_active == active)
        return;
    m_active = active;
    Q_EMIT activeChanged();
    update();
}

void IdleInhibitor::setWindow(QWindow *window)
{
    if (m_window == window)
        return;
    // La superficie de Wayland cambia con la ventana: se rehace el inhibidor.
    release();
    QObject::disconnect(m_visibleConnection);
    m_window = window;
    if (window) {
        // Al ocultarse y volver a mostrarse, Qt recrea el wl_surface.
        m_visibleConnection = connect(window, &QWindow::visibleChanged, this, [this] {
            release();
            update();
        });
    }
    Q_EMIT windowChanged();
    update();
}

void IdleInhibitor::update()
{
    const bool wanted = m_active && m_window && m_window->isVisible();
    if (wanted && !m_inhibited)
        inhibit();
    else if (!wanted && m_inhibited)
        release();
}

void IdleInhibitor::setBackend(const QString &backend)
{
    if (m_backend == backend)
        return;
    m_backend = backend;
    Q_EMIT backendChanged();
}

void IdleInhibitor::inhibit()
{
    m_inhibited = true;
    if (inhibitWayland()) {
        setBackend(QStringLiteral("wayland"));
        qDebug("inactividad inhibida (wayland idle-inhibit)");
        return;
    }
    inhibitDbus();
}

void IdleInhibitor::release()
{
    if (!m_inhibited)
        return;
    m_inhibited = false;
    releaseWayland();
    releaseDbus();
    qDebug("inhibición de inactividad liberada");
}

bool IdleInhibitor::inhibitWayland()
{
#ifdef ANTEA_IDLE_INHIBIT_WAYLAND
    auto *app = qGuiApp ? qGuiApp->nativeInterface<QNativeInterface::QWaylandApplication>()
                        : nullptr;
    if (!app || !m_window)
        return false;
    if (!m_wayland) {
        m_wayland = std::make_unique<Wayland>();
        if (!m_wayland->init(app->display())) {
            qInfo("el compositor no ofrece zwp_idle_inhibit_manager_v1; se usa D-Bus");
            return false;
        }
    }
    if (!m_wayland->manager)
        return false;
    auto *native = qGuiApp->platformNativeInterface();
    auto *surface = native ? static_cast<wl_surface *>(
                                 native->nativeResourceForWindow("surface", m_window))
                           : nullptr;
    if (!surface)
        return false;
    m_wayland->inhibitor =
        zwp_idle_inhibit_manager_v1_create_inhibitor(m_wayland->manager, surface);
    wl_display_flush(m_wayland->display);
    return true;
#else
    return false;
#endif
}

void IdleInhibitor::releaseWayland()
{
#ifdef ANTEA_IDLE_INHIBIT_WAYLAND
    if (m_wayland && m_wayland->inhibitor) {
        zwp_idle_inhibitor_v1_destroy(m_wayland->inhibitor);
        m_wayland->inhibitor = nullptr;
        wl_display_flush(m_wayland->display);
    }
#endif
}

void IdleInhibitor::inhibitDbus()
{
    m_wantDbus = true;
    if (m_dbusPending || m_cookie != 0 || !m_portalHandle.isEmpty())
        return; // ya hay (o está llegando) una inhibición
    QDBusConnection bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) {
        qWarning("sin bus de sesión D-Bus: no se puede inhibir el salvapantallas");
        return;
    }
    auto *iface = bus.interface();
    QDBusMessage call;
    bool screensaver = false;
    if (iface && iface->isServiceRegistered(QString::fromLatin1(kScreenSaverService))) {
        call = QDBusMessage::createMethodCall(QString::fromLatin1(kScreenSaverService),
                                              QStringLiteral("/org/freedesktop/ScreenSaver"),
                                              QString::fromLatin1(kScreenSaverService),
                                              QStringLiteral("Inhibit"));
        call << QStringLiteral("antea-player") << QString::fromUtf8(kReason);
        screensaver = true;
    } else if (iface && iface->isServiceRegistered(QString::fromLatin1(kPortalService))) {
        call = QDBusMessage::createMethodCall(QString::fromLatin1(kPortalService),
                                              QStringLiteral("/org/freedesktop/portal/desktop"),
                                              QStringLiteral("org.freedesktop.portal.Inhibit"),
                                              QStringLiteral("Inhibit"));
        QVariantMap options;
        options.insert(QStringLiteral("reason"), QString::fromUtf8(kReason));
        call << QString() << uint(8) /* idle */ << options;
    } else {
        qWarning("no hay forma de inhibir el salvapantallas (ni Wayland ni D-Bus)");
        setBackend(QString());
        return;
    }
    m_dbusPending = true;
    auto *watcher = new QDBusPendingCallWatcher(bus.asyncCall(call), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this,
            [this, screensaver](QDBusPendingCallWatcher *w) {
                w->deleteLater();
                m_dbusPending = false;
                if (screensaver) {
                    QDBusPendingReply<uint> reply = *w;
                    if (reply.isError()) {
                        qWarning() << "ScreenSaver.Inhibit falló:" << reply.error().message();
                        return;
                    }
                    m_cookie = reply.value();
                    setBackend(QStringLiteral("screensaver"));
                } else {
                    QDBusPendingReply<QDBusObjectPath> reply = *w;
                    if (reply.isError()) {
                        qWarning() << "portal Inhibit falló:" << reply.error().message();
                        return;
                    }
                    m_portalHandle = reply.value().path();
                    setBackend(QStringLiteral("portal"));
                }
                qDebug() << "inactividad inhibida por D-Bus:" << m_backend;
                if (!m_wantDbus)
                    releaseDbus(); // se liberó mientras llegaba la respuesta
            });
}

void IdleInhibitor::releaseDbus()
{
    m_wantDbus = false;
    if (m_dbusPending)
        return; // se libera al llegar la respuesta
    QDBusConnection bus = QDBusConnection::sessionBus();
    if (m_cookie != 0) {
        QDBusMessage call = QDBusMessage::createMethodCall(
            QString::fromLatin1(kScreenSaverService), QStringLiteral("/org/freedesktop/ScreenSaver"),
            QString::fromLatin1(kScreenSaverService), QStringLiteral("UnInhibit"));
        call << m_cookie;
        bus.asyncCall(call);
        m_cookie = 0;
    }
    if (!m_portalHandle.isEmpty()) {
        QDBusMessage call = QDBusMessage::createMethodCall(
            QString::fromLatin1(kPortalService), m_portalHandle,
            QStringLiteral("org.freedesktop.portal.Request"), QStringLiteral("Close"));
        bus.asyncCall(call);
        m_portalHandle.clear();
    }
}
