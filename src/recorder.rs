//! Grabacion del mando y del teclado/raton, y captura de una tecla.

use crate::keys::Key;
use crate::output::{MouseButton, OUR_EXTRA_INFO};
use crate::pad::{Button, Dir8, PadState, Stick};
use crate::script::{Action, Step};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Instant;

// ---------------------------------------------------------------------------
// Conversion de eventos con tiempo a pasos
// ---------------------------------------------------------------------------

/// Convierte acciones con tiempo absoluto (ms) en pasos con espera relativa y
/// junta "abajo + arriba" consecutivos de la misma tecla en una pulsacion.
pub fn timed_to_steps(events: &[(u64, Action)]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut last_t: Option<u64> = None;
    for (t, a) in events {
        let delay = last_t.map(|l| t.saturating_sub(l)).unwrap_or(0) as u32;
        last_t = Some(*t);
        steps.push(Step {
            jitter_ms: 0,
            delay_ms: delay,
            action: a.clone(),
        });
    }
    compress(steps)
}

fn compress(steps: Vec<Step>) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    let mut i = 0;
    while i < steps.len() {
        if let Some(next) = steps.get(i + 1) {
            let merged = match (&steps[i].action, &next.action) {
                (Action::KeyDown { key: a }, Action::KeyUp { key: b }) if a == b => {
                    Some(Action::KeyTap {
                        key: *a,
                        hold_ms: next.delay_ms,
                    })
                }
                (Action::MouseDown { button: a }, Action::MouseUp { button: b }) if a == b => {
                    Some(Action::MouseClick {
                        button: *a,
                        hold_ms: next.delay_ms,
                    })
                }
                _ => None,
            };
            if let Some(action) = merged {
                out.push(Step {
                    jitter_ms: 0,
                    delay_ms: steps[i].delay_ms,
                    action,
                });
                i += 2;
                continue;
            }
        }
        out.push(steps[i].clone());
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// Grabacion del mando
// ---------------------------------------------------------------------------

/// Entrada digital del mando que se puede grabar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PadInput {
    Button(Button),
    Stick(Stick, Dir8),
}

impl PadInput {
    pub fn label(&self) -> String {
        match self {
            PadInput::Button(b) => b.label().to_string(),
            PadInput::Stick(s, d) => format!("{} {}", s.label(), d.label()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadEvent {
    pub t_ms: u64,
    pub input: PadInput,
    pub down: bool,
}

/// A que se traduce una entrada del mando al convertir la grabacion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    None,
    Key(Key),
    Mouse(MouseButton),
}

/// Graba los flancos de botones y direcciones de stick con su tiempo.
pub struct PadRecorder {
    start: Instant,
    prev: PadState,
    prev_dirs: [Option<Dir8>; 2],
    pub events: Vec<PadEvent>,
    pub stick_mag: f32,
}

impl PadRecorder {
    pub fn new(current: PadState) -> Self {
        let stick_mag = 0.6;
        PadRecorder {
            start: Instant::now(),
            prev: current,
            prev_dirs: [
                current.stick_dir(Stick::Left, stick_mag),
                current.stick_dir(Stick::Right, stick_mag),
            ],
            events: Vec::new(),
            stick_mag,
        }
    }

    pub fn feed(&mut self, state: &PadState) {
        let t = self.start.elapsed().as_millis() as u64;
        self.feed_at(state, t);
    }

    pub fn feed_at(&mut self, state: &PadState, t_ms: u64) {
        for b in Button::ALL {
            let (was, is) = (self.prev.buttons.has(b), state.buttons.has(b));
            if was != is {
                self.events.push(PadEvent {
                    t_ms,
                    input: PadInput::Button(b),
                    down: is,
                });
            }
        }
        for (i, stick) in [Stick::Left, Stick::Right].into_iter().enumerate() {
            let dir = state.stick_dir(stick, self.stick_mag);
            if dir != self.prev_dirs[i] {
                if let Some(d) = self.prev_dirs[i] {
                    self.events.push(PadEvent {
                        t_ms,
                        input: PadInput::Stick(stick, d),
                        down: false,
                    });
                }
                if let Some(d) = dir {
                    self.events.push(PadEvent {
                        t_ms,
                        input: PadInput::Stick(stick, d),
                        down: true,
                    });
                }
                self.prev_dirs[i] = dir;
            }
        }
        self.prev = *state;
    }

    /// Entradas distintas usadas en la grabacion (en orden de aparicion).
    pub fn inputs(&self) -> Vec<PadInput> {
        let mut v: Vec<PadInput> = Vec::new();
        for e in &self.events {
            if e.down && !v.contains(&e.input) {
                v.push(e.input);
            }
        }
        v
    }
}

/// Convierte la grabacion del mando en pasos, usando el mapeo elegido por el usuario.
pub fn pad_events_to_steps(events: &[PadEvent], map: &dyn Fn(PadInput) -> Target) -> Vec<Step> {
    let mut timed: Vec<(u64, Action)> = Vec::new();
    let mut held: Vec<Target> = Vec::new();
    let mut last_t = 0;
    for e in events {
        last_t = e.t_ms;
        let target = map(e.input);
        let action = match (target, e.down) {
            (Target::None, _) => continue,
            (Target::Key(key), true) => Action::KeyDown { key },
            (Target::Key(key), false) => Action::KeyUp { key },
            (Target::Mouse(button), true) => Action::MouseDown { button },
            (Target::Mouse(button), false) => Action::MouseUp { button },
        };
        if e.down {
            held.push(target);
        } else if let Some(p) = held.iter().position(|t| *t == target) {
            held.remove(p);
        } else {
            continue; // se solto algo que se presiono antes de grabar
        }
        timed.push((e.t_ms, action));
    }
    // Lo que quedo presionado al detener la grabacion se suelta al final.
    for t in held {
        match t {
            Target::Key(key) => timed.push((last_t, Action::KeyUp { key })),
            Target::Mouse(button) => timed.push((last_t, Action::MouseUp { button })),
            Target::None => {}
        }
    }
    timed_to_steps(&timed)
}

// ---------------------------------------------------------------------------
// Hooks de teclado y raton (grabacion y captura)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookMode {
    /// Espera la proxima tecla.
    Capture,
    /// Graba teclado (y raton si se pide).
    Record { mouse: bool, moves: bool },
}

/// Estado compartido con los procedimientos de hook.
struct HookCtx {
    mode: HookMode,
    start: Instant,
    stop_key: Key,
    events: Vec<(u64, Action)>,
    pressed: Vec<u16>,
    captured: Option<Key>,
    finished: bool,
    last_pt: Option<(i32, i32)>,
}

static HOOK: Mutex<Option<HookCtx>> = Mutex::new(None);
static HOOK_THREAD: Mutex<Option<u32>> = Mutex::new(None);

/// Resultado de una sesion de hooks.
pub struct HookResult {
    pub captured: Option<Key>,
    pub events: Vec<(u64, Action)>,
}

/// Inicia una sesion de captura o grabacion (reemplaza a la anterior si la habia).
pub fn hook_start(mode: HookMode, stop_key: Key) {
    hook_stop();
    *HOOK.lock().unwrap() = Some(HookCtx {
        mode,
        start: Instant::now(),
        stop_key,
        events: Vec::new(),
        pressed: Vec::new(),
        captured: None,
        finished: false,
        last_pt: None,
    });
    let with_mouse = matches!(mode, HookMode::Record { mouse: true, .. });
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("hooks".into())
        .spawn(move || unsafe { win::hook_thread(with_mouse, tx) })
        .expect("no se pudo crear el hilo de hooks");
    // Espera a que el hilo tenga su cola de mensajes para poder detenerlo despues.
    if let Ok(tid) = rx.recv() {
        *HOOK_THREAD.lock().unwrap() = Some(tid);
    }
}

/// `true` cuando la sesion termino sola (tecla capturada o tecla de parada).
pub fn hook_finished() -> bool {
    HOOK.lock().unwrap().as_ref().is_some_and(|c| c.finished)
}

/// Cantidad de eventos grabados hasta ahora.
pub fn hook_event_count() -> usize {
    HOOK.lock().unwrap().as_ref().map_or(0, |c| c.events.len())
}

/// Detiene la sesion y devuelve lo grabado/capturado.
pub fn hook_stop() -> Option<HookResult> {
    if let Some(tid) = HOOK_THREAD.lock().unwrap().take() {
        unsafe { win::quit_thread(tid) };
    }
    let ctx = HOOK.lock().unwrap().take()?;
    Some(HookResult {
        captured: ctx.captured,
        events: clean_recording(ctx.events),
    })
}

/// Quita sueltas sin presion previa (el clic que inicio la grabacion) y el clic
/// izquierdo final (el que pulso "Detener").
fn clean_recording(events: Vec<(u64, Action)>) -> Vec<(u64, Action)> {
    let mut out: Vec<(u64, Action)> = Vec::new();
    let mut down_keys: Vec<Key> = Vec::new();
    let mut down_btns: Vec<MouseButton> = Vec::new();
    for (t, a) in events {
        match &a {
            Action::KeyDown { key } => down_keys.push(*key),
            Action::KeyUp { key } => match down_keys.iter().position(|k| k == key) {
                Some(p) => {
                    down_keys.remove(p);
                }
                None => continue,
            },
            Action::MouseDown { button } => down_btns.push(*button),
            Action::MouseUp { button } => match down_btns.iter().position(|b| b == button) {
                Some(p) => {
                    down_btns.remove(p);
                }
                None => continue,
            },
            _ => {}
        }
        out.push((t, a));
    }
    // Clic izquierdo final sin soltar (el boton "Detener" se suelta despues de parar).
    if let Some((
        _,
        Action::MouseDown {
            button: MouseButton::Left,
        },
    )) = out.last()
    {
        out.pop();
        down_btns.retain(|b| *b != MouseButton::Left);
    }
    // Suelta lo que quedo presionado.
    let last_t = out.last().map_or(0, |(t, _)| *t);
    for key in down_keys {
        out.push((last_t, Action::KeyUp { key }));
    }
    for button in down_btns {
        out.push((last_t, Action::MouseUp { button }));
    }
    out
}

mod win {
    use super::*;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub unsafe fn quit_thread(tid: u32) {
        PostThreadMessageW(tid, WM_QUIT, 0, 0);
    }

    pub unsafe fn hook_thread(with_mouse: bool, ready: std::sync::mpsc::Sender<u32>) {
        let mut msg: MSG = std::mem::zeroed();
        // Fuerza la creacion de la cola de mensajes antes de avisar el id del hilo.
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        let _ = ready.send(GetCurrentThreadId());
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), std::ptr::null_mut(), 0);
        let ms = if with_mouse {
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), std::ptr::null_mut(), 0)
        } else {
            std::ptr::null_mut()
        };
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
        if !kb.is_null() {
            UnhookWindowsHookEx(kb);
        }
        if !ms.is_null() {
            UnhookWindowsHookEx(ms);
        }
    }

    unsafe extern "system" fn kb_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let info = &*(lparam as *const KBDLLHOOKSTRUCT);
            let injected = info.flags & LLKHF_INJECTED != 0 || info.dwExtraInfo == OUR_EXTRA_INFO;
            let msg = wparam as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if !injected && (down || up) {
                if let Ok(mut guard) = HOOK.try_lock() {
                    if let Some(ctx) = guard.as_mut() {
                        if handle_key(ctx, info.vkCode as u16, down) {
                            return 1; // se traga la tecla
                        }
                    }
                }
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    /// Devuelve `true` si la tecla no debe llegar al resto del sistema.
    fn handle_key(ctx: &mut HookCtx, vk: u16, down: bool) -> bool {
        if ctx.finished {
            return false;
        }
        let key = Key(vk);
        match ctx.mode {
            HookMode::Capture => {
                if down {
                    ctx.captured = Some(key);
                    ctx.finished = true;
                    return true;
                }
                false
            }
            HookMode::Record { .. } => {
                if key == ctx.stop_key {
                    if down {
                        ctx.finished = true;
                    }
                    return true;
                }
                let t = ctx.start.elapsed().as_millis() as u64;
                if down {
                    if ctx.pressed.contains(&vk) {
                        return false; // autorepeticion
                    }
                    ctx.pressed.push(vk);
                    ctx.events.push((t, Action::KeyDown { key }));
                } else {
                    ctx.pressed.retain(|k| *k != vk);
                    ctx.events.push((t, Action::KeyUp { key }));
                }
                false
            }
        }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let info = &*(lparam as *const MSLLHOOKSTRUCT);
            let injected = info.flags & LLMHF_INJECTED != 0 || info.dwExtraInfo == OUR_EXTRA_INFO;
            if !injected {
                if let Ok(mut guard) = HOOK.try_lock() {
                    if let Some(ctx) = guard.as_mut() {
                        handle_mouse(ctx, wparam as u32, info);
                    }
                }
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    fn handle_mouse(ctx: &mut HookCtx, msg: u32, info: &MSLLHOOKSTRUCT) {
        let HookMode::Record { mouse: true, moves } = ctx.mode else {
            return;
        };
        if ctx.finished {
            return;
        }
        let t = ctx.start.elapsed().as_millis() as u64;
        let hi = (info.mouseData >> 16) as u16;
        let xbtn = if hi == 2 {
            MouseButton::X2
        } else {
            MouseButton::X1
        };
        let action = match msg {
            0x0201 => Action::MouseDown {
                button: MouseButton::Left,
            },
            0x0202 => Action::MouseUp {
                button: MouseButton::Left,
            },
            0x0204 => Action::MouseDown {
                button: MouseButton::Right,
            },
            0x0205 => Action::MouseUp {
                button: MouseButton::Right,
            },
            0x0207 => Action::MouseDown {
                button: MouseButton::Middle,
            },
            0x0208 => Action::MouseUp {
                button: MouseButton::Middle,
            },
            0x020B => Action::MouseDown { button: xbtn },
            0x020C => Action::MouseUp { button: xbtn },
            WM_MOUSEWHEEL => Action::Wheel {
                delta: hi as i16 as i32,
            },
            WM_MOUSEMOVE => {
                let pt = (info.pt.x, info.pt.y);
                let prev = ctx.last_pt.replace(pt);
                match prev {
                    Some(p) if moves && p != pt => Action::MouseMove {
                        dx: pt.0 - p.0,
                        dy: pt.1 - p.1,
                    },
                    _ => return,
                }
            }
            _ => return,
        };
        ctx.events.push((t, action));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::Buttons;

    fn pad(b: &[Button]) -> PadState {
        PadState {
            buttons: Buttons::from_list(b),
            ..Default::default()
        }
    }

    #[test]
    fn records_pad_and_maps_to_keys() {
        let mut r = PadRecorder::new(pad(&[]));
        r.feed_at(&pad(&[Button::Cross]), 100);
        r.feed_at(&pad(&[]), 180);
        r.feed_at(&pad(&[Button::Square]), 400);
        let mut p = pad(&[Button::Square]);
        p.ly = 0;
        r.feed_at(&p, 450);
        r.feed_at(&pad(&[]), 500);
        assert_eq!(
            r.inputs(),
            vec![
                PadInput::Button(Button::Cross),
                PadInput::Button(Button::Square),
                PadInput::Stick(Stick::Left, Dir8::Up)
            ]
        );
        let steps = pad_events_to_steps(&r.events, &|i| match i {
            PadInput::Button(Button::Cross) => Target::Key(Key(0x20)),
            PadInput::Button(Button::Square) => Target::Mouse(MouseButton::Left),
            _ => Target::None,
        });
        assert_eq!(
            steps,
            vec![
                Step {
                    jitter_ms: 0,
                    delay_ms: 0,
                    action: Action::KeyTap {
                        key: Key(0x20),
                        hold_ms: 80
                    }
                },
                Step {
                    jitter_ms: 0,
                    delay_ms: 220,
                    action: Action::MouseClick {
                        button: MouseButton::Left,
                        hold_ms: 100
                    }
                },
            ]
        );
    }

    #[test]
    fn pad_held_at_end_is_released() {
        let mut r = PadRecorder::new(pad(&[Button::L1]));
        r.feed_at(&pad(&[]), 10); // L1 ya estaba presionado: se ignora su suelta
        r.feed_at(&pad(&[Button::R1]), 50);
        let steps = pad_events_to_steps(&r.events, &|_| Target::Key(Key(0x41)));
        assert_eq!(
            steps,
            vec![Step {
                jitter_ms: 0,
                delay_ms: 0,
                action: Action::KeyTap {
                    key: Key(0x41),
                    hold_ms: 0
                }
            }]
        );
    }

    #[test]
    fn cleans_keyboard_recording() {
        let ev = vec![
            (
                0,
                Action::MouseUp {
                    button: MouseButton::Left,
                },
            ), // clic de "Grabar"
            (100, Action::KeyDown { key: Key(0x57) }),
            (300, Action::KeyUp { key: Key(0x57) }),
            (350, Action::KeyDown { key: Key(0xA0) }),
            (
                500,
                Action::MouseDown {
                    button: MouseButton::Left,
                },
            ), // clic de "Detener"
        ];
        let cleaned = clean_recording(ev);
        let steps = timed_to_steps(&cleaned);
        assert_eq!(
            steps,
            vec![
                Step {
                    jitter_ms: 0,
                    delay_ms: 0,
                    action: Action::KeyTap {
                        key: Key(0x57),
                        hold_ms: 200
                    }
                },
                Step {
                    jitter_ms: 0,
                    delay_ms: 50,
                    action: Action::KeyTap {
                        key: Key(0xA0),
                        hold_ms: 0
                    }
                },
            ]
        );
    }
}
