# QA de release v0.1 (T07-07)

Fecha: 2026-12-22. Hardware de referencia: el de [`performance.md`](performance.md) (Ryzen 5
8600G, Radeon 760M, Mesa 26.3.2, NixOS 26.11, niri en Wayland). Binario release salvo que se
indique otra cosa. La UI se manejó con `wtype` y `wlrctl`, y se comprobó con capturas a pantalla
completa. Los avisos de Qt se registraron con `QT_FORCE_STDERR_LOGGING=1` (ver el hallazgo 1).

## Prueba de humo automática

`scripts/smoke-gui.sh` arranca la GUI en español y en inglés y falla si:
- no se presenta el primer frame;
- aparece un aviso de QML (`qrc:/qt/qml/org/antea/player/…`), un pánico o un `ERROR`.

Sin sesión gráfica usa `QT_QPA_PLATFORM=offscreen` y solo comprueba que el QML carga, porque
offscreen no presenta frames. Para verificar que detecta errores, se introdujo un `ReferenceError`
en `main.qml` y el script falló, como debía.

| Modo | Resultado |
|---|---|
| Wayland (es, en) | ✅ primer frame, sin avisos |
| offscreen (es, en) | ✅ QML sin avisos |

## Rendimiento por formato

A pantalla completa (1920×1080, 144 Hz), medido 10 s tras 3 s de calentamiento:
- **decodificador:** el del `log-file` de mpv;
- **frames nuevos/s:** de la traza `ui=debug`;
- **CPU:** de `/proc/<pid>/stat`.

| Archivo | Decodificador | Frames nuevos/s | CPU | RSS | Avisos |
|---|---|---|---|---|---|
| H.264 1080p60 | vaapi | 61 | 10 % | 243 MiB | 0 |
| HEVC 10 bits 2160p30 | vaapi | 31 | 7 % | 302 MiB | 0 |
| AV1 1080p30 | vaapi | 31 | 5 % | 219 MiB | 0 |
| H.264 VFR 720p (~13 fps de contenido) | vaapi | 13 | 2 % | 224 MiB | 0 |
| MKV con 2 audios y 2 subtítulos | vaapi | 31 | 6 % | 244 MiB | 0 |
| H.264 1080p60 en X11 (`QT_QPA_PLATFORM=xcb`) | vaapi (tras el arreglo 2) | 61 | 9 % | 241 MiB | 0 |

Todos los formatos se reproducen con decodificación por hardware sin copia, al ritmo del
contenido y sin avisos.

## Funcionalidad y robustez

| Caso | Resultado |
|---|---|
| MKV con varias pistas: panel PISTAS, cambiar a «eng · English · opus» y elegir subtítulos con j/k/tab/enter | ✅ etiquetas compuestas en QML; subtítulos UTF-8 (ñ, tildes) bien |
| `.srt` externo cargado con «Cargar subtítulo…» y editado en disco | ✅ se ve el cambio en ~1,5 s, sin reiniciar mpv |
| Archivo corrupto (bytes aleatorios) | ✅ aviso «NO SE PUDO REPRODUCIR» y OSD «FALLO» (T07-01) |
| Archivo truncado al 40 % | ✅ reproduce hasta el corte y pasa al siguiente de la carpeta |
| Ruta con unicode y espacios (`vídeo con espacios ñ — prueba.mkv`) | ✅ |
| 40 saltos seguidos (`l`/`h`) y siguiente/anterior encadenados (`npnp…`) | ✅ sin pánicos; saltar más allá del final pasa al siguiente ítem |
| Carpeta con 5000 archivos | ✅ escaneo y primer frame casi a la vez (6 ms de diferencia); lista «1 / 5000»; `G` va al último; miniaturas solo de lo visible (152 KiB de caché) |
| Miniaturas de HEVC de 10 bits y AV1 | ✅ tras el arreglo 3 |
| Silencio (`m`), volumen y su persistencia | ✅ (T07-03) |
| Inhibición del salvapantallas: Wayland y X11 (D-Bus) | ✅ (T07-02) |
| Interfaz en inglés y en español | ✅ (T07-05) |
| Prueba de resistencia: 15 min en bucle (H.264 1080p60) | ver la tabla siguiente |

### Prueba de resistencia

H.264 1080p60 en bucle (`loop-file=inf`), memoria anónima del proceso:

| Tanda | Duración | Evolución | Resultado |
|---|---|---|---|
| 1 (ventana en mosaico, en uso del equipo) | 15 min | 100 → 113 MiB y, entre los minutos 2 y 3, **salto único a 490 MiB**; plana hasta el final (±1 MiB) | ⚠️ ver hallazgo 6 |
| 2 (pantalla completa) | 4 min | 81 → 123 MiB, crecimiento lento | ✅ |
| 3 (pantalla completa) | 10 min | 82 → 122 MiB; glibc la devuelve a 98 MiB a los 5 min; estable en 115 MiB | ✅ acotada, sin fuga |

heaptrack (3 min en bucle): 61 MiB de heap vivo al final, pico de 106 MiB, ningún origen que
crezca sin control. La variación de la memoria anónima es memoria liberada que glibc retiene y
devuelve, no memoria viva.

## Hallazgos y arreglos

1. **Avisos de QML invisibles.** Si stderr no es una terminal, Qt 6 envía sus mensajes al journal
   de systemd, y los avisos de QML no aparecían en los logs de las pruebas. Arreglado en las
   pruebas: `smoke-gui.sh` fuerza `QT_FORCE_STDERR_LOGGING=1`. Al lanzar la GUI desde una terminal
   los avisos sí salen.
2. **X11 sin zero-copy.** En X11, Qt usa GLX por defecto y la interop VA-API ↔ OpenGL de mpv solo
   funciona sobre EGL, así que caía a `vaapi-copy` (15 % de CPU). Arreglado: `antea-player` fija
   `QT_XCB_GL_INTEGRATION=xcb_egl` si no está definida, y ahora usa `vaapi` (9 %).
3. **Miniaturas de fuentes de 10 bits.** El codificador JPEG de las miniaturas no admite 10 bits
   (`mjpeg: Specified bit depth 10 not possible`). Arreglado: `format=yuv420p` en la cadena de
   filtros.
4. **Diálogo de archivos de Qt** (P1). `FileDialog` usaba la implementación propia de Qt Quick, no
   el diálogo del escritorio (portal), y sus botones («Open», «Cancel», «Filter») no se traducen
   porque no se cargan las traducciones de Qt (`qtbase_es.qm`). Arreglado después de la v0.2: si hay
   portal instalado, se usa (`crates/ui-qml/src/dialogs.rs`). Sin él, queda como estaba.
5. **Recargar subtítulos sin archivo** (abierto, menor). Si el `.srt` vigilado cambia cuando la
   lista ya terminó, mpv registra «Cannot reload while not initialized» como `ERROR`. Es inofensivo.

6. **Salto único de memoria en la prueba de resistencia** (abierto, P1). En la tanda 1, la memoria
   anónima saltó a 490 MiB una sola vez y se quedó estable. No se repitió en dos tandas más (14 min
   en total) y el heap vivo no lo refleja. Hipótesis: la ventana quedó oculta u ocluida mientras se
   usaba el equipo (Qt deja de dibujar y mpv acumula frames). Por investigar provocándolo a propósito.

## No probado

- Otras GPU y drivers (Intel, NVIDIA): solo se probó el hardware de referencia.
- GNOME y KDE como escritorios: el respaldo D-Bus del inhibidor se verificó con el servicio
  `org.freedesktop.ScreenSaver` de niri.
- Una prueba de resistencia de 2 h: se hizo una de 15 min (arriba).
