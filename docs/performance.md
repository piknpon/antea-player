# Presupuestos de rendimiento

"Potencia siendo pequeño" (spec §1) en cifras: objetivos, cómo se miden y
los resultados en el hardware de referencia. Para reproducirlos:

```sh
nix-shell --run './scripts/bench-startup.sh 10'   # o ./scripts/bench-startup.sh 10 fuera de NixOS
```

El script compila en release y genera los fixtures con el codificador de mpv:
un clip H.264 1080p30 con audio Opus de 1 s y otro de 20 s, una carpeta con
1 archivo y otra con 500 (1 real + 499 enlaces duros). Corre con un entorno
XDG aislado (sin config ni resume del usuario) y con `--no-resume`.

## Objetivos

| Presupuesto | Objetivo | Resultado | Estado |
|---|---|---|---|
| Primer frame de video en la GUI (arranque → `render()` con frame nuevo) | < 300 ms en local | 222 ms (v0.1.0; 185 ms tras T06-04) | ✅ |
| Carga en la CLI headless (arranque → `FileLoaded`) | < 300 ms | 89 ms | ✅ |
| Carpeta con 500 archivos frente a 1 (lazy loading, §3) | ± 10 % | CLI −3,4 % · GUI −1,4 % · hyperfine −0,6 % | ✅ |
| Memoria de la GUI en reposo | < 150 MiB | PSS 115 MiB (VmRSS 201) | ✅ en PSS, ❌ en VmRSS |
| Memoria de la GUI reproduciendo 1080p | < 150 MiB | PSS 147 MiB (VmRSS 234) | ✅ desde [T06-04](task/T06-04-memoria-gui.md) (antes 162 MiB); margen justo |
| Memoria de la CLI headless reproduciendo 1080p | < 150 MiB | VmRSS 144 MiB (PSS 95) | ✅ |
| Binario release | `lto = "thin"`, `codegen-units = 1`, `strip = true` | aplicados: GUI 4,7 MiB, CLI 3,3 MiB (v0.1.0) | ✅ |

### Cómo se mide

- **Marcas de tiempo:** las de los logs de `tracing` (UTC con µs), restadas
  del instante de lanzamiento del proceso.
  - CLI: `archivo cargado`, cuando llega `FileLoaded`.
  - GUI: `primer frame de video presentado`, el primer `mpv_render_context_render`
    con frame nuevo, en el hilo de render de Qt.
- **Medianas:** se toma la mediana de 10 ejecuciones por caso.
- **hyperfine:** mide la CLI de arranque a salida. Un ayudante envía `q` por
  stdin en cuanto el archivo carga; sin eso, con 500 archivos la CLI
  reproduciría la carpeta entera.
- **Memoria:** de `/proc/<pid>/status` y `/proc/<pid>/smaps_rollup`; ver la
  sección siguiente.
  - GUI: 3 s después de arrancar sin archivo, o 6 s después de empezar a reproducir.
  - CLI: 4 s después de empezar a reproducir.

### Qué memoria cuenta

`VmRSS` cuenta entera cada página residente de las bibliotecas compartidas.
En la GUI, la mayor parte es del driver de GL, que comparten todos los
procesos OpenGL del sistema:
- `libLLVM` (≈ 40 MiB): Mesa radeonsi la usa para compilar shaders;
- `libgallium` (≈ 18 MiB);
- Qt (≈ 30 MiB).

Por eso se dan tres cifras:

- **VmRSS:** lo que muestra `top`. Sobrestima lo atribuible a la aplicación.
- **PSS:** reparte cada página compartida entre los procesos que la usan. Es
  la métrica del presupuesto.
- **Anónima:** memoria propia del proceso: montón, pilas, buffers de mpv y de
  Qt. Es lo que depende directamente de nuestro código.

## Resultados v0.1.0 (2026-12-22, 10 ejecuciones por caso, medianas)

Respecto a T06-04, el primer frame de la GUI pasa de 185 a 222 ms y la memoria anónima
reproduciendo, de 80 a 85 MiB. Coincide con lo que se añadió en la fase 07: más QML al arrancar
(ayuda, avisos), la traducción, el inhibidor de inactividad y las preferencias de sesión. Siguen
dentro de presupuesto. Si la PSS reproduciendo (147 MiB) se acerca más al tope, la primera medida
sería crear los paneles de forma perezosa (`Loader`).

| Medida | 1 archivo | 500 archivos | Diferencia |
|---|---|---|---|
| CLI headless: arranque → `FileLoaded` | 89 ms | 86 ms | −3,4 % |
| GUI: arranque → primer frame de video presentado | 222 ms | 219 ms | −1,4 % |

### `antea-cli play --headless`: arranque → carga → salida con `q` (hyperfine)

| Command | Mean Wall Time [ms] | Change |
|:---|---:|---:|
| `1 archivo` | 297.6 ± 7.4 | |
| `500 archivos` | 295.8 ± 4.4 | −0.6% |

El tiempo total incluye el apagado ordenado de mpv y del runtime, unos
200 ms más que la carga.

### Memoria

| Proceso | VmRSS | PSS | Anónima |
|---|---|---|---|
| GUI en reposo (sin archivo) | 200.7 MiB | 115.3 MiB | 58.8 MiB |
| GUI reproduciendo H.264 1080p30 | 233.7 MiB | 146.7 MiB | 84.5 MiB |
| CLI headless reproduciendo H.264 1080p30 | 144.0 MiB | 95.2 MiB | 62.5 MiB |

Antes de T06-04 la GUI reproduciendo ocupaba 244,9 MiB de VmRSS, 161,9 MiB de PSS
y 96,3 MiB de memoria anónima. Sin el display nativo, mpv no podía usar la interop
VA-API ↔ OpenGL y decodificaba con `vaapi-copy`: bajaba cada frame a la CPU y
lo volvía a subir. Con `vaapi` directo los frames no salen de la GPU (§1), y
además se ahorra memoria y CPU. Detalle en [T06-04](task/T06-04-memoria-gui.md).

### Binarios release

| Binario | Sin `strip` (T06-01) | Con `strip` (T06-03) | v0.1.0 |
|---|---|---|---|
| antea-player | 6.0 MiB | 4.6 MiB | 4.7 MiB |
| antea-cli | 4.0 MiB | 3.2 MiB | 3.3 MiB |

Los dos enlazan dinámicamente con libmpv y Qt 6, que no cuentan en su tamaño.

## Hardware de referencia

| | |
|---|---|
| CPU | AMD Ryzen 5 8600G (6 núcleos / 12 hilos) |
| GPU | Radeon 760M integrada (Mesa 26.3.2, radeonsi, OpenGL) |
| RAM | 27 GiB disponibles para el sistema |
| Sistema | NixOS 26.11, kernel 7.3.8, Wayland (niri) |
| Bibliotecas | mpv 0.42.0 (libmpv 2.6), Qt 6.12.1 |
| Decodificación | `hwdec=auto-safe` → `vaapi` en la GUI, `vaapi-copy` en headless |

Los tiempos de la GUI incluyen crear la ventana en el compositor, con la
sesión desbloqueada. Con la pantalla bloqueada, el compositor no entrega
callbacks de frame y las cifras no son representativas.
