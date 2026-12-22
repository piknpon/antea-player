//! Muestra video en una ventana OpenGL con `RenderHandle` (zero-copy).
//!
//! ```sh
//! cargo run -p antea-mpv-backend --features example-gl --example gl_window [URL]
//! ```
//!
//! El bucle espera a que mpv avise de un frame nuevo (callback de
//! actualización → evento SDL) y entonces dibuja en el framebuffer de la
//! ventana; ningún frame pasa por la CPU.

use std::sync::Mutex;

use antea_core::config::Config;
use antea_core::model::{PlayerCommand, PlayerEvent};
use antea_core::ports::PlaybackEngine;
use antea_mpv_backend::{EngineMode, MpvEngine, NativeDisplay};
use sdl2::event::Event;
use sdl2::video::GLProfile;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "av://lavfi:testsrc2=size=1280x720:rate=60".to_owned());

    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let gl_attr = video.gl_attr();
    gl_attr.set_context_profile(GLProfile::Core);
    gl_attr.set_context_version(3, 3);
    let window = video
        .window("antea-player · gl_window", 1280, 720)
        .opengl()
        .resizable()
        .build()?;
    let _gl = window.gl_create_context()?;

    let engine = MpvEngine::new(&Config::default(), EngineMode::Gui)?;
    let mut events = engine.take_events()?;
    let mut render = engine.create_render_handle(
        Box::new(|name| {
            // SAFETY: `name` es una cadena C válida y el contexto GL de SDL está
            // actual en este hilo mientras mpv resuelve funciones.
            unsafe { sdl2::sys::SDL_GL_GetProcAddress(name.as_ptr()) }
        }),
        // Ejemplo mínimo: sin display nativo (hwdec con copia si lo hay).
        NativeDisplay::NONE,
    )?;

    let event_subsystem = sdl.event()?;
    event_subsystem.register_custom_event::<Redraw>()?;
    let sender = Mutex::new(event_subsystem.event_sender());
    render.set_update_callback(Box::new(move || {
        if let Ok(sender) = sender.lock() {
            let _ = sender.push_custom_event(Redraw);
        }
    }));

    engine.send(PlayerCommand::Load(url.into()))?;
    let mut pump = sdl.event_pump()?;
    let mut frames = 0u64;
    'main: loop {
        // Despierta con los frames (evento SDL) o cada 50 ms para leer los
        // eventos de mpv (p. ej. el fin del archivo).
        let first = pump.wait_event_timeout(50);
        for event in first.into_iter().chain(pump.poll_iter()) {
            match event {
                Event::Quit { .. } => break 'main,
                Event::User { .. } if render.update_flags() => {
                    let (w, h) = window.drawable_size();
                    render.render(0, i32::try_from(w)?, i32::try_from(h)?, true)?;
                    window.gl_swap_window();
                    render.report_swap();
                    frames += 1;
                }
                _ => {}
            }
        }
        while let Ok(event) = events.try_recv() {
            if matches!(event, PlayerEvent::EndOfFile { .. }) {
                break 'main;
            }
        }
    }
    println!("{frames} frames dibujados");
    // Orden de destrucción: primero el contexto de render, luego el motor.
    drop(render);
    drop(engine);
    Ok(())
}

struct Redraw;
