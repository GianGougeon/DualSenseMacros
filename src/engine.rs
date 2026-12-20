//! Evalua disparadores y ejecuta secuencias en hilos.

use crate::feedback::{light_color, Feedback, FeedbackSettings, DEFAULT_LIGHT};
use crate::hid::OutputState;
use crate::keys::Key;
use crate::output::{self, MouseButton};
use crate::pad::{
    AdaptiveTriggers, Button, Buttons, LightMode, MotionGesture, PadState, TouchGesture,
    ACCEL_PER_G, GYRO_PER_DPS, TOUCH_W,
};
use crate::script::{
    cycle_options, Action, GameMode, GyroActivation, GyroMouse, OverlayConfig, ProfileTarget,
    RunMode, Script, Step, StickMouse, TriggerKind, WaitCond,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Evaluacion de disparadores (logica pura, testeable)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrigEvent {
    /// El disparador del script `i` se activo.
    Fire(usize),
    /// El disparador del script `i` dejo de estar sostenido.
    End(usize),
}

#[derive(Debug, Default, Clone)]
struct TrigState {
    held: bool,
    fired: bool,
    press_at: Option<u64>,
    last_tap_at: Option<u64>,
    /// Secuencia: cuantos botones ya se apretaron en orden y cuando el ultimo.
    seq_pos: usize,
    seq_at: u64,
}

/// Desplazamiento minimo (unidades del touchpad) para que cuente como deslizar.
const SWIPE_MIN: i32 = 350;
/// Un toque dura menos que esto y casi no se mueve.
const TOUCH_TAP_MS: u64 = 250;
const TOUCH_TAP_MOVE: i32 = 120;

/// Sigue al primer dedo del touchpad y detecta gestos al levantarlo.
#[derive(Debug, Default, Clone)]
struct TouchTracker {
    start: Option<(u16, u16, u64)>,
    last: (u16, u16),
    clicked: bool,
    was_click: bool,
}

impl TouchTracker {
    fn update(&mut self, pad: &PadState, now_ms: u64) -> Vec<TouchGesture> {
        let mut out = Vec::new();
        let finger = pad.touch[0];
        let click = pad.buttons.has(Button::Touchpad);
        if click && !self.was_click {
            let x = finger.map(|f| f.0).or(self.start.map(|s| s.0)).unwrap_or(0);
            out.push(if x < TOUCH_W / 2 {
                TouchGesture::ClickLeft
            } else {
                TouchGesture::ClickRight
            });
            self.clicked = true;
        }
        self.was_click = click;
        match (finger, self.start) {
            (Some(p), None) => {
                self.start = Some((p.0, p.1, now_ms));
                self.last = p;
                self.clicked = click;
            }
            (Some(p), Some(_)) => self.last = p,
            (None, Some((sx, sy, t0))) => {
                let dx = self.last.0 as i32 - sx as i32;
                let dy = self.last.1 as i32 - sy as i32;
                let moved = dx.abs().max(dy.abs());
                // Un clic no cuenta ademas como toque o deslizamiento.
                if !self.clicked {
                    if moved >= SWIPE_MIN {
                        out.push(if dx.abs() > dy.abs() {
                            if dx > 0 {
                                TouchGesture::SwipeRight
                            } else {
                                TouchGesture::SwipeLeft
                            }
                        } else if dy > 0 {
                            TouchGesture::SwipeDown
                        } else {
                            TouchGesture::SwipeUp
                        });
                    } else if now_ms.saturating_sub(t0) < TOUCH_TAP_MS && moved < TOUCH_TAP_MOVE {
                        out.push(if sx < TOUCH_W / 2 {
                            TouchGesture::TapLeft
                        } else {
                            TouchGesture::TapRight
                        });
                    }
                }
                self.start = None;
                self.clicked = false;
            }
            (None, None) => {}
        }
        out
    }
}

/// Inclinacion que dispara (grados) y por debajo de la cual se suelta.
const TILT_ON_DEG: f32 = 35.0;
const TILT_OFF_DEG: f32 = 25.0;
/// Hay que sostener la inclinacion este tiempo para que cuente.
const TILT_HOLD_MS: u64 = 200;
/// Aceleracion (en g) que cuenta como sacudida, y espera entre sacudidas.
const SHAKE_G: f32 = 2.2;
const SHAKE_COOLDOWN_MS: u64 = 700;

/// Detecta sacudidas e inclinaciones con el acelerometro.
#[derive(Debug, Default, Clone)]
struct MotionTracker {
    /// Desde cuando se pasa el umbral (izquierda, derecha, adelante, atras).
    since: [Option<u64>; 4],
    on: [bool; 4],
    last_shake: Option<u64>,
    shake_now: bool,
}

impl MotionTracker {
    fn update(&mut self, pad: &PadState, now_ms: u64) {
        let [ax, ay, az] = pad.accel.map(|v| v as f32 / ACCEL_PER_G);
        let mag = (ax * ax + ay * ay + az * az).sqrt();
        self.shake_now = false;
        if mag >= SHAKE_G
            && self
                .last_shake
                .is_none_or(|t| now_ms.saturating_sub(t) >= SHAKE_COOLDOWN_MS)
        {
            self.shake_now = true;
            self.last_shake = Some(now_ms);
        }
        // La inclinacion solo se mide con el mando mas o menos quieto (cerca de 1 g).
        let steady = (0.6..1.4).contains(&mag);
        let roll = (-ax).atan2(ay.abs()).to_degrees(); // positivo: hacia la derecha
        let pitch = az.atan2(ay.abs()).to_degrees(); // positivo: hacia adelante
        let angles = [-roll, roll, pitch, -pitch];
        for (i, a) in angles.into_iter().enumerate() {
            if self.on[i] {
                if steady && a < TILT_OFF_DEG {
                    self.on[i] = false;
                    self.since[i] = None;
                }
            } else if steady && a >= TILT_ON_DEG {
                let t0 = *self.since[i].get_or_insert(now_ms);
                if now_ms.saturating_sub(t0) >= TILT_HOLD_MS {
                    self.on[i] = true;
                }
            } else {
                self.since[i] = None;
            }
        }
    }

    fn active(&self, g: MotionGesture) -> bool {
        match g {
            MotionGesture::Shake => self.shake_now,
            MotionGesture::TiltLeft => self.on[0],
            MotionGesture::TiltRight => self.on[1],
            MotionGesture::TiltForward => self.on[2],
            MotionGesture::TiltBack => self.on[3],
        }
    }
}

/// Lleva el estado de cada disparador entre reportes del mando.
#[derive(Default)]
pub struct Evaluator {
    states: Vec<TrigState>,
    touch: TouchTracker,
    motion: MotionTracker,
    /// Botones del reporte anterior (para ver cuales se acaban de apretar).
    prev: Buttons,
}

fn combo_set(t: &TriggerKind) -> Option<Buttons> {
    match t {
        TriggerKind::Combo { buttons } if !buttons.is_empty() => Some(Buttons::from_list(buttons)),
        _ => None,
    }
}

/// Condicion "sostenida" del disparador con el estado actual del mando.
fn condition(t: &TriggerKind, pad: &PadState, was_held: bool) -> bool {
    match t {
        TriggerKind::Combo { .. } => combo_set(t).is_some_and(|s| pad.buttons.contains_all(s)),
        TriggerKind::Hold { button, .. }
        | TriggerKind::DoubleTap { button, .. }
        | TriggerKind::Release { button }
        | TriggerKind::Tap { button, .. } => pad.buttons.has(*button),
        // Los gestos son eventos, no algo que se mantiene.
        TriggerKind::Touch { .. } => false,
        // El movimiento y las secuencias los sigue el evaluador (necesitan historia).
        TriggerKind::Motion { .. } | TriggerKind::Sequence { .. } => false,
        TriggerKind::Stick {
            stick,
            dir,
            min_mag,
        } => pad.stick_dir(*stick, *min_mag) == Some(*dir),
        TriggerKind::Trigger { trigger, threshold } => {
            let v = pad.trigger(*trigger);
            // Histeresis para que no tiemble cerca del umbral.
            let limit = if was_held {
                threshold.saturating_sub(10)
            } else {
                *threshold
            };
            v >= limit.max(1)
        }
    }
}

impl Evaluator {
    /// Reinicia el estado para una lista nueva de scripts, tomando lo que ya esta
    /// presionado como "sostenido" para no dispararlo de golpe.
    pub fn reset(&mut self, triggers: &[&TriggerKind], pad: &PadState) {
        self.states = triggers
            .iter()
            .map(|t| TrigState {
                held: condition(t, pad, false),
                ..Default::default()
            })
            .collect();
        self.prev = pad.buttons;
    }

    /// Evalua un reporte. `active[i]` indica si el script `i` puede dispararse.
    #[cfg(test)]
    pub fn update(
        &mut self,
        triggers: &[&TriggerKind],
        active: &[bool],
        pad: &PadState,
        now_ms: u64,
    ) -> Vec<TrigEvent> {
        let none = vec![None; triggers.len()];
        self.update_layered(triggers, &none, active, pad, now_ms)
    }

    /// Igual que `update`, pero para cada script se ignora su boton de capa (`layers[i]`).
    pub fn update_layered(
        &mut self,
        triggers: &[&TriggerKind],
        layers: &[Option<Button>],
        active: &[bool],
        pad: &PadState,
        now_ms: u64,
    ) -> Vec<TrigEvent> {
        if self.states.len() != triggers.len() {
            self.reset(triggers, pad);
        }
        let pads: Vec<PadState> = (0..triggers.len())
            .map(|i| {
                let mut p = *pad;
                if let Some(b) = layers.get(i).copied().flatten() {
                    p.buttons.set(b, false);
                }
                p
            })
            .collect();
        // Combinaciones activas que estan completas ahora mismo.
        let held_combos: Vec<Buttons> = triggers
            .iter()
            .enumerate()
            .filter(|(i, _)| active[*i])
            .filter_map(|(i, t)| combo_set(t).filter(|s| pads[i].buttons.contains_all(*s)))
            .collect();

        let gestures = self.touch.update(pad, now_ms);
        self.motion.update(pad, now_ms);
        let mut out = Vec::new();
        for (i, t) in triggers.iter().enumerate() {
            let st = &mut self.states[i];
            let cond = match t {
                TriggerKind::Motion { gesture } => self.motion.active(*gesture),
                _ => condition(t, &pads[i], st.held),
            };
            let rising = cond && !st.held;
            let falling = !cond && st.held;
            st.held = cond;
            if !active[i] {
                // Si se desactiva mientras estaba sostenido (p. ej. se solto la capa), termina.
                if st.fired {
                    out.push(TrigEvent::End(i));
                }
                st.fired = false;
                st.press_at = None;
                st.last_tap_at = None;
                st.seq_pos = 0;
                continue;
            }
            match t {
                TriggerKind::Combo { .. } => {
                    if rising {
                        let me = combo_set(t).unwrap();
                        // Gana la combinacion mas grande: "L1+X" tapa a "X".
                        let covered = held_combos
                            .iter()
                            .any(|o| o.0 != me.0 && o.contains_all(me));
                        if !covered {
                            st.fired = true;
                            out.push(TrigEvent::Fire(i));
                        }
                    }
                }
                TriggerKind::Hold { ms, .. } => {
                    if rising {
                        st.press_at = Some(now_ms);
                    }
                    if cond && !st.fired {
                        if let Some(t0) = st.press_at {
                            if now_ms.saturating_sub(t0) >= *ms as u64 {
                                st.fired = true;
                                out.push(TrigEvent::Fire(i));
                            }
                        }
                    }
                    if !cond {
                        st.press_at = None;
                    }
                }
                TriggerKind::DoubleTap { max_gap_ms, .. } => {
                    if rising {
                        match st.last_tap_at {
                            Some(t0) if now_ms.saturating_sub(t0) <= *max_gap_ms as u64 => {
                                st.last_tap_at = None;
                                st.fired = true;
                                out.push(TrigEvent::Fire(i));
                            }
                            _ => st.last_tap_at = Some(now_ms),
                        }
                    }
                }
                TriggerKind::Release { .. } => {
                    if falling {
                        out.push(TrigEvent::Fire(i));
                    }
                    continue;
                }
                TriggerKind::Tap { max_ms, .. } => {
                    if rising {
                        st.press_at = Some(now_ms);
                    }
                    if falling {
                        if let Some(t0) = st.press_at.take() {
                            if now_ms.saturating_sub(t0) < *max_ms as u64 {
                                out.push(TrigEvent::Fire(i));
                            }
                        }
                    }
                    continue;
                }
                TriggerKind::Touch { gesture } => {
                    if gestures.contains(gesture) {
                        out.push(TrigEvent::Fire(i));
                    }
                    continue;
                }
                TriggerKind::Sequence {
                    buttons,
                    max_gap_ms,
                } => {
                    if buttons.is_empty() {
                        continue;
                    }
                    if st.seq_pos > 0 && now_ms.saturating_sub(st.seq_at) > *max_gap_ms as u64 {
                        st.seq_pos = 0;
                    }
                    let newly = Buttons(pads[i].buttons.0 & !self.prev.0);
                    for b in newly.iter() {
                        if buttons.get(st.seq_pos) == Some(&b) {
                            st.seq_pos += 1;
                        } else if buttons[0] == b {
                            st.seq_pos = 1;
                        } else {
                            st.seq_pos = 0;
                            continue;
                        }
                        st.seq_at = now_ms;
                        if st.seq_pos == buttons.len() {
                            st.seq_pos = 0;
                            out.push(TrigEvent::Fire(i));
                        }
                    }
                    continue;
                }
                TriggerKind::Stick { .. }
                | TriggerKind::Trigger { .. }
                | TriggerKind::Motion { .. } => {
                    if rising {
                        st.fired = true;
                        out.push(TrigEvent::Fire(i));
                    }
                }
            }
            if falling && st.fired {
                st.fired = false;
                out.push(TrigEvent::End(i));
            }
        }
        self.prev = pad.buttons;
        out
    }
}

// ---------------------------------------------------------------------------
// Ejecucion de pasos
// ---------------------------------------------------------------------------

/// Destino de las acciones (SendInput real o uno de prueba).
pub trait Sink {
    fn key(&mut self, k: Key, down: bool);
    fn mouse_button(&mut self, b: MouseButton, down: bool);
    fn mouse_move(&mut self, dx: i32, dy: i32);
    fn wheel(&mut self, delta: i32);
    fn text(&mut self, c: char);
    /// Estado actual del mando (para "Esperar condicion").
    fn pad(&mut self) -> PadState {
        PadState::default()
    }
    /// Color de un pixel de la pantalla (para "Esperar condicion").
    fn pixel(&mut self, _x: i32, _y: i32) -> Option<[u8; 3]> {
        None
    }
    /// Pide cambiar el perfil del juego del script.
    fn profile(&mut self, _target: &ProfileTarget) {}
}

/// Recibe los pedidos de cambio de perfil de una ejecucion (los atiende el motor).
pub type ProfileHook = Arc<dyn Fn(&ProfileTarget) + Send + Sync>;

/// De donde sale el estado del mando mientras corre una ejecucion.
pub type PadSource = Arc<dyn Fn() -> PadState + Send + Sync>;

/// Cada cuanto se revisa una condicion de espera.
const WAIT_POLL_MS: u64 = 10;

/// Si la condicion de espera ya se cumple.
fn wait_met<S: Sink>(sink: &mut S, c: &WaitCond) -> bool {
    match c {
        WaitCond::ButtonUp(b) => !sink.pad().buttons.has(*b),
        WaitCond::ButtonDown(b) => sink.pad().buttons.has(*b),
        WaitCond::Pixel {
            x,
            y,
            rgb,
            tolerance,
            appear,
        } => match sink.pixel(*x, *y) {
            Some(p) => WaitCond::color_close(p, *rgb, *tolerance) == *appear,
            None => false,
        },
    }
}

pub struct RealSink;

impl Sink for RealSink {
    fn key(&mut self, k: Key, down: bool) {
        output::key(k, down)
    }
    fn mouse_button(&mut self, b: MouseButton, down: bool) {
        output::mouse_button(b, down)
    }
    fn mouse_move(&mut self, dx: i32, dy: i32) {
        output::mouse_move(dx, dy)
    }
    fn wheel(&mut self, delta: i32) {
        output::wheel(delta)
    }
    fn text(&mut self, c: char) {
        output::unicode_char(c)
    }
}

/// Banderas de control de una ejecucion.
#[derive(Clone, Default)]
pub struct RunFlags {
    /// Corta ya mismo (suelta todo lo presionado).
    pub cancel: Arc<AtomicBool>,
    /// Termina al final de la vuelta actual del bucle.
    pub stop_loop: Arc<AtomicBool>,
    pub done: Arc<AtomicBool>,
}

/// Generador pseudoaleatorio chico (xorshift) para la variacion de tiempos.
pub struct Rng(u64);

impl Rng {
    pub fn seeded() -> Self {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9);
        Rng(t | 1)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Espera con variacion: `base` +/- hasta `jitter` (nunca negativa).
    pub fn jittered(&mut self, base: u32, jitter: u32) -> u64 {
        if jitter == 0 {
            return base as u64;
        }
        let span = 2 * jitter as u64 + 1;
        let off = (self.next() % span) as i64 - jitter as i64;
        (base as i64 + off).max(0) as u64
    }
}

/// Duracion aproximada de una vuelta, contando los pasos "Repetir".
pub fn steps_duration(steps: &[Step]) -> u64 {
    // Tiempo que aporta cada paso (un "Repetir" suma las vueltas extra de su bloque).
    let mut each: Vec<u64> = Vec::with_capacity(steps.len());
    for (i, s) in steps.iter().enumerate() {
        let extra = match &s.action {
            Action::KeyTap { hold_ms, .. } | Action::MouseClick { hold_ms, .. } => *hold_ms as u64,
            Action::Text { text, interval_ms } => {
                text.chars().count().saturating_sub(1) as u64 * *interval_ms as u64
            }
            Action::Repeat { steps: n, times } => {
                let block: u64 = each[i.saturating_sub(*n as usize)..i].iter().sum();
                block.saturating_mul(times.saturating_sub(1) as u64)
            }
            _ => 0,
        };
        each.push(s.delay_ms as u64 + extra);
    }
    each.iter().sum()
}

// ---------------------------------------------------------------------------
// Linea de tiempo del editor
// ---------------------------------------------------------------------------

/// Una barra de la linea de tiempo: algo presionado (o un instante) en una fila.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeBar {
    pub row: usize,
    pub start: u64,
    pub dur: u64,
    /// Paso que la genera (indice en la lista).
    pub step: usize,
}

#[derive(Debug, Default, PartialEq)]
pub struct Timeline {
    /// Nombre de cada fila (tecla, boton del raton, "Texto"...), en orden de aparicion.
    pub rows: Vec<String>,
    pub bars: Vec<TimeBar>,
    pub total: u64,
}

/// Tope de barras y de pasos recorridos (los "Repetir" grandes no cuelgan la interfaz).
const TIMELINE_MAX_BARS: usize = 400;
const TIMELINE_MAX_STEPS: usize = 5000;

/// Arma la linea de tiempo de una pasada de los pasos (sin variacion aleatoria).
/// Las esperas de condicion se muestran como un instante: no se sabe cuanto duran.
pub fn timeline(steps: &[Step]) -> Timeline {
    let mut tl = Timeline::default();
    let row_of = |tl: &mut Timeline, name: String| -> usize {
        match tl.rows.iter().position(|r| *r == name) {
            Some(i) => i,
            None => {
                tl.rows.push(name);
                tl.rows.len() - 1
            }
        }
    };
    // Teclas o botones abajo: fila -> (inicio, paso).
    let mut open: HashMap<usize, (u64, usize)> = HashMap::new();
    let mut repeats: HashMap<usize, u32> = HashMap::new();
    let mut t: u64 = 0;
    let mut i = 0;
    let mut walked = 0;
    while i < steps.len() && walked < TIMELINE_MAX_STEPS && tl.bars.len() < TIMELINE_MAX_BARS {
        walked += 1;
        let s = &steps[i];
        t += s.delay_ms as u64;
        let bar = |tl: &mut Timeline, row: usize, start: u64, dur: u64| {
            tl.bars.push(TimeBar {
                row,
                start,
                dur,
                step: i,
            });
        };
        match &s.action {
            Action::KeyTap { key, hold_ms } => {
                let r = row_of(&mut tl, key.name().to_string());
                bar(&mut tl, r, t, *hold_ms as u64);
                t += *hold_ms as u64;
            }
            Action::MouseClick { button, hold_ms } => {
                let r = row_of(&mut tl, button.label().to_string());
                bar(&mut tl, r, t, *hold_ms as u64);
                t += *hold_ms as u64;
            }
            Action::KeyDown { key } => {
                let r = row_of(&mut tl, key.name().to_string());
                open.entry(r).or_insert((t, i));
            }
            Action::MouseDown { button } => {
                let r = row_of(&mut tl, button.label().to_string());
                open.entry(r).or_insert((t, i));
            }
            Action::KeyUp { key } => {
                let r = row_of(&mut tl, key.name().to_string());
                if let Some((start, from)) = open.remove(&r) {
                    tl.bars.push(TimeBar {
                        row: r,
                        start,
                        dur: t - start,
                        step: from,
                    });
                }
            }
            Action::MouseUp { button } => {
                let r = row_of(&mut tl, button.label().to_string());
                if let Some((start, from)) = open.remove(&r) {
                    tl.bars.push(TimeBar {
                        row: r,
                        start,
                        dur: t - start,
                        step: from,
                    });
                }
            }
            Action::Text { text, interval_ms } => {
                let dur = text.chars().count().saturating_sub(1) as u64 * *interval_ms as u64;
                let r = row_of(&mut tl, "Texto".into());
                bar(&mut tl, r, t, dur);
                t += dur;
            }
            Action::MouseMove { .. } | Action::Wheel { .. } => {
                let r = row_of(&mut tl, "Raton".into());
                bar(&mut tl, r, t, 0);
            }
            Action::WaitUntil { .. } => {
                let r = row_of(&mut tl, "Condicion".into());
                bar(&mut tl, r, t, 0);
            }
            Action::Repeat { steps: n, times } => {
                let left = repeats.entry(i).or_insert(times.saturating_sub(1));
                let back = (*n as usize).min(i);
                if *left > 0 && back > 0 {
                    *left -= 1;
                    repeats.retain(|k, _| *k >= i || *k < i - back);
                    i -= back;
                    continue;
                }
                repeats.remove(&i);
            }
            Action::Profile { .. } => {
                let r = row_of(&mut tl, "Perfil".into());
                bar(&mut tl, r, t, 0);
            }
            Action::Wait | Action::CycleOption => {}
        }
        i += 1;
    }
    // Lo que quedo apretado se suelta al final (como hace la ejecucion real).
    let mut left: Vec<_> = open.into_iter().collect();
    left.sort();
    for (row, (start, step)) in left {
        tl.bars.push(TimeBar {
            row,
            start,
            dur: t - start,
            step,
        });
    }
    tl.total = tl
        .bars
        .iter()
        .map(|b| b.start + b.dur)
        .max()
        .unwrap_or(0)
        .max(t);
    tl
}

/// Ejecuta los pasos (una vez o en bucle) y al final suelta todo lo que haya quedado presionado.
pub fn run_steps<S: Sink>(sink: &mut S, steps: &[Step], looped: bool, flags: &RunFlags) {
    let cancel = &*flags.cancel;
    let mut keys: Vec<Key> = Vec::new();
    let mut buttons: Vec<MouseButton> = Vec::new();
    let mut rng = Rng::seeded();
    let total = steps_duration(steps);
    'outer: loop {
        // Vueltas que le quedan a cada paso "Repetir" (por indice).
        let mut repeats: HashMap<usize, u32> = HashMap::new();
        let mut i = 0;
        while i < steps.len() {
            let step = &steps[i];
            let wait = rng.jittered(step.delay_ms, step.jitter_ms);
            if !output::precise_sleep(Duration::from_millis(wait), cancel) {
                break 'outer;
            }
            match &step.action {
                Action::KeyTap { key, hold_ms } => {
                    sink.key(*key, true);
                    keys.push(*key);
                    if !output::precise_sleep(Duration::from_millis(*hold_ms as u64), cancel) {
                        break 'outer;
                    }
                    sink.key(*key, false);
                    keys.retain(|k| k != key);
                }
                Action::KeyDown { key } => {
                    sink.key(*key, true);
                    if !keys.contains(key) {
                        keys.push(*key);
                    }
                }
                Action::KeyUp { key } => {
                    sink.key(*key, false);
                    keys.retain(|k| k != key);
                }
                Action::MouseClick { button, hold_ms } => {
                    sink.mouse_button(*button, true);
                    buttons.push(*button);
                    if !output::precise_sleep(Duration::from_millis(*hold_ms as u64), cancel) {
                        break 'outer;
                    }
                    sink.mouse_button(*button, false);
                    buttons.retain(|b| b != button);
                }
                Action::MouseDown { button } => {
                    sink.mouse_button(*button, true);
                    if !buttons.contains(button) {
                        buttons.push(*button);
                    }
                }
                Action::MouseUp { button } => {
                    sink.mouse_button(*button, false);
                    buttons.retain(|b| b != button);
                }
                Action::MouseMove { dx, dy } => sink.mouse_move(*dx, *dy),
                Action::Wheel { delta } => sink.wheel(*delta),
                Action::Wait => {}
                Action::Text { text, interval_ms } => {
                    for (n, c) in text.chars().enumerate() {
                        if n > 0
                            && !output::precise_sleep(
                                Duration::from_millis(*interval_ms as u64),
                                cancel,
                            )
                        {
                            break 'outer;
                        }
                        sink.text(c);
                    }
                }
                Action::Repeat { steps: n, times } => {
                    let left = repeats.entry(i).or_insert(times.saturating_sub(1));
                    let back = (*n as usize).min(i);
                    if *left > 0 && back > 0 {
                        *left -= 1;
                        // Las repeticiones de adentro vuelven a empezar en cada vuelta.
                        repeats.retain(|k, _| *k >= i || *k < i - back);
                        i -= back;
                        continue;
                    }
                    repeats.remove(&i);
                }
                Action::WaitUntil {
                    cond,
                    timeout_ms,
                    stop_on_timeout,
                } => {
                    let t0 = Instant::now();
                    let limit = Duration::from_millis(*timeout_ms as u64);
                    let met = loop {
                        if wait_met(sink, cond) {
                            break true;
                        }
                        if *timeout_ms > 0 && t0.elapsed() >= limit {
                            break false;
                        }
                        if !output::precise_sleep(Duration::from_millis(WAIT_POLL_MS), cancel) {
                            break 'outer;
                        }
                    };
                    if !met && *stop_on_timeout {
                        break 'outer;
                    }
                }
                Action::CycleOption => {}
                Action::Profile { target } => sink.profile(target),
            }
            i += 1;
        }
        if !looped || cancel.load(Ordering::Relaxed) || flags.stop_loop.load(Ordering::Relaxed) {
            break;
        }
        if total == 0 {
            // Evita un bucle a maxima velocidad con una secuencia sin esperas.
            if !output::precise_sleep(Duration::from_millis(10), cancel) {
                break;
            }
        }
    }
    for k in keys.into_iter().rev() {
        sink.key(k, false);
    }
    for b in buttons.into_iter().rev() {
        sink.mouse_button(b, false);
    }
    flags.done.store(true, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// Registro de ejecuciones y modo simulacion
// ---------------------------------------------------------------------------

/// Cuantas lineas guarda el registro.
pub const LOG_CAP: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct LogLine {
    /// Hora local "HH:MM:SS.mmm".
    pub time: String,
    pub script: String,
    pub text: String,
}

/// Hora local con milisegundos.
pub fn local_time() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

/// Agrega una linea al registro compartido (descarta las mas viejas).
pub fn push_log(status: &Mutex<EngineStatus>, script: &str, text: String) {
    if let Ok(mut st) = status.lock() {
        if st.log.len() >= LOG_CAP {
            st.log.pop_front();
        }
        st.log.push_back(LogLine {
            time: local_time(),
            script: script.to_string(),
            text,
        });
        st.log_seq += 1;
    }
}

/// Como se ejecuta una secuencia: nombre para el registro y si se simula.
#[derive(Clone)]
pub struct RunCtx {
    pub name: String,
    pub status: Option<Arc<Mutex<EngineStatus>>>,
    /// No manda nada al sistema: solo lo anota en el registro.
    pub simulate: bool,
    /// Estado del mando en vivo (para "Esperar condicion").
    pub pad: Option<PadSource>,
    /// A donde van los pedidos de "Cambiar perfil".
    pub profile: Option<ProfileHook>,
}

/// Envuelve un destino real (o ninguno, en simulacion) y anota cada accion.
pub struct LogSink<S: Sink> {
    inner: Option<S>,
    ctx: RunCtx,
    t0: Instant,
}

impl<S: Sink> LogSink<S> {
    pub fn new(inner: Option<S>, ctx: RunCtx) -> Self {
        LogSink {
            inner,
            ctx,
            t0: Instant::now(),
        }
    }

    fn log(&self, text: impl Into<String>) {
        if let Some(st) = &self.ctx.status {
            let ms = self.t0.elapsed().as_millis();
            push_log(st, &self.ctx.name, format!("+{ms} ms  {}", text.into()));
        }
    }
}

fn arrow(down: bool) -> &'static str {
    if down {
        "abajo"
    } else {
        "arriba"
    }
}

impl<S: Sink> Sink for LogSink<S> {
    fn key(&mut self, k: Key, down: bool) {
        if let Some(s) = &mut self.inner {
            s.key(k, down);
        }
        self.log(format!("Tecla {} {}", k.name(), arrow(down)));
    }
    fn mouse_button(&mut self, b: MouseButton, down: bool) {
        if let Some(s) = &mut self.inner {
            s.mouse_button(b, down);
        }
        self.log(format!("{} {}", b.label(), arrow(down)));
    }
    fn mouse_move(&mut self, dx: i32, dy: i32) {
        if let Some(s) = &mut self.inner {
            s.mouse_move(dx, dy);
        }
        self.log(format!("Mover raton {dx}, {dy}"));
    }
    fn wheel(&mut self, delta: i32) {
        if let Some(s) = &mut self.inner {
            s.wheel(delta);
        }
        self.log(format!("Rueda {delta}"));
    }
    fn text(&mut self, c: char) {
        if let Some(s) = &mut self.inner {
            s.text(c);
        }
        self.log(format!("Escribe '{c}'"));
    }
    fn pad(&mut self) -> PadState {
        self.ctx.pad.as_ref().map(|f| f()).unwrap_or_default()
    }
    fn pixel(&mut self, x: i32, y: i32) -> Option<[u8; 3]> {
        // Leer la pantalla no envia nada, asi que vale tambien en simulacion.
        output::pixel(x, y)
    }
    fn profile(&mut self, target: &ProfileTarget) {
        if let Some(h) = &self.ctx.profile {
            h(target);
        }
        let what = match target {
            ProfileTarget::Next => "siguiente".to_string(),
            ProfileTarget::Prev => "anterior".to_string(),
            ProfileTarget::Named(n) => format!("\"{n}\""),
        };
        self.log(format!("Cambia al perfil {what}"));
    }
}

/// Lanza una ejecucion en un hilo nuevo (SendInput real, salvo en simulacion).
pub fn spawn_run(steps: Vec<Step>, looped: bool, ctx: RunCtx) -> RunFlags {
    let flags = RunFlags::default();
    let f = flags.clone();
    std::thread::spawn(move || {
        let status = ctx.status.clone();
        let name = ctx.name.clone();
        let simulate = ctx.simulate;
        if let Some(st) = &status {
            let tag = if simulate { " (simulado)" } else { "" };
            push_log(st, &name, format!("Inicio{tag}"));
        }
        let t0 = Instant::now();
        let mut sink = LogSink::new((!simulate).then_some(RealSink), ctx);
        run_steps(&mut sink, &steps, looped, &f);
        if let Some(st) = &status {
            let how = if f.cancel.load(Ordering::Relaxed) {
                "Cortado"
            } else {
                "Fin"
            };
            push_log(
                st,
                &name,
                format!("{how} ({} ms)", t0.elapsed().as_millis()),
            );
        }
    });
    flags
}

// ---------------------------------------------------------------------------
// Parada de emergencia
// ---------------------------------------------------------------------------

/// Cuanto hay que mantener PS para cortar todas las macros.
pub const ESTOP_MS: u64 = 1000;

/// Detecta "mantener PS un segundo" (una vez por pulsacion).
#[derive(Default)]
pub struct EstopDetector {
    since: Option<u64>,
    done: bool,
}

impl EstopDetector {
    /// Devuelve `true` en el instante en que se cumple el tiempo.
    pub fn update(&mut self, pressed: bool, now_ms: u64) -> bool {
        if !pressed {
            self.since = None;
            self.done = false;
            return false;
        }
        let t0 = *self.since.get_or_insert(now_ms);
        if !self.done && now_ms.saturating_sub(t0) >= ESTOP_MS {
            self.done = true;
            return true;
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Hilo del motor
// ---------------------------------------------------------------------------

/// Opciones del motor que se cambian desde Ajustes.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineSettings {
    /// Mantener PS un segundo corta todo.
    pub estop: bool,
    /// No manda teclas: solo las anota en el registro.
    pub simulate: bool,
    /// Usos de la luz y la vibracion del mando.
    pub feedback: FeedbackSettings,
    /// Aviso en pantalla.
    pub overlay: OverlayConfig,
    /// Zonas muertas que se aplican al mando antes de todo lo demas.
    pub deadzones: crate::pad::Deadzones,
}

/// Que evento produjo un aviso en pantalla.
#[derive(Clone, Copy)]
enum NoticeKind {
    Fire,
    Loop,
    Profile,
}

/// Muestra un aviso en pantalla si esta encendido para ese tipo de evento.
fn notice(o: &OverlayConfig, kind: NoticeKind, text: String) {
    let wanted = match kind {
        NoticeKind::Fire => o.on_fire,
        NoticeKind::Loop => o.on_loop,
        NoticeKind::Profile => o.on_profile,
    };
    if o.enabled && wanted {
        crate::overlay::show(text, o.corner);
    }
}

impl Default for EngineSettings {
    fn default() -> Self {
        EngineSettings {
            estop: true,
            simulate: false,
            feedback: FeedbackSettings::default(),
            overlay: OverlayConfig::default(),
            deadzones: crate::pad::Deadzones::default(),
        }
    }
}

/// Script listo para el motor, con los datos de su juego.
#[derive(Clone, Debug)]
pub struct EngineScript {
    /// Identificador estable: "<juego>/<archivo>".
    pub key: String,
    pub script: Script,
    pub game: String,
    pub game_mode: GameMode,
    pub game_exe: String,
}

/// Capa activa de cada juego: el primer boton de capa de sus scripts que esta apretado.
fn active_layers<'a>(
    scripts: &'a [EngineScript],
    alive: &[bool],
    pad: &PadState,
) -> HashMap<&'a str, Button> {
    let mut out: HashMap<&str, Button> = HashMap::new();
    for (s, _) in scripts.iter().zip(alive).filter(|(_, a)| **a) {
        if let Some(b) = s.script.layer.filter(|b| pad.buttons.has(*b)) {
            out.entry(s.game.as_str())
                .and_modify(|cur| {
                    if (b as u32) < (*cur as u32) {
                        *cur = b;
                    }
                })
                .or_insert(b);
        }
    }
    out
}

/// Un script se dispara solo si su capa coincide con la capa activa de su juego.
/// Si el script funciona con el perfil activo de su juego.
fn profile_matches(s: &EngineScript, games: &[GameInfo], active: &HashMap<String, usize>) -> bool {
    let Some(p) = &s.script.profile else {
        return true;
    };
    let Some(g) = games.iter().find(|g| g.name == s.game) else {
        return true;
    };
    if g.profiles.is_empty() {
        return true;
    }
    let i = active.get(&s.game).copied().unwrap_or(0);
    g.profiles.get(i) == Some(p)
}

/// Aplica un cambio de perfil. Devuelve el nombre del perfil nuevo si cambio.
fn switch_profile(
    games: &[GameInfo],
    active: &mut HashMap<String, usize>,
    game: &str,
    target: &ProfileTarget,
) -> Option<String> {
    let g = games.iter().find(|g| g.name == game)?;
    let cur = active
        .get(game)
        .copied()
        .unwrap_or(0)
        .min(g.profiles.len().saturating_sub(1));
    let next = target.resolve(&g.profiles, cur)?;
    active.insert(game.to_string(), next);
    (next != cur).then(|| g.profiles[next].clone())
}

fn layer_matches(s: &EngineScript, layers: &HashMap<&str, Button>) -> bool {
    s.script.layer == layers.get(s.game.as_str()).copied()
}

pub enum EngineMsg {
    Pad(PadState),
    Scripts(Vec<EngineScript>),
    Foreground(String),
    Enabled(bool),
    /// Pausa los disparos (por ejemplo mientras se graba el mando).
    Paused(bool),
    Settings(EngineSettings),
    /// Datos de cada juego: stick como raton y color de la barra de luz.
    Games(Vec<GameInfo>),
    StopAll,
    /// Aplica estos gatillos adaptativos unos segundos, este o no activo el juego.
    TestTriggers(AdaptiveTriggers),
    /// La app se cierra: devuelve los gatillos a la normalidad.
    Shutdown,
    /// Elige el perfil activo de un juego (desde la interfaz).
    SetProfile(String, usize),
}

/// Configuracion de stick como raton de un juego, con lo necesario para saber si esta activo.
#[derive(Clone, Debug)]
pub struct GameInfo {
    pub name: String,
    /// Perfiles del juego (vacio = sin perfiles).
    pub profiles: Vec<String>,
    pub game_mode: GameMode,
    pub game_exe: String,
    pub cfg: StickMouse,
    pub gyro: GyroMouse,
    pub light: Option<[u8; 3]>,
    pub light_mode: LightMode,
    pub adaptive: AdaptiveTriggers,
}

/// Variacion (unidades crudas) por debajo de la cual el mando se considera quieto.
const GYRO_STILL: i32 = 40;
/// Tiempo quieto para tomar ese valor como el cero del giroscopio.
const GYRO_STILL_MS: u64 = 1000;
/// Giros mas lentos que esto (grados/s) no mueven el raton.
const GYRO_DEADZONE_DPS: f32 = 0.4;

/// Correccion de deriva: con el mando quieto un segundo, ese valor pasa a ser el cero.
#[derive(Debug, Default)]
struct GyroCalib {
    bias: [f32; 3],
    window_start: Option<u64>,
    reference: [i16; 3],
    sum: [f64; 3],
    n: u32,
}

impl GyroCalib {
    /// Devuelve la velocidad de giro corregida (unidades crudas).
    fn update(&mut self, g: [i16; 3], now_ms: u64) -> [f32; 3] {
        let moved = (0..3).any(|i| (g[i] as i32 - self.reference[i] as i32).abs() > GYRO_STILL);
        if moved || self.window_start.is_none() {
            self.window_start = Some(now_ms);
            self.reference = g;
            self.sum = [0.0; 3];
            self.n = 0;
        }
        for (s, v) in self.sum.iter_mut().zip(g) {
            *s += v as f64;
        }
        self.n += 1;
        if now_ms.saturating_sub(self.window_start.unwrap_or(now_ms)) >= GYRO_STILL_MS {
            for (b, s) in self.bias.iter_mut().zip(self.sum) {
                *b = (s / self.n as f64) as f32;
            }
        }
        [0, 1, 2].map(|i| g[i] as f32 - self.bias[i])
    }
}

/// Si el giroscopio debe mover el raton ahora.
fn gyro_engaged(g: &GyroMouse, pad: &PadState) -> bool {
    match g.activation {
        GyroActivation::Always => true,
        GyroActivation::Touching => pad.touch[0].is_some(),
        GyroActivation::Hold(b) => pad.buttons.has(b),
    }
}

/// Velocidad del raton (pixeles/s) para una velocidad de giro corregida.
fn gyro_velocity(rate: [f32; 3], g: &GyroMouse) -> (f32, f32) {
    let dps = |v: f32| {
        let d = v / GYRO_PER_DPS;
        if d.abs() < GYRO_DEADZONE_DPS {
            0.0
        } else {
            d
        }
    };
    // Guinada (girar a los costados) mueve en X; cabeceo (subir o bajar el frente) en Y.
    let vx = -dps(rate[1]) * g.speed;
    let vy = -dps(rate[0]) * g.speed;
    (vx, if g.invert_y { -vy } else { vy })
}

/// Mueve el raton con la parte entera acumulada y guarda el resto.
fn flush_mouse(acc: &mut (f32, f32), simulate: bool) {
    let (dx, dy) = (acc.0.trunc() as i32, acc.1.trunc() as i32);
    if dx != 0 || dy != 0 {
        acc.0 -= dx as f32;
        acc.1 -= dy as f32;
        if !simulate {
            output::mouse_move(dx, dy);
        }
    }
}

fn game_is_active(mode: GameMode, exe: &str, enabled: bool, paused: bool, fg_exe: &str) -> bool {
    enabled
        && !paused
        && match mode {
            GameMode::Always => true,
            GameMode::Off => false,
            GameMode::Foreground => {
                !exe.trim().is_empty() && exe.trim().eq_ignore_ascii_case(fg_exe)
            }
        }
}

/// Velocidad del cursor (px/s) para una posicion del stick (x, y en -1..1, y hacia arriba).
pub fn stick_velocity(x: f32, y: f32, cfg: &StickMouse) -> (f32, f32) {
    let mag = (x * x + y * y).sqrt();
    let dz = cfg.deadzone.clamp(0.0, 0.95);
    if mag <= dz || mag == 0.0 {
        return (0.0, 0.0);
    }
    let norm = ((mag.min(1.0) - dz) / (1.0 - dz)).clamp(0.0, 1.0);
    let speed = cfg.speed.max(0.0) * norm.powf(cfg.curve.max(0.5));
    // En pantalla la Y crece hacia abajo.
    (x / mag * speed, -y / mag * speed)
}

/// Estado visible para la interfaz.
#[derive(Default)]
pub struct EngineStatus {
    pub running: HashSet<String>,
    /// Cuantas veces se uso la parada de emergencia (la UI avisa cuando cambia).
    pub estops: u64,
    /// Ultimas acciones ejecutadas (las mas nuevas al final).
    pub log: VecDeque<LogLine>,
    /// Aumenta con cada linea nueva del registro.
    pub log_seq: u64,
    /// Ultimos disparos (numero de disparo, clave del script), para que la UI los ilumine.
    pub fired: VecDeque<(u64, String)>,
    pub fire_seq: u64,
    /// Ultimo choque: varios scripts disparados por el mismo movimiento del mando.
    pub clash: Option<(u64, Vec<String>)>,
    /// Perfil activo de cada juego que tiene perfiles (juego -> indice).
    pub profiles: HashMap<String, usize>,
}

/// Cuantos disparos recientes se guardan para la UI.
const FIRED_CAP: usize = 32;

/// Anota los scripts disparados en una misma lectura del mando (y si chocaron).
fn record_fired(status: &Arc<Mutex<EngineStatus>>, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    let Ok(mut st) = status.lock() else { return };
    for k in keys {
        st.fire_seq += 1;
        let seq = st.fire_seq;
        st.fired.push_back((seq, k.clone()));
        while st.fired.len() > FIRED_CAP {
            st.fired.pop_front();
        }
    }
    let mut distinct: Vec<String> = Vec::new();
    for k in keys {
        if !distinct.contains(k) {
            distinct.push(k.clone());
        }
    }
    if distinct.len() >= 2 {
        let seq = st.fire_seq;
        st.clash = Some((seq, distinct));
    }
}

pub fn script_is_active(s: &EngineScript, enabled: bool, paused: bool, fg_exe: &str) -> bool {
    enabled
        && !paused
        && s.script.enabled
        && match s.game_mode {
            GameMode::Always => true,
            GameMode::Off => false,
            GameMode::Foreground => {
                !s.game_exe.trim().is_empty() && s.game_exe.trim().eq_ignore_ascii_case(fg_exe)
            }
        }
}

pub fn spawn(
    rx: Receiver<EngineMsg>,
    status: Arc<Mutex<EngineStatus>>,
    enabled: bool,
    out: Sender<OutputState>,
) {
    std::thread::Builder::new()
        .name("motor".into())
        .spawn(move || engine_loop(rx, status, enabled, out))
        .expect("no se pudo crear el hilo del motor");
}

/// Color de la barra: el del juego activo al frente, si no el de uno "siempre activo".
fn game_light(games: &[GameInfo], enabled: bool, paused: bool, fg: &str) -> ([u8; 3], LightMode) {
    let active = |g: &&GameInfo| game_is_active(g.game_mode, &g.game_exe, enabled, paused, fg);
    games
        .iter()
        .filter(active)
        .filter(|g| g.light.is_some() || !g.light_mode.is_static())
        .max_by_key(|g| g.game_mode == GameMode::Foreground)
        .map(|g| (g.light.unwrap_or(DEFAULT_LIGHT), g.light_mode))
        .unwrap_or((DEFAULT_LIGHT, LightMode::Static))
}

/// Cuanto dura la prueba de gatillos desde el editor.
const TEST_TRIGGERS_MS: u64 = 5000;

/// Gatillos adaptativos del juego activo (el que esta al frente gana).
fn game_adaptive(
    games: &[GameInfo],
    enabled: bool,
    paused: bool,
    fg: &str,
) -> Option<AdaptiveTriggers> {
    let active = |g: &&GameInfo| game_is_active(g.game_mode, &g.game_exe, enabled, paused, fg);
    games
        .iter()
        .filter(active)
        .filter(|g| !g.adaptive.is_off())
        .max_by_key(|g| g.game_mode == GameMode::Foreground)
        .map(|g| g.adaptive)
}

fn engine_loop(
    rx: Receiver<EngineMsg>,
    status: Arc<Mutex<EngineStatus>>,
    mut enabled: bool,
    out: Sender<OutputState>,
) {
    output::init_timer();
    let start = Instant::now();
    let mut scripts: Vec<EngineScript> = Vec::new();
    let mut eval = Evaluator::default();
    let mut pad = PadState::default();
    let mut fg = String::new();
    let mut paused = false;
    let mut settings = EngineSettings::default();
    let mut estop = EstopDetector::default();
    let mut runs: HashMap<String, RunFlags> = HashMap::new();
    let mut mice: Vec<GameInfo> = Vec::new();
    let mut last_mouse = Instant::now();
    let mut acc = (0.0f32, 0.0f32);
    let mut feedback = Feedback::default();
    let mut last_out: Option<OutputState> = None;
    let mut test_triggers: Option<(AdaptiveTriggers, u64)> = None;
    let mut calib = GyroCalib::default();
    let mut cycles: HashMap<String, usize> = HashMap::new();
    let mut profiles: HashMap<String, usize> = HashMap::new();
    let profile_reqs: Arc<Mutex<Vec<(String, ProfileTarget)>>> = Arc::new(Mutex::new(Vec::new()));
    let live_pad = Arc::new(Mutex::new(PadState::default()));
    let pad_source: PadSource = {
        let live = live_pad.clone();
        Arc::new(move || live.lock().map(|p| *p).unwrap_or_default())
    };
    let mut gyro_rate = [0.0f32; 3];
    let mut gyro_acc = (0.0f32, 0.0f32);

    loop {
        let msg = rx.recv_timeout(Duration::from_millis(5));
        match msg {
            Ok(EngineMsg::Pad(raw)) => {
                // Disparadores, capas y raton ven el mando con las zonas muertas aplicadas.
                let p = settings.deadzones.apply(&raw);
                pad = p;
                if let Ok(mut l) = live_pad.lock() {
                    *l = p;
                }
                gyro_rate = calib.update(p.gyro, start.elapsed().as_millis() as u64);
            }
            Ok(EngineMsg::Scripts(s)) => {
                scripts = s;
                let t: Vec<&TriggerKind> = scripts.iter().map(|s| &s.script.trigger).collect();
                eval.reset(&t, &pad);
            }
            Ok(EngineMsg::Foreground(exe)) => fg = exe,
            Ok(EngineMsg::Enabled(e)) => enabled = e,
            Ok(EngineMsg::Paused(p)) => paused = p,
            Ok(EngineMsg::Settings(s)) => settings = s,
            Ok(EngineMsg::Games(m)) => {
                mice = m;
                // Si un juego perdio perfiles, su indice vuelve a uno valido.
                for g in &mice {
                    if let Some(i) = profiles.get_mut(&g.name) {
                        if *i >= g.profiles.len() {
                            *i = 0;
                        }
                    }
                }
            }
            Ok(EngineMsg::SetProfile(game, i)) => {
                if let Ok(mut q) = profile_reqs.lock() {
                    let name = mice
                        .iter()
                        .find(|g| g.name == game)
                        .and_then(|g| g.profiles.get(i).cloned());
                    if let Some(n) = name {
                        q.push((game, ProfileTarget::Named(n)));
                    }
                }
            }
            Ok(EngineMsg::StopAll) => {
                for r in runs.values() {
                    r.cancel.store(true, Ordering::Relaxed);
                }
            }
            Ok(EngineMsg::TestTriggers(t)) => {
                let now = start.elapsed().as_millis() as u64;
                test_triggers = Some((t, now + TEST_TRIGGERS_MS));
            }
            Ok(EngineMsg::Shutdown) => {
                for r in runs.values() {
                    r.cancel.store(true, Ordering::Relaxed);
                }
                let off = crate::pad::effect_off();
                let _ = out.send(OutputState {
                    triggers: Some([off, off]),
                    rumble: Some((0, 0)),
                    ..Default::default()
                });
                break;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        let now_ms = start.elapsed().as_millis() as u64;
        if estop.update(settings.estop && pad.buttons.has(Button::Ps), now_ms) {
            for r in runs.values() {
                r.cancel.store(true, Ordering::Relaxed);
            }
            if let Ok(mut st) = status.lock() {
                st.estops += 1;
            }
            push_log(&status, "Mando", "Parada de emergencia".into());
            feedback.pulse(now_ms, 2);
            notice(
                &settings.overlay,
                NoticeKind::Loop,
                "Parada de emergencia".into(),
            );
        }

        // Stick como raton: el primer juego activo que lo tenga encendido.
        let dt = last_mouse.elapsed().as_secs_f32().min(0.05);
        last_mouse = Instant::now();
        let mouse_cfg = mice
            .iter()
            .find(|m| {
                m.cfg.enabled && game_is_active(m.game_mode, &m.game_exe, enabled, paused, &fg)
            })
            .map(|m| m.cfg);
        match mouse_cfg {
            Some(cfg) => {
                let (x, y) = pad.stick(cfg.stick);
                let (vx, vy) = stick_velocity(x, y, &cfg);
                acc.0 += vx * dt;
                acc.1 += vy * dt;
                flush_mouse(&mut acc, settings.simulate);
            }
            None => acc = (0.0, 0.0),
        }

        // Giroscopio como raton: el primer juego activo que lo tenga encendido.
        let gyro_cfg = mice
            .iter()
            .find(|m| {
                m.gyro.enabled && game_is_active(m.game_mode, &m.game_exe, enabled, paused, &fg)
            })
            .map(|m| m.gyro)
            .filter(|g| gyro_engaged(g, &pad));
        match gyro_cfg {
            Some(g) => {
                let (vx, vy) = gyro_velocity(gyro_rate, &g);
                gyro_acc.0 += vx * dt;
                gyro_acc.1 += vy * dt;
                flush_mouse(&mut gyro_acc, settings.simulate);
            }
            None => gyro_acc = (0.0, 0.0),
        }

        // Cambios de perfil pedidos por los scripts o por la interfaz.
        let reqs: Vec<(String, ProfileTarget)> = profile_reqs
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        for (game, target) in reqs {
            if let Some(name) = switch_profile(&mice, &mut profiles, &game, &target) {
                feedback.pulse(now_ms, 1);
                push_log(&status, &game, format!("Perfil: {name}"));
                notice(
                    &settings.overlay,
                    NoticeKind::Profile,
                    format!("{game}: perfil {name}"),
                );
            }
        }
        if let Ok(mut st) = status.lock() {
            if st.profiles != profiles {
                st.profiles = profiles.clone();
            }
        }

        let alive: Vec<bool> = scripts
            .iter()
            .map(|s| {
                script_is_active(s, enabled, paused, &fg) && profile_matches(s, &mice, &profiles)
            })
            .collect();
        let layers = active_layers(&scripts, &alive, &pad);
        let active: Vec<bool> = scripts
            .iter()
            .zip(&alive)
            .map(|(s, a)| *a && layer_matches(s, &layers))
            .collect();

        // Corta lo que ya no deberia correr (script borrado, desactivado o juego fuera de foco).
        for (key, r) in runs.iter() {
            let still = scripts.iter().zip(&alive).any(|(s, a)| *a && &s.key == key);
            if !still {
                r.cancel.store(true, Ordering::Relaxed);
            }
        }

        let triggers: Vec<&TriggerKind> = scripts.iter().map(|s| &s.script.trigger).collect();
        let script_layers: Vec<Option<Button>> = scripts.iter().map(|s| s.script.layer).collect();
        let mut fired_now: Vec<String> = Vec::new();
        for ev in eval.update_layered(&triggers, &script_layers, &active, &pad, now_ms) {
            if let TrigEvent::Fire(i) = ev {
                fired_now.push(scripts[i].key.clone());
            }
            match ev {
                TrigEvent::Fire(i) => match on_fire(
                    &scripts[i],
                    &mut FireCtx {
                        runs: &mut runs,
                        cycles: &mut cycles,
                        status: &status,
                        settings: &settings,
                        pad: &pad_source,
                        profile_reqs: &profile_reqs,
                    },
                ) {
                    Fired::Started => {
                        feedback.flash(now_ms);
                        notice(
                            &settings.overlay,
                            NoticeKind::Fire,
                            scripts[i].script.name.clone(),
                        );
                    }
                    Fired::LoopOn => {
                        feedback.flash(now_ms);
                        feedback.pulse(now_ms, 1);
                        notice(
                            &settings.overlay,
                            NoticeKind::Loop,
                            format!("Bucle encendido: {}", scripts[i].script.name),
                        );
                    }
                    Fired::LoopOff => {
                        feedback.pulse(now_ms, 2);
                        notice(
                            &settings.overlay,
                            NoticeKind::Loop,
                            format!("Bucle apagado: {}", scripts[i].script.name),
                        );
                    }
                    Fired::Ignored => {}
                },
                TrigEvent::End(i) => on_end(&scripts[i], &runs),
            }
        }
        record_fired(&status, &fired_now);

        runs.retain(|_, r| !r.done.load(Ordering::Relaxed));
        if let Ok(mut st) = status.lock() {
            st.running = runs.keys().cloned().collect();
        }

        // Luz y vibracion del mando.
        let (color, mode) = game_light(&mice, enabled, paused, &fg);
        let base = light_color(mode, color, now_ms, pad.battery, pad.l2, pad.r2);
        test_triggers = test_triggers.filter(|(_, until)| now_ms < *until);
        let adaptive = match test_triggers {
            Some((t, _)) => Some(t),
            None => game_adaptive(&mice, enabled, paused, &fg),
        };
        let o = feedback.output(
            now_ms,
            base,
            !enabled,
            pad.battery,
            adaptive,
            &settings.feedback,
        );
        if last_out != Some(o) {
            let _ = out.send(o);
            last_out = Some(o);
        }
    }
}

/// Que paso al disparar un script (para la luz y la vibracion).
#[derive(Debug, PartialEq, Eq)]
enum Fired {
    Started,
    LoopOn,
    LoopOff,
    Ignored,
}

fn effective_mode(s: &Script) -> RunMode {
    match (&s.trigger, s.run_mode) {
        // Soltar, toque corto y gestos no tienen "mantener": se ejecutan una vez.
        (
            TriggerKind::Release { .. }
            | TriggerKind::Tap { .. }
            | TriggerKind::Touch { .. }
            | TriggerKind::Sequence { .. }
            | TriggerKind::Motion {
                gesture: MotionGesture::Shake,
            },
            RunMode::RepeatWhileHeld,
        ) => RunMode::Once,
        (_, m) => m,
    }
}

/// Lo que necesita `on_fire` ademas del script.
struct FireCtx<'a> {
    runs: &'a mut HashMap<String, RunFlags>,
    /// Proxima opcion de cada script en modo Ciclo.
    cycles: &'a mut HashMap<String, usize>,
    status: &'a Arc<Mutex<EngineStatus>>,
    settings: &'a EngineSettings,
    pad: &'a PadSource,
    profile_reqs: &'a Arc<Mutex<Vec<(String, ProfileTarget)>>>,
}

fn on_fire(s: &EngineScript, cx: &mut FireCtx) -> Fired {
    let runs = &mut *cx.runs;
    let status = cx.status;
    let settings = cx.settings;
    let mode = effective_mode(&s.script);
    if let Some(r) = runs.get(&s.key) {
        if !r.done.load(Ordering::Relaxed) {
            if mode == RunMode::Toggle {
                r.cancel.store(true, Ordering::Relaxed);
                return Fired::LoopOff;
            }
            return Fired::Ignored;
        }
    }
    let (steps, name) = if mode == RunMode::Cycle {
        let opts = cycle_options(&s.script.steps);
        if opts.is_empty() {
            return Fired::Ignored;
        }
        let next = cx.cycles.entry(s.key.clone()).or_insert(0);
        let i = *next % opts.len();
        *next = (i + 1) % opts.len();
        (
            opts[i].clone(),
            format!("{} (opcion {})", s.script.name, i + 1),
        )
    } else {
        (s.script.steps.clone(), s.script.name.clone())
    };
    let looped = matches!(mode, RunMode::RepeatWhileHeld | RunMode::Toggle);
    let ctx = RunCtx {
        name,
        status: Some(status.clone()),
        simulate: settings.simulate,
        pad: Some(cx.pad.clone()),
        profile: Some({
            let q = cx.profile_reqs.clone();
            let game = s.game.clone();
            Arc::new(move |t: &ProfileTarget| {
                if let Ok(mut q) = q.lock() {
                    q.push((game.clone(), t.clone()));
                }
            })
        }),
    };
    runs.insert(s.key.clone(), spawn_run(steps, looped, ctx));
    if mode == RunMode::Toggle {
        Fired::LoopOn
    } else {
        Fired::Started
    }
}

fn on_end(s: &EngineScript, runs: &HashMap<String, RunFlags>) {
    let Some(r) = runs.get(&s.key) else { return };
    if s.script.cancel_on_release {
        r.cancel.store(true, Ordering::Relaxed);
    } else if effective_mode(&s.script) == RunMode::RepeatWhileHeld {
        r.stop_loop.store(true, Ordering::Relaxed);
    }
}

/// Envia la lista de scripts al motor.
pub fn send_scripts(tx: &Sender<EngineMsg>, lib: &crate::script::Library) {
    let list = lib
        .games
        .iter()
        .flat_map(|g| {
            g.scripts.iter().map(move |s| EngineScript {
                key: format!("{}/{}", g.name, s.file),
                script: s.clone(),
                game: g.name.clone(),
                game_mode: g.config.mode,
                game_exe: g.config.exe.clone(),
            })
        })
        .collect();
    let _ = tx.send(EngineMsg::Scripts(list));
    let mice = lib
        .games
        .iter()
        .map(|g| GameInfo {
            name: g.name.clone(),
            profiles: g.config.profiles.clone(),
            game_mode: g.config.mode,
            game_exe: g.config.exe.clone(),
            cfg: g.config.stick_mouse,
            gyro: g.config.gyro_mouse,
            light: g.config.light,
            light_mode: g.config.light_mode,
            adaptive: g.config.adaptive,
        })
        .collect();
    let _ = tx.send(EngineMsg::Games(mice));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{Button, Dir8, Stick, Trigger};

    fn pad(buttons: &[Button]) -> PadState {
        PadState {
            buttons: Buttons::from_list(buttons),
            ..Default::default()
        }
    }

    fn combo(b: &[Button]) -> TriggerKind {
        TriggerKind::Combo {
            buttons: b.to_vec(),
        }
    }

    fn finger(x: u16, y: u16) -> PadState {
        PadState {
            touch: [Some((x, y)), None],
            ..Default::default()
        }
    }

    #[test]
    fn tap_and_hold_on_same_button() {
        let t = [
            TriggerKind::Tap {
                button: Button::Square,
                max_ms: 250,
            },
            TriggerKind::Hold {
                button: Button::Square,
                ms: 400,
            },
        ];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let a = [true, true];
        let sq = pad(&[Button::Square]);
        let mut e = Evaluator::default();
        e.update(&tr, &a, &pad(&[]), 0);
        // Toque corto: solo el toque.
        assert!(e.update(&tr, &a, &sq, 10).is_empty());
        assert_eq!(e.update(&tr, &a, &pad(&[]), 150), vec![TrigEvent::Fire(0)]);
        // Mantener: dispara el "mantener" y al soltar no hay toque.
        assert!(e.update(&tr, &a, &sq, 1000).is_empty());
        assert_eq!(e.update(&tr, &a, &sq, 1400), vec![TrigEvent::Fire(1)]);
        assert_eq!(e.update(&tr, &a, &pad(&[]), 1500), vec![TrigEvent::End(1)]);
        // Toque demasiado largo (sin llegar al mantener): nada.
        e.update(&tr, &a, &sq, 2000);
        assert!(e.update(&tr, &a, &pad(&[]), 2300).is_empty());
    }

    #[test]
    fn touchpad_gestures() {
        let t = [
            TriggerKind::Touch {
                gesture: TouchGesture::SwipeUp,
            },
            TriggerKind::Touch {
                gesture: TouchGesture::TapRight,
            },
            TriggerKind::Touch {
                gesture: TouchGesture::ClickLeft,
            },
        ];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let a = [true, true, true];
        let mut e = Evaluator::default();
        e.update(&tr, &a, &pad(&[]), 0);
        // Deslizar hacia arriba.
        e.update(&tr, &a, &finger(900, 900), 10);
        e.update(&tr, &a, &finger(920, 600), 60);
        e.update(&tr, &a, &finger(930, 300), 110);
        assert_eq!(e.update(&tr, &a, &pad(&[]), 130), vec![TrigEvent::Fire(0)]);
        // Toque rapido a la derecha.
        e.update(&tr, &a, &finger(1500, 500), 500);
        assert_eq!(e.update(&tr, &a, &pad(&[]), 600), vec![TrigEvent::Fire(1)]);
        // Toque lento: no es un toque.
        e.update(&tr, &a, &finger(1500, 500), 1000);
        assert!(e.update(&tr, &a, &pad(&[]), 1400).is_empty());
        // Clic a la izquierda: dispara el clic y no el toque al levantar el dedo.
        e.update(&tr, &a, &finger(300, 500), 2000);
        let mut clicked = finger(300, 500);
        clicked.buttons = Buttons::from_list(&[Button::Touchpad]);
        assert_eq!(e.update(&tr, &a, &clicked, 2030), vec![TrigEvent::Fire(2)]);
        e.update(&tr, &a, &finger(300, 500), 2060);
        assert!(e.update(&tr, &a, &pad(&[]), 2100).is_empty());
    }

    #[test]
    fn combo_fires_once_and_ends() {
        let t = [combo(&[Button::L1, Button::Cross])];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let mut e = Evaluator::default();
        assert!(e.update(&tr, &[true], &pad(&[]), 0).is_empty());
        assert!(e.update(&tr, &[true], &pad(&[Button::L1]), 10).is_empty());
        assert_eq!(
            e.update(&tr, &[true], &pad(&[Button::L1, Button::Cross]), 20),
            vec![TrigEvent::Fire(0)]
        );
        assert!(e
            .update(&tr, &[true], &pad(&[Button::L1, Button::Cross]), 30)
            .is_empty());
        assert_eq!(
            e.update(&tr, &[true], &pad(&[Button::L1]), 40),
            vec![TrigEvent::End(0)]
        );
    }

    #[test]
    fn bigger_combo_wins() {
        let t = [combo(&[Button::Cross]), combo(&[Button::L1, Button::Cross])];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let mut e = Evaluator::default();
        e.update(&tr, &[true, true], &pad(&[]), 0);
        e.update(&tr, &[true, true], &pad(&[Button::L1]), 5);
        assert_eq!(
            e.update(&tr, &[true, true], &pad(&[Button::L1, Button::Cross]), 10),
            vec![TrigEvent::Fire(1)]
        );
        // Solo X: dispara el script corto.
        let mut e = Evaluator::default();
        e.update(&tr, &[true, true], &pad(&[]), 0);
        assert_eq!(
            e.update(&tr, &[true, true], &pad(&[Button::Cross]), 10),
            vec![TrigEvent::Fire(0)]
        );
        // Si el grande esta inactivo, el chico se dispara igual.
        let mut e = Evaluator::default();
        e.update(&tr, &[true, false], &pad(&[Button::L1]), 0);
        assert_eq!(
            e.update(&tr, &[true, false], &pad(&[Button::L1, Button::Cross]), 10),
            vec![TrigEvent::Fire(0)]
        );
    }

    #[test]
    fn inactive_does_not_fire() {
        let t = [combo(&[Button::Cross])];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let mut e = Evaluator::default();
        e.update(&tr, &[false], &pad(&[]), 0);
        assert!(e
            .update(&tr, &[false], &pad(&[Button::Cross]), 10)
            .is_empty());
    }

    #[test]
    fn already_held_on_reset_does_not_fire() {
        let t = [combo(&[Button::Cross])];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let mut e = Evaluator::default();
        e.reset(&tr, &pad(&[Button::Cross]));
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Cross]), 10)
            .is_empty());
    }

    #[test]
    fn hold_fires_after_time() {
        let t = [TriggerKind::Hold {
            button: Button::Circle,
            ms: 500,
        }];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let mut e = Evaluator::default();
        e.update(&tr, &[true], &pad(&[]), 0);
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Circle]), 100)
            .is_empty());
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Circle]), 599)
            .is_empty());
        assert_eq!(
            e.update(&tr, &[true], &pad(&[Button::Circle]), 600),
            vec![TrigEvent::Fire(0)]
        );
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Circle]), 900)
            .is_empty());
        assert_eq!(
            e.update(&tr, &[true], &pad(&[]), 950),
            vec![TrigEvent::End(0)]
        );
        // Toque corto: nada.
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Circle]), 1000)
            .is_empty());
        assert!(e.update(&tr, &[true], &pad(&[]), 1100).is_empty());
    }

    #[test]
    fn double_tap() {
        let t = [TriggerKind::DoubleTap {
            button: Button::Square,
            max_gap_ms: 300,
        }];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let mut e = Evaluator::default();
        e.update(&tr, &[true], &pad(&[]), 0);
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Square]), 10)
            .is_empty());
        assert!(e.update(&tr, &[true], &pad(&[]), 80).is_empty());
        assert_eq!(
            e.update(&tr, &[true], &pad(&[Button::Square]), 200),
            vec![TrigEvent::Fire(0)]
        );
        assert_eq!(
            e.update(&tr, &[true], &pad(&[]), 250),
            vec![TrigEvent::End(0)]
        );
        // Toques muy separados: no.
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Square]), 1000)
            .is_empty());
        assert!(e.update(&tr, &[true], &pad(&[]), 1050).is_empty());
        assert!(e
            .update(&tr, &[true], &pad(&[Button::Square]), 1500)
            .is_empty());
    }

    #[test]
    fn release_fires_on_falling_edge() {
        let t = [TriggerKind::Release { button: Button::R1 }];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let mut e = Evaluator::default();
        e.update(&tr, &[true], &pad(&[]), 0);
        assert!(e.update(&tr, &[true], &pad(&[Button::R1]), 10).is_empty());
        assert_eq!(
            e.update(&tr, &[true], &pad(&[]), 20),
            vec![TrigEvent::Fire(0)]
        );
    }

    #[test]
    fn stick_and_trigger() {
        let t = [
            TriggerKind::Stick {
                stick: Stick::Right,
                dir: Dir8::Up,
                min_mag: 0.6,
            },
            TriggerKind::Trigger {
                trigger: Trigger::R2,
                threshold: 200,
            },
        ];
        let tr: Vec<&TriggerKind> = t.iter().collect();
        let a = [true, true];
        let mut e = Evaluator::default();
        let mut p = PadState::default();
        e.update(&tr, &a, &p, 0);
        p.ry = 100; // poco inclinado
        assert!(e.update(&tr, &a, &p, 5).is_empty());
        p.ry = 0;
        assert_eq!(e.update(&tr, &a, &p, 10), vec![TrigEvent::Fire(0)]);
        p.ry = 128;
        assert_eq!(e.update(&tr, &a, &p, 20), vec![TrigEvent::End(0)]);
        p.r2 = 210;
        assert_eq!(e.update(&tr, &a, &p, 30), vec![TrigEvent::Fire(1)]);
        p.r2 = 195; // dentro de la histeresis
        assert!(e.update(&tr, &a, &p, 40).is_empty());
        p.r2 = 100;
        assert_eq!(e.update(&tr, &a, &p, 50), vec![TrigEvent::End(1)]);
    }

    #[derive(Default)]
    struct Rec(Vec<String>);
    impl Sink for Rec {
        fn key(&mut self, k: Key, down: bool) {
            self.0
                .push(format!("{}{}", k.name(), if down { "v" } else { "^" }));
        }
        fn mouse_button(&mut self, b: MouseButton, down: bool) {
            self.0
                .push(format!("{:?}{}", b, if down { "v" } else { "^" }));
        }
        fn mouse_move(&mut self, dx: i32, dy: i32) {
            self.0.push(format!("move{dx},{dy}"));
        }
        fn wheel(&mut self, d: i32) {
            self.0.push(format!("wheel{d}"));
        }
        fn text(&mut self, c: char) {
            self.0.push(format!("'{c}'"));
        }
    }

    fn tap(k: u16) -> Step {
        step(
            0,
            Action::KeyTap {
                key: Key(k),
                hold_ms: 0,
            },
        )
    }

    fn run(steps: &[Step]) -> Vec<String> {
        let mut rec = Rec::default();
        run_steps(&mut rec, steps, false, &RunFlags::default());
        rec.0
    }

    #[test]
    fn writes_text() {
        let steps = vec![step(
            0,
            Action::Text {
                text: "hé!".into(),
                interval_ms: 0,
            },
        )];
        assert_eq!(run(&steps), vec!["'h'", "'é'", "'!'"]);
    }

    #[test]
    fn repeat_block() {
        // A, B, repetir los 2 anteriores 3 veces en total, C
        let steps = vec![
            tap(0x41),
            tap(0x42),
            step(0, Action::Repeat { steps: 2, times: 3 }),
            tap(0x43),
        ];
        let downs: Vec<String> = run(&steps)
            .into_iter()
            .filter(|e| e.ends_with('v'))
            .collect();
        assert_eq!(downs, vec!["Av", "Bv", "Av", "Bv", "Av", "Bv", "Cv"]);
    }

    #[test]
    fn nested_repeat_restarts() {
        // A, repetir A 2 veces, B, repetir los 3 anteriores 2 veces -> (A A B) x2
        let steps = vec![
            tap(0x41),
            step(0, Action::Repeat { steps: 1, times: 2 }),
            tap(0x42),
            step(0, Action::Repeat { steps: 3, times: 2 }),
        ];
        let downs: Vec<String> = run(&steps)
            .into_iter()
            .filter(|e| e.ends_with('v'))
            .collect();
        assert_eq!(downs, vec!["Av", "Av", "Bv", "Av", "Av", "Bv"]);
    }

    #[test]
    fn stick_mouse_curve() {
        let cfg = StickMouse {
            enabled: true,
            speed: 1000.0,
            deadzone: 0.1,
            curve: 2.0,
            ..Default::default()
        };
        assert_eq!(stick_velocity(0.05, 0.05, &cfg), (0.0, 0.0));
        let (vx, vy) = stick_velocity(1.0, 0.0, &cfg);
        assert!((vx - 1000.0).abs() < 0.01 && vy.abs() < 0.01);
        // Arriba en el stick = arriba en pantalla (y negativa).
        let (_, vy) = stick_velocity(0.0, 1.0, &cfg);
        assert!(vy < -999.0);
        // A media inclinacion la curva cuadratica da menos de la mitad.
        let (vx, _) = stick_velocity(0.55, 0.0, &cfg);
        assert!(vx > 200.0 && vx < 300.0, "{vx}");
    }

    #[test]
    fn duration_counts_repeats() {
        let steps = vec![
            step(10, Action::Wait),
            step(10, Action::Wait),
            step(0, Action::Repeat { steps: 2, times: 3 }),
            step(5, Action::Wait),
        ];
        assert_eq!(steps_duration(&steps), 10 + 10 + 2 * 20 + 5);
    }

    #[test]
    fn jitter_stays_in_range() {
        let mut r = Rng::seeded();
        let mut seen_low = false;
        let mut seen_high = false;
        for _ in 0..2000 {
            let v = r.jittered(100, 20);
            assert!((80..=120).contains(&v), "{v}");
            seen_low |= v < 90;
            seen_high |= v > 110;
        }
        assert!(seen_low && seen_high);
        assert_eq!(r.jittered(5, 0), 5);
        assert!(r.jittered(3, 50) <= 53);
    }

    fn step(delay_ms: u32, action: Action) -> Step {
        Step {
            delay_ms,
            jitter_ms: 0,
            action,
        }
    }

    #[test]
    fn runs_steps_in_order() {
        let steps = vec![
            step(
                0,
                Action::KeyTap {
                    key: Key(0x41),
                    hold_ms: 5,
                },
            ),
            step(5, Action::KeyDown { key: Key(0xA0) }),
            step(
                0,
                Action::MouseClick {
                    button: MouseButton::Left,
                    hold_ms: 1,
                },
            ),
            step(0, Action::KeyUp { key: Key(0xA0) }),
            step(0, Action::MouseMove { dx: 3, dy: -2 }),
            step(0, Action::Wheel { delta: 120 }),
        ];
        let mut rec = Rec::default();
        let flags = RunFlags::default();
        let t = Instant::now();
        run_steps(&mut rec, &steps, false, &flags);
        assert!(t.elapsed() >= Duration::from_millis(10));
        assert_eq!(
            rec.0,
            vec![
                "Av",
                "A^",
                "ShiftIzqv",
                "Leftv",
                "Left^",
                "ShiftIzq^",
                "move3,-2",
                "wheel120"
            ]
        );
        assert!(flags.done.load(Ordering::Relaxed));
    }

    #[test]
    fn cancel_releases_held_keys() {
        let steps = vec![
            step(0, Action::KeyDown { key: Key(0x57) }),
            step(
                0,
                Action::MouseDown {
                    button: MouseButton::Right,
                },
            ),
            step(10_000, Action::KeyUp { key: Key(0x57) }),
        ];
        let flags = RunFlags::default();
        let f = flags.clone();
        let h = std::thread::spawn(move || {
            let mut rec = Rec::default();
            run_steps(&mut rec, &steps, false, &f);
            rec.0
        });
        std::thread::sleep(Duration::from_millis(30));
        flags.cancel.store(true, Ordering::Relaxed);
        let log = h.join().unwrap();
        assert_eq!(log, vec!["Wv", "Rightv", "W^", "Right^"]);
    }

    #[test]
    fn loop_stops_gracefully() {
        let steps = vec![step(
            5,
            Action::KeyTap {
                key: Key(0x31),
                hold_ms: 1,
            },
        )];
        let flags = RunFlags::default();
        let f = flags.clone();
        let h = std::thread::spawn(move || {
            let mut rec = Rec::default();
            run_steps(&mut rec, &steps, true, &f);
            rec.0
        });
        std::thread::sleep(Duration::from_millis(40));
        flags.stop_loop.store(true, Ordering::Relaxed);
        let log = h.join().unwrap();
        assert!(log.len() >= 4 && log.len() % 2 == 0, "{log:?}");
    }

    #[test]
    fn simulated_run_only_logs() {
        let status = Arc::new(Mutex::new(EngineStatus::default()));
        let ctx = RunCtx {
            name: "prueba".into(),
            status: Some(status.clone()),
            simulate: true,
            pad: None,
            profile: None,
        };
        let mut sink: LogSink<Rec> = LogSink::new(None, ctx);
        let steps = vec![step(
            0,
            Action::KeyTap {
                key: Key(0x41),
                hold_ms: 1,
            },
        )];
        run_steps(&mut sink, &steps, false, &RunFlags::default());
        let st = status.lock().unwrap();
        let texts: Vec<&str> = st.log.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts.len(), 2);
        assert!(texts[0].ends_with("Tecla A abajo"), "{texts:?}");
        assert!(texts[1].ends_with("Tecla A arriba"), "{texts:?}");
        assert_eq!(st.log_seq, 2);
    }

    #[test]
    fn log_keeps_last_lines() {
        let status = Mutex::new(EngineStatus::default());
        for i in 0..(LOG_CAP + 5) {
            push_log(&status, "s", format!("{i}"));
        }
        let st = status.lock().unwrap();
        assert_eq!(st.log.len(), LOG_CAP);
        assert_eq!(st.log.front().unwrap().text, "5");
    }

    #[test]
    fn estop_after_one_second_once() {
        let mut e = EstopDetector::default();
        assert!(!e.update(true, 0));
        assert!(!e.update(true, 999));
        assert!(e.update(true, 1000));
        assert!(!e.update(true, 3000));
        assert!(!e.update(false, 3010));
        // Toque corto: nada.
        assert!(!e.update(true, 4000));
        assert!(!e.update(false, 4300));
        assert!(!e.update(true, 5000));
        assert!(e.update(true, 6000));
    }

    #[test]
    fn activity_by_game_mode() {
        let mut s = EngineScript {
            key: "g/s".into(),
            game: "g".into(),
            script: Script {
                enabled: true,
                ..Default::default()
            },
            game_mode: GameMode::Foreground,
            game_exe: "GTA5.exe".into(),
        };
        assert!(script_is_active(&s, true, false, "gta5.exe"));
        assert!(!script_is_active(&s, true, false, "notepad.exe"));
        assert!(!script_is_active(&s, false, false, "gta5.exe"));
        assert!(!script_is_active(&s, true, true, "gta5.exe"));
        s.game_mode = GameMode::Always;
        assert!(script_is_active(&s, true, false, "notepad.exe"));
        s.game_mode = GameMode::Off;
        assert!(!script_is_active(&s, true, false, "gta5.exe"));
        s.game_mode = GameMode::Always;
        s.script.enabled = false;
        assert!(!script_is_active(&s, true, false, "x"));
    }

    fn layered(name: &str, layer: Option<Button>, trigger: TriggerKind) -> EngineScript {
        EngineScript {
            key: format!("g/{name}"),
            script: Script {
                name: name.into(),
                enabled: true,
                layer,
                trigger,
                ..Default::default()
            },
            game: "g".into(),
            game_mode: GameMode::Always,
            game_exe: String::new(),
        }
    }

    #[test]
    fn layers_switch_which_scripts_fire() {
        let scripts = vec![
            layered("x", None, combo(&[Button::Cross])),
            layered("mute+x", Some(Button::Mute), combo(&[Button::Cross])),
        ];
        let alive = [true, true];
        let tr: Vec<&TriggerKind> = scripts.iter().map(|s| &s.script.trigger).collect();
        let ly: Vec<Option<Button>> = scripts.iter().map(|s| s.script.layer).collect();
        let mut e = Evaluator::default();
        let step = |e: &mut Evaluator, b: &[Button], t: u64| {
            let p = pad(b);
            let layers = active_layers(&scripts, &alive, &p);
            let act: Vec<bool> = scripts.iter().map(|s| layer_matches(s, &layers)).collect();
            e.update_layered(&tr, &ly, &act, &p, t)
        };
        step(&mut e, &[], 0);
        // Sin capa: X dispara el script comun.
        assert_eq!(step(&mut e, &[Button::Cross], 10), vec![TrigEvent::Fire(0)]);
        assert_eq!(step(&mut e, &[], 20), vec![TrigEvent::End(0)]);
        // Con Mute mantenido: X dispara el de la capa (sin tener Mute en el combo).
        assert!(step(&mut e, &[Button::Mute], 30).is_empty());
        assert_eq!(
            step(&mut e, &[Button::Mute, Button::Cross], 40),
            vec![TrigEvent::Fire(1)]
        );
        // Soltar la capa con X apretado termina el de la capa.
        assert_eq!(step(&mut e, &[Button::Cross], 50), vec![TrigEvent::End(1)]);
    }

    fn tilted(ax: i16, ay: i16, az: i16) -> PadState {
        PadState {
            accel: [ax, ay, az],
            ..Default::default()
        }
    }

    #[test]
    fn motion_tilt_and_shake() {
        let tr = [
            TriggerKind::Motion {
                gesture: MotionGesture::TiltRight,
            },
            TriggerKind::Motion {
                gesture: MotionGesture::Shake,
            },
        ];
        let tr: Vec<&TriggerKind> = tr.iter().collect();
        let a = [true, true];
        let mut e = Evaluator::default();
        // Quieto y plano: nada.
        assert!(e.update(&tr, &a, &tilted(0, 8192, 0), 0).is_empty());
        assert!(e.update(&tr, &a, &tilted(0, 8192, 0), 500).is_empty());
        // Inclinado 45 grados a la derecha: cuenta recien a los 200 ms.
        assert!(e.update(&tr, &a, &tilted(-5793, 5793, 0), 1000).is_empty());
        assert!(e.update(&tr, &a, &tilted(-5793, 5793, 0), 1100).is_empty());
        assert_eq!(
            e.update(&tr, &a, &tilted(-5793, 5793, 0), 1250),
            vec![TrigEvent::Fire(0)]
        );
        // Volver a plano lo termina.
        assert_eq!(
            e.update(&tr, &a, &tilted(0, 8192, 0), 1300),
            vec![TrigEvent::End(0)]
        );
        // Sacudida: un pico de 3 g dispara una vez y no se repite enseguida.
        assert_eq!(
            e.update(&tr, &a, &tilted(24000, 8192, 0), 2000),
            vec![TrigEvent::Fire(1)]
        );
        assert_eq!(
            e.update(&tr, &a, &tilted(0, 8192, 0), 2010),
            vec![TrigEvent::End(1)]
        );
        assert!(e.update(&tr, &a, &tilted(24000, 8192, 0), 2100).is_empty());
        // Sin acelerometro (reporte basico) no hay inclinacion.
        assert!(e.update(&tr, &a, &tilted(0, 0, 0), 3000).is_empty());
    }

    #[test]
    fn gyro_drift_is_removed_when_still() {
        let mut c = GyroCalib::default();
        // Mando quieto con una deriva de 20 unidades en la guinada.
        let mut out = [0.0; 3];
        for t in (0..=1200).step_by(10) {
            out = c.update([3, 20, -4], t);
        }
        assert!(out.iter().all(|v| v.abs() < 0.01), "{out:?}");
        // Un giro real se ve sin la deriva.
        let r = c.update([3, 520, -4], 1210);
        assert!((r[1] - 500.0).abs() < 0.01);
        let g = GyroMouse {
            enabled: true,
            speed: 10.0,
            ..Default::default()
        };
        let (vx, vy) = gyro_velocity(r, &g);
        // 500 / 16.384 = 30.5 grados/s hacia la izquierda -> 305 px/s a la izquierda.
        assert!((vx + 305.2).abs() < 0.5, "{vx}");
        assert_eq!(vy, 0.0);
    }

    #[test]
    fn button_sequence_in_order_and_in_time() {
        let tr = [TriggerKind::Sequence {
            buttons: vec![Button::Down, Button::Right, Button::Square],
            max_gap_ms: 300,
        }];
        let tr: Vec<&TriggerKind> = tr.iter().collect();
        let a = [true];
        let mut e = Evaluator::default();
        let press = |e: &mut Evaluator, b: Button, t: u64| {
            let fired = e.update(&tr, &a, &pad(&[b]), t);
            assert!(e.update(&tr, &a, &pad(&[]), t + 50).is_empty());
            fired
        };
        e.update(&tr, &a, &pad(&[]), 0);
        // En orden y a tiempo: dispara con el ultimo.
        assert!(press(&mut e, Button::Down, 100).is_empty());
        assert!(press(&mut e, Button::Right, 300).is_empty());
        assert_eq!(press(&mut e, Button::Square, 500), vec![TrigEvent::Fire(0)]);
        // Desordenada: no.
        assert!(press(&mut e, Button::Right, 1000).is_empty());
        assert!(press(&mut e, Button::Down, 1200).is_empty());
        assert!(press(&mut e, Button::Square, 1400).is_empty());
        // Un boton de mas en el medio la corta.
        assert!(press(&mut e, Button::Down, 2000).is_empty());
        assert!(press(&mut e, Button::Cross, 2100).is_empty());
        assert!(press(&mut e, Button::Right, 2200).is_empty());
        assert!(press(&mut e, Button::Square, 2300).is_empty());
        // Muy lenta: no.
        assert!(press(&mut e, Button::Down, 3000).is_empty());
        assert!(press(&mut e, Button::Right, 3500).is_empty());
        assert!(press(&mut e, Button::Square, 3700).is_empty());
        // Empezar de nuevo a mitad de camino vale.
        assert!(press(&mut e, Button::Down, 5000).is_empty());
        assert!(press(&mut e, Button::Down, 5200).is_empty());
        assert!(press(&mut e, Button::Right, 5400).is_empty());
        assert_eq!(
            press(&mut e, Button::Square, 5600),
            vec![TrigEvent::Fire(0)]
        );
    }

    /// Destino de prueba con mando y pantalla falsos que cambian con el tiempo.
    struct WaitSink {
        log: Vec<String>,
        t0: Instant,
        /// A partir de este momento (ms) el boton Cruz queda suelto y el pixel cambia.
        change_at: u64,
    }

    impl Sink for WaitSink {
        fn key(&mut self, k: Key, down: bool) {
            if down {
                self.log.push(k.name().to_string());
            }
        }
        fn mouse_button(&mut self, _: MouseButton, _: bool) {}
        fn mouse_move(&mut self, _: i32, _: i32) {}
        fn wheel(&mut self, _: i32) {}
        fn text(&mut self, _: char) {}
        fn pad(&mut self) -> PadState {
            let early = (self.t0.elapsed().as_millis() as u64) < self.change_at;
            pad(if early { &[Button::Cross] } else { &[] })
        }
        fn pixel(&mut self, _: i32, _: i32) -> Option<[u8; 3]> {
            let early = (self.t0.elapsed().as_millis() as u64) < self.change_at;
            Some(if early { [10, 10, 10] } else { [250, 0, 0] })
        }
    }

    fn wait_sink(change_at: u64) -> WaitSink {
        WaitSink {
            log: Vec::new(),
            t0: Instant::now(),
            change_at,
        }
    }

    #[test]
    fn waits_until_button_released_and_color_appears() {
        let steps = vec![
            step(
                0,
                Action::WaitUntil {
                    cond: WaitCond::ButtonUp(Button::Cross),
                    timeout_ms: 2000,
                    stop_on_timeout: true,
                },
            ),
            tap(0x41),
            step(
                0,
                Action::WaitUntil {
                    cond: WaitCond::Pixel {
                        x: 5,
                        y: 5,
                        rgb: [255, 0, 0],
                        tolerance: 10,
                        appear: true,
                    },
                    timeout_ms: 2000,
                    stop_on_timeout: true,
                },
            ),
            tap(0x42),
        ];
        let mut sink = wait_sink(80);
        let t = Instant::now();
        run_steps(&mut sink, &steps, false, &RunFlags::default());
        assert_eq!(sink.log, vec!["A", "B"]);
        assert!(t.elapsed() >= Duration::from_millis(75));
    }

    #[test]
    fn wait_timeout_continues_or_stops() {
        let wait = |stop| {
            step(
                0,
                Action::WaitUntil {
                    cond: WaitCond::ButtonDown(Button::Circle),
                    timeout_ms: 30,
                    stop_on_timeout: stop,
                },
            )
        };
        let mut sink = wait_sink(0);
        run_steps(
            &mut sink,
            &[wait(false), tap(0x41)],
            false,
            &RunFlags::default(),
        );
        assert_eq!(sink.log, vec!["A"]);
        let mut sink = wait_sink(0);
        run_steps(
            &mut sink,
            &[wait(true), tap(0x41)],
            false,
            &RunFlags::default(),
        );
        assert!(sink.log.is_empty());
    }

    #[test]
    fn cycle_runs_next_option_each_time() {
        let steps = vec![
            tap(0x31),
            step(0, Action::CycleOption),
            tap(0x32),
            tap(0x33),
            step(0, Action::CycleOption),
            step(0, Action::CycleOption),
            tap(0x34),
        ];
        let opts = cycle_options(&steps);
        assert_eq!(opts.len(), 3);
        assert_eq!(opts[1].len(), 2);

        let s = EngineScript {
            key: "g/ciclo".into(),
            script: Script {
                enabled: true,
                run_mode: RunMode::Cycle,
                steps,
                ..Default::default()
            },
            game: "g".into(),
            game_mode: GameMode::Always,
            game_exe: String::new(),
        };
        let status = Arc::new(Mutex::new(EngineStatus::default()));
        let settings = EngineSettings {
            simulate: true,
            ..Default::default()
        };
        let pad_source: PadSource = Arc::new(PadState::default);
        let reqs = Arc::new(Mutex::new(Vec::new()));
        let mut runs = HashMap::new();
        let mut cycles = HashMap::new();
        let mut names = Vec::new();
        for _ in 0..4 {
            let mut cx = FireCtx {
                runs: &mut runs,
                cycles: &mut cycles,
                status: &status,
                settings: &settings,
                pad: &pad_source,
                profile_reqs: &reqs,
            };
            assert_eq!(on_fire(&s, &mut cx), Fired::Started);
            // Espera a que termine para poder dispararlo otra vez.
            let r = runs.get("g/ciclo").unwrap().clone();
            while !r.done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(2));
            }
            names.push(cycles["g/ciclo"]);
        }
        // Despues de cada disparo queda apuntando a la opcion siguiente (vuelve a la primera).
        assert_eq!(names, vec![1, 2, 0, 1]);
    }

    #[test]
    fn timeline_bars_overlap_and_repeat() {
        let down = |k| step(0, Action::KeyDown { key: Key(k) });
        let up = |d, k| step(d, Action::KeyUp { key: Key(k) });
        let steps = vec![
            down(0x57), // W abajo en 0
            step(
                100,
                Action::KeyTap {
                    key: Key(0x41),
                    hold_ms: 50,
                },
            ), // A 100..150
            up(50, 0x57), // W arriba en 200
            step(
                10,
                Action::KeyTap {
                    key: Key(0x42),
                    hold_ms: 20,
                },
            ), // B 210..230
            step(0, Action::Repeat { steps: 1, times: 3 }), // B dos veces mas
            down(0x45), // E queda apretada
        ];
        let tl = timeline(&steps);
        assert_eq!(tl.rows, vec!["W", "A", "B", "E"]);
        let w = tl.bars.iter().find(|b| b.row == 0).unwrap();
        assert_eq!((w.start, w.dur, w.step), (0, 200, 0));
        let a = tl.bars.iter().find(|b| b.row == 1).unwrap();
        assert_eq!((a.start, a.dur), (100, 50));
        let bs: Vec<u64> = tl
            .bars
            .iter()
            .filter(|b| b.row == 2)
            .map(|b| b.start)
            .collect();
        assert_eq!(bs, vec![210, 240, 270]);
        assert_eq!(tl.total, 290);
        let e = tl.bars.iter().find(|b| b.row == 3).unwrap();
        assert_eq!((e.start, e.dur), (290, 0));
    }

    #[test]
    fn timeline_caps_huge_repeats() {
        let steps = vec![
            step(
                1,
                Action::KeyTap {
                    key: Key(0x41),
                    hold_ms: 1,
                },
            ),
            step(
                0,
                Action::Repeat {
                    steps: 1,
                    times: 100_000,
                },
            ),
        ];
        let tl = timeline(&steps);
        assert!(tl.bars.len() <= TIMELINE_MAX_BARS);
    }

    #[test]
    fn records_fires_and_clashes() {
        let status = Arc::new(Mutex::new(EngineStatus::default()));
        record_fired(&status, &["g/a".into()]);
        assert!(status.lock().unwrap().clash.is_none());
        record_fired(&status, &["g/a".into(), "g/b".into()]);
        let st = status.lock().unwrap();
        assert_eq!(st.fire_seq, 3);
        assert_eq!(st.fired.len(), 3);
        assert_eq!(
            st.clash,
            Some((3, vec!["g/a".to_string(), "g/b".to_string()]))
        );
    }

    #[test]
    fn profiles_choose_active_scripts() {
        let games = vec![GameInfo {
            name: "g".into(),
            profiles: vec!["A pie".into(), "En auto".into()],
            game_mode: GameMode::Always,
            game_exe: String::new(),
            cfg: StickMouse::default(),
            gyro: GyroMouse::default(),
            light: None,
            light_mode: LightMode::Static,
            adaptive: AdaptiveTriggers::default(),
        }];
        let mk = |p: Option<&str>| EngineScript {
            key: "g/x".into(),
            script: Script {
                profile: p.map(String::from),
                ..Default::default()
            },
            game: "g".into(),
            game_mode: GameMode::Always,
            game_exe: String::new(),
        };
        let mut active = HashMap::new();
        // Arranca en el primer perfil.
        assert!(profile_matches(&mk(Some("A pie")), &games, &active));
        assert!(!profile_matches(&mk(Some("En auto")), &games, &active));
        assert!(profile_matches(&mk(None), &games, &active));

        let next = switch_profile(&games, &mut active, "g", &ProfileTarget::Next);
        assert_eq!(next.as_deref(), Some("En auto"));
        assert!(profile_matches(&mk(Some("En auto")), &games, &active));
        // Siguiente desde el ultimo vuelve al primero; anterior tambien da la vuelta.
        switch_profile(&games, &mut active, "g", &ProfileTarget::Next);
        assert_eq!(active["g"], 0);
        switch_profile(&games, &mut active, "g", &ProfileTarget::Prev);
        assert_eq!(active["g"], 1);
        // Pedir el que ya esta activo no cuenta como cambio; uno inexistente no hace nada.
        let same = switch_profile(
            &games,
            &mut active,
            "g",
            &ProfileTarget::Named("En auto".into()),
        );
        assert_eq!(same, None);
        let none = switch_profile(
            &games,
            &mut active,
            "g",
            &ProfileTarget::Named("Menu".into()),
        );
        assert_eq!(none, None);
        assert_eq!(active["g"], 1);
    }

    #[test]
    fn profile_step_asks_the_engine() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g2 = got.clone();
        let ctx = RunCtx {
            name: "p".into(),
            status: None,
            simulate: true,
            pad: None,
            profile: Some(Arc::new(move |t: &ProfileTarget| {
                g2.lock().unwrap().push(t.clone());
            })),
        };
        let mut sink: LogSink<Rec> = LogSink::new(None, ctx);
        let steps = vec![step(
            0,
            Action::Profile {
                target: ProfileTarget::Prev,
            },
        )];
        run_steps(&mut sink, &steps, false, &RunFlags::default());
        assert_eq!(*got.lock().unwrap(), vec![ProfileTarget::Prev]);
    }
}
