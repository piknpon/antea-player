//! Coalescencia de `Position` para no saturar el hilo de QML (§3).

use std::time::{Duration, Instant};

use tokio::sync::{mpsc, watch};

use crate::model::{PlaybackState, PlayerEvent};

/// Cambio mínimo de posición para emitir (por defecto 100 ms).
pub const DEFAULT_MIN_DELTA: Duration = Duration::from_millis(100);
/// Intervalo mínimo entre emisiones (por defecto 100 ms).
pub const DEFAULT_MIN_INTERVAL: Duration = Duration::from_millis(100);
/// Un salto de al menos esta magnitud se trata como *seek* y se emite ya.
pub const DEFAULT_JUMP_THRESHOLD: Duration = Duration::from_secs(1);
/// Capacidad del canal de eventos discretos de [`spawn_coalesced`].
pub const DISCRETE_EVENT_CAPACITY: usize = 64;

/// Filtro puro de frecuencia para posiciones.
///
/// Emite una posición si es la primera, si se forzó con
/// [`force`](Self::force), si es un salto (≥ `jump_threshold`, típicamente un
/// *seek*) o si han pasado `min_interval` desde la última emisión **y** la
/// posición cambió al menos `min_delta`. La última posición retenida puede
/// emitirse más tarde con [`flush`](Self::flush) (emisión final).
#[derive(Debug, Clone)]
pub struct PositionCoalescer {
    min_delta: Duration,
    min_interval: Duration,
    jump_threshold: Duration,
    last: Option<(Instant, Duration)>,
    forced: bool,
    pending: Option<Duration>,
}

impl Default for PositionCoalescer {
    fn default() -> Self {
        Self::new(DEFAULT_MIN_DELTA, DEFAULT_MIN_INTERVAL)
    }
}

impl PositionCoalescer {
    /// Coalescedor con los umbrales indicados.
    pub fn new(min_delta: Duration, min_interval: Duration) -> Self {
        Self {
            min_delta,
            min_interval,
            jump_threshold: DEFAULT_JUMP_THRESHOLD.max(min_delta),
            last: None,
            forced: false,
            pending: None,
        }
    }

    /// Ofrece una posición observada en `now`; devuelve `Some` si debe emitirse.
    pub fn offer(&mut self, now: Instant, pos: Duration) -> Option<Duration> {
        let emit = match self.last {
            None => true,
            Some(_) if self.forced => true,
            Some((at, last)) => {
                let delta = pos.abs_diff(last);
                delta >= self.jump_threshold
                    || (now.saturating_duration_since(at) >= self.min_interval
                        && delta >= self.min_delta)
            }
        };
        if emit {
            self.emit(now, pos)
        } else {
            self.pending = (Some(pos) != self.last.map(|(_, p)| p)).then_some(pos);
            None
        }
    }

    /// La próxima posición ofrecida se emitirá sin filtrar (eventos
    /// discretos: *seek*, pausa, `FileLoaded`).
    pub fn force(&mut self) {
        self.forced = true;
    }

    /// Instante a partir del cual [`flush`](Self::flush) emitiría la
    /// posición retenida, si hay alguna.
    pub fn pending_deadline(&self) -> Option<Instant> {
        self.pending?;
        Some(match self.last {
            Some((at, _)) => at + self.min_interval,
            None => Instant::now(),
        })
    }

    /// Emite la posición retenida (la más reciente no emitida), si existe.
    pub fn flush(&mut self, now: Instant) -> Option<Duration> {
        let pos = self.pending.take()?;
        self.emit(now, pos)
    }

    /// Descarta la posición retenida (p. ej. pertenece al archivo anterior).
    pub fn discard_pending(&mut self) {
        self.pending = None;
    }

    fn emit(&mut self, now: Instant, pos: Duration) -> Option<Duration> {
        self.last = Some((now, pos));
        self.forced = false;
        self.pending = None;
        Some(pos)
    }
}

/// Lanza (en el runtime actual de `tokio`) una tarea que consume los eventos
/// crudos del motor y devuelve:
///
/// - un `watch` con el [`PlaybackState`] reducido, donde `position` se
///   actualiza como mucho cada ~100 ms (o de inmediato tras un evento discreto
///   o un salto);
/// - un canal acotado con los eventos discretos (todo salvo `Position`), en
///   orden y sin pérdidas.
///
/// La tarea termina cuando se cierra `rx`. Si nadie lee los eventos
/// discretos, el canal se llena y se aplica contrapresión al motor.
///
/// # Panics
/// Si se llama fuera de un runtime de `tokio`.
pub fn spawn_coalesced(
    rx: mpsc::Receiver<PlayerEvent>,
) -> (watch::Receiver<PlaybackState>, mpsc::Receiver<PlayerEvent>) {
    spawn_coalesced_with(rx, PositionCoalescer::default())
}

/// Como [`spawn_coalesced`] con un [`PositionCoalescer`] a medida.
pub fn spawn_coalesced_with(
    mut rx: mpsc::Receiver<PlayerEvent>,
    mut coalescer: PositionCoalescer,
) -> (watch::Receiver<PlaybackState>, mpsc::Receiver<PlayerEvent>) {
    let (state_tx, state_rx) = watch::channel(PlaybackState::default());
    let (discrete_tx, discrete_rx) = mpsc::channel(DISCRETE_EVENT_CAPACITY);
    tokio::spawn(async move {
        let set_position = |pos: Duration| state_tx.send_modify(|s| s.position = pos);
        loop {
            let deadline = coalescer.pending_deadline();
            let wake_at = deadline.map_or_else(far_future, tokio::time::Instant::from_std);
            let event = tokio::select! {
                biased;
                event = rx.recv() => match event {
                    Some(event) => event,
                    None => break,
                },
                () = tokio::time::sleep_until(wake_at), if deadline.is_some() => {
                    if let Some(pos) = coalescer.flush(now()) {
                        set_position(pos);
                    }
                    continue;
                }
            };
            match event {
                PlayerEvent::Position(pos) => {
                    if let Some(pos) = coalescer.offer(now(), pos) {
                        set_position(pos);
                    }
                }
                event => {
                    match &event {
                        // La posición retenida pertenece al archivo anterior.
                        PlayerEvent::FileLoaded { .. } => coalescer.discard_pending(),
                        // Publicar la última posición antes del evento discreto.
                        PlayerEvent::Paused(_) | PlayerEvent::EndOfFile { .. } => {
                            if let Some(pos) = coalescer.flush(now()) {
                                set_position(pos);
                            }
                        }
                        _ => {}
                    }
                    if matches!(
                        event,
                        PlayerEvent::FileLoaded { .. }
                            | PlayerEvent::Paused(_)
                            | PlayerEvent::EndOfFile { .. }
                    ) {
                        coalescer.force();
                    }
                    state_tx.send_modify(|s| s.apply(&event));
                    // Si el receptor se descartó, el estado sigue publicándose.
                    let _ = discrete_tx.send(event).await;
                }
            }
        }
    });
    (state_rx, discrete_rx)
}

fn now() -> Instant {
    tokio::time::Instant::now().into_std()
}

fn far_future() -> tokio::time::Instant {
    tokio::time::Instant::now() + Duration::from_secs(86_400)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EndReason, Status};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn thousand_positions_at_1ms_emit_about_ten() {
        let mut c = PositionCoalescer::default();
        let start = Instant::now();
        let emitted = (0..1_000)
            .filter_map(|i| c.offer(start + ms(i), ms(i)))
            .count();
        assert!(emitted <= 11, "emitió {emitted}");
        assert!(emitted >= 9, "emitió {emitted}");
    }

    #[test]
    fn force_and_jumps_bypass_the_filter() {
        let mut c = PositionCoalescer::default();
        let t = Instant::now();
        assert_eq!(c.offer(t, ms(0)), Some(ms(0)));
        assert_eq!(c.offer(t + ms(1), ms(1)), None);
        c.force();
        assert_eq!(c.offer(t + ms(2), ms(2)), Some(ms(2)));
        assert_eq!(c.offer(t + ms(3), ms(3)), None);
        // Seek: salto grande dentro del intervalo.
        assert_eq!(c.offer(t + ms(4), ms(30_000)), Some(ms(30_000)));
    }

    #[test]
    fn flush_emits_last_retained_position() {
        let mut c = PositionCoalescer::default();
        let t = Instant::now();
        c.offer(t, ms(0));
        assert_eq!(c.offer(t + ms(10), ms(10)), None);
        assert_eq!(c.offer(t + ms(20), ms(20)), None);
        assert_eq!(c.pending_deadline(), Some(t + ms(100)));
        assert_eq!(c.flush(t + ms(100)), Some(ms(20)));
        assert_eq!(c.flush(t + ms(200)), None);
        assert_eq!(c.pending_deadline(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn paused_propagates_immediately() {
        let (tx, rx) = mpsc::channel(16);
        let (mut state, mut discrete) = spawn_coalesced(rx);
        tx.send(PlayerEvent::FileLoaded {
            path: "/v/a.mkv".into(),
            duration: Some(ms(60_000)),
        })
        .await
        .unwrap();
        assert!(matches!(
            discrete.recv().await,
            Some(PlayerEvent::FileLoaded { .. })
        ));

        // Muchas posiciones seguidas sin avanzar el reloj…
        for i in 1..=50 {
            tx.send(PlayerEvent::Position(ms(i))).await.unwrap();
        }
        // …y la pausa llega de inmediato, sin esperar a ningún temporizador.
        tx.send(PlayerEvent::Paused(true)).await.unwrap();
        let start = tokio::time::Instant::now();
        assert_eq!(discrete.recv().await, Some(PlayerEvent::Paused(true)));
        assert_eq!(start.elapsed(), Duration::ZERO);
        let s = state.borrow_and_update().clone();
        assert_eq!(s.status, Status::Paused);
        assert_eq!(
            s.position,
            ms(50),
            "publica la última posición antes de pausar"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn positions_are_coalesced_in_the_watch() {
        let (tx, rx) = mpsc::channel(16);
        let (mut state, _discrete) = spawn_coalesced(rx);
        let mut updates = 0;
        let producer = tokio::spawn(async move {
            for i in 0..1_000u64 {
                tx.send(PlayerEvent::Position(ms(i))).await.unwrap();
                tokio::time::sleep(ms(1)).await;
            }
            tx.send(PlayerEvent::EndOfFile {
                reason: EndReason::Stop,
            })
            .await
            .unwrap();
        });
        while state.changed().await.is_ok() {
            updates += 1;
            if state.borrow_and_update().status == Status::Ended {
                break;
            }
        }
        producer.await.unwrap();
        assert!(updates <= 13, "{updates} actualizaciones del watch");
        assert_eq!(state.borrow().position, ms(999));
    }

    #[tokio::test(start_paused = true)]
    async fn trailing_position_is_flushed() {
        let (tx, rx) = mpsc::channel(16);
        let (mut state, _discrete) = spawn_coalesced(rx);
        tx.send(PlayerEvent::Position(ms(0))).await.unwrap();
        tx.send(PlayerEvent::Position(ms(40))).await.unwrap();
        state.changed().await.unwrap();
        assert_eq!(state.borrow_and_update().position, ms(0));
        // Sin más eventos, la posición retenida se publica tras el intervalo.
        state.changed().await.unwrap();
        assert_eq!(state.borrow_and_update().position, ms(40));
    }
}
