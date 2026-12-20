//! Interfaz con Slint: conecta la ventana (`ui/*.slint`) con el motor, la
//! grabadora y la biblioteca de scripts.

use crate::engine::{self, EngineMsg, EngineStatus, RunFlags};
use crate::hid::Connection;
use crate::keys::Key;
use crate::output::MouseButton;
use crate::pad::{
    Button, CustomTrigger, Dir8, LightMode, MotionGesture, PadState, Stick, TouchGesture, Trigger,
    TriggerPreset, TOUCH_H, TOUCH_W,
};
use crate::recorder::{self, HookMode, PadEvent, PadInput, PadRecorder, Target};
use crate::script::{
    Action, GameMode, GyroActivation, Library, ProfileTarget, RunMode, Script, Step, TrashEntry,
    Trashed, TriggerKind, WaitCond,
};
use crate::tray::{self, TrayEvent};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

slint::include_modules!();

/// Estado que actualizan los hilos de fondo.
pub struct Shared {
    pub conn: Connection,
    pub pad: PadState,
    pub fg_exe: String,
    /// El programa al frente corre como administrador y nosotros no.
    pub fg_blocked: bool,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            conn: Connection::Disconnected,
            pad: PadState::default(),
            fg_exe: String::new(),
            fg_blocked: false,
        }
    }
}

const DIRS: [Dir8; 8] = [
    Dir8::Right,
    Dir8::UpRight,
    Dir8::Up,
    Dir8::UpLeft,
    Dir8::Left,
    Dir8::DownLeft,
    Dir8::Down,
    Dir8::DownRight,
];

#[derive(Clone, Copy)]
enum Delete {
    Game(usize),
    Script(usize, usize),
}

struct Mapping {
    gi: usize,
    si: usize,
    events: Vec<PadEvent>,
    inputs: Vec<PadInput>,
    targets: Vec<Target>,
}

/// Cuantos borrados muestra la Papelera a la vez (los mas nuevos).
const TRASH_SHOWN: usize = 8;

enum Dialog {
    None,
    Confirm(Delete),
    Countdown(Instant, String, Vec<Step>),
    Testing(RunFlags),
    RecKb(usize, usize),
    RecPad(usize, usize),
    Mapping(Mapping),
    Result(usize, usize, Vec<Step>),
    NewGame,
    RenameGame(usize),
    Settings,
    Templates,
    /// Nombre de un perfil nuevo (None) o a renombrar (Some(indice)).
    ProfileName(usize, Option<usize>),
    /// Se importa un juego que ya existe (indice del existente).
    ImportChoice(Box<crate::script::ExportFile>, usize),
    /// Zonas muertas con el mando en vivo.
    Calibration,
    /// Lo borrado en los ultimos 7 dias.
    Trash(Vec<TrashEntry>),
}

impl Dialog {
    fn code(&self) -> i32 {
        match self {
            Dialog::None => 0,
            Dialog::Confirm(_) => 1,
            Dialog::Countdown(..) => 3,
            Dialog::Testing(_) => 4,
            Dialog::RecKb(..) => 5,
            Dialog::RecPad(..) => 6,
            Dialog::Mapping(_) => 7,
            Dialog::Result(..) => 8,
            Dialog::NewGame => 9,
            Dialog::RenameGame(_) => 10,
            Dialog::Settings => 11,
            Dialog::Templates => 12,
            Dialog::ProfileName(..) => 10,
            Dialog::ImportChoice(..) => 13,
            Dialog::Calibration => 14,
            Dialog::Trash(_) => 15,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PickFor {
    Step(usize, usize, usize),
    Map(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Capture {
    Step(usize, usize, usize),
    Picker,
}

struct Ctl {
    lib: Library,
    tx: Sender<EngineMsg>,
    shared: Arc<Mutex<Shared>>,
    status: Arc<Mutex<EngineStatus>>,
    pad_rec: Arc<Mutex<Option<PadRecorder>>>,

    sel_game: Option<usize>,
    sel_script: Option<usize>,
    expanded: HashSet<String>,
    dialog: Dialog,
    picker: Option<PickFor>,
    capture: Option<Capture>,
    detect: Option<(usize, Instant)>,
    opt_mouse: bool,
    opt_moves: bool,
    toast: Option<(String, bool, Instant)>,
    /// Borrados recientes que se pueden deshacer (el ultimo al final).
    undo: Vec<(Trashed, Instant)>,
    running: HashSet<String>,
    estops_seen: u64,
    log_seen: u64,
    log_open: bool,
    fg_exe: String,
    /// Texto inicial para el campo del dialogo (se aplica una vez).
    dialog_input: Option<String>,
    /// La lista de la Papelera cambio y hay que mandarla a la interfaz.
    trash_dirty: bool,

    tree: Rc<VecModel<TreeRow>>,
    steps: Rc<VecModel<StepRow>>,
    tl_bars: Rc<VecModel<TlBar>>,
    tl_rows: Rc<VecModel<SharedString>>,
    /// Script al que corresponde el paso marcado en la linea de tiempo.
    hl_for: Option<(usize, usize)>,
    pressed: Rc<VecModel<bool>>,
    selected_buttons: Rc<VecModel<bool>>,
    mapping: Rc<VecModel<MapRow>>,
    settings: Rc<VecModel<SettingRow>>,
    log: Rc<VecModel<LogRow>>,
    tray_rx: Receiver<TrayEvent>,
    /// Estado de "Macros activas" que lee el menu de la bandeja.
    macros_on: Arc<AtomicBool>,
    tray_hint_shown: bool,
    touches: Rc<VecModel<TouchPoint>>,
    /// Grabando una secuencia del mando: inicio, ultimo boton nuevo y botones anteriores.
    seq_rec: Option<(Instant, Instant, crate::pad::Buttons)>,
    /// "Tomar color" de un paso: cuenta regresiva desde este instante.
    color_pick: Option<(usize, Instant)>,
    /// Ultimo disparo ya visto y scripts iluminados (clave -> cuando se disparo).
    fire_seen: u64,
    glow: HashMap<String, Instant>,
    /// Ultimo choque visto y el que se muestra (cuando aparecio, scripts).
    clash_seen: u64,
    clash: Option<(Instant, Vec<(usize, usize)>)>,
    /// Versiones anteriores de scripts editados, para Ctrl+Z.
    history: Vec<EditSnapshot>,
    /// Texto del buscador de la barra lateral.
    search: String,
    /// Perfil activo de cada juego, segun el motor.
    active_profiles: HashMap<String, usize>,
    game_profiles: Rc<VecModel<SharedString>>,
    profile_names: Rc<VecModel<SharedString>>,
    profile_targets: Rc<VecModel<SharedString>>,
}

/// Version anterior de un script (se encuentra por juego y archivo).
struct EditSnapshot {
    game: String,
    script: Script,
    at: Instant,
}

/// Cuantos cambios guarda Ctrl+Z y cuanto tiempo entre cambios se junta en uno.
const HISTORY_CAP: usize = 50;
const HISTORY_MERGE: Duration = Duration::from_millis(800);

/// Nombres de los otros scripts activos del juego que usan el mismo disparador.
fn conflicts(scripts: &[Script], si: usize) -> Vec<String> {
    let me = &scripts[si];
    scripts
        .iter()
        .enumerate()
        .filter(|(i, s)| *i != si && s.enabled && s.trigger == me.trigger && s.layer == me.layer)
        .map(|(_, s)| s.name.clone())
        .collect()
}

fn conflict_text(scripts: &[Script], si: usize) -> String {
    let others = conflicts(scripts, si);
    if !scripts[si].enabled || others.is_empty() {
        return String::new();
    }
    format!(
        "Mismo disparador que {}: se ejecutan los dos a la vez.",
        others.join(", ")
    )
}

/// Cuanto brilla en la lista un script al dispararse.
const GLOW_TIME: Duration = Duration::from_millis(600);
/// Cuanto queda a la vista el aviso de scripts que chocan.
const CLASH_TIME: Duration = Duration::from_secs(8);

/// Segundos de cuenta regresiva de "Tomar color".
const COLOR_PICK_SECS: u64 = 3;

/// Cuanto tiempo se ofrece "Deshacer" despues de borrar un juego o un script.
/// (Lo borrado igual queda 7 dias en la carpeta .papelera.)
const UNDO_TIME: Duration = Duration::from_secs(60);

/// Colores de la barra de luz que se pueden elegir (mismo orden que `App.light-colors`).
const LIGHT_PRESETS: [[u8; 3]; 8] = [
    [0x3D, 0x7E, 0xFF],
    [0x00, 0xC2, 0xFF],
    [0x00, 0xD6, 0x8F],
    [0xA3, 0xE6, 0x35],
    [0xFF, 0xC8, 0x3D],
    [0xFF, 0x7A, 0x1A],
    [0xFF, 0x3B, 0x5C],
    [0xC7, 0x7D, 0xFF],
];

/// Plantillas: titulo y descripcion (el orden coincide con `apply_template`).
const TEMPLATES: [(&str, &str); 4] = [
    (
        "Turbo",
        "Mientras mantenes el disparador, pulsa la tecla cada 70 ms. Al soltar, para.",
    ),
    (
        "Mantener tecla",
        "La tecla queda apretada mientras mantenes el disparador y se suelta al soltarlo.",
    ),
    (
        "Spam encendido/apagado",
        "Un toque empieza a pulsar la tecla cada 130 ms; otro toque lo apaga.",
    ),
    (
        "Escribir mensaje",
        "Abre el chat con T, escribe el texto y manda Enter.",
    ),
];

fn tap_step(delay_ms: u32, key: Key) -> Step {
    Step {
        jitter_ms: 0,
        delay_ms,
        action: Action::KeyTap { key, hold_ms: 30 },
    }
}

/// Aplica una plantilla al script (pasos, modo y "cortar al soltar").
fn apply_template(s: &mut Script, index: usize) {
    let key = s
        .steps
        .iter()
        .find_map(|st| match st.action {
            Action::KeyTap { key, .. } | Action::KeyDown { key } => Some(key),
            _ => None,
        })
        .unwrap_or(Key(0x45)); // E
    let wait = |ms: u32| Step {
        jitter_ms: 0,
        delay_ms: ms,
        action: Action::Wait,
    };
    match index {
        0 => {
            s.run_mode = RunMode::RepeatWhileHeld;
            s.cancel_on_release = true;
            s.steps = vec![tap_step(0, key), wait(40)];
        }
        1 => {
            s.run_mode = RunMode::Once;
            s.cancel_on_release = true;
            // Queda apretada hasta soltar el disparador (que corta y suelta todo).
            s.steps = vec![
                Step {
                    jitter_ms: 0,
                    delay_ms: 0,
                    action: Action::KeyDown { key },
                },
                wait(3_600_000),
            ];
        }
        2 => {
            s.run_mode = RunMode::Toggle;
            s.cancel_on_release = false;
            s.steps = vec![tap_step(0, key), wait(100)];
        }
        _ => {
            s.run_mode = RunMode::Once;
            s.cancel_on_release = false;
            s.steps = vec![
                tap_step(0, Key(0x54)), // T
                Step {
                    jitter_ms: 0,
                    delay_ms: 150,
                    action: Action::Text {
                        text: "gg".into(),
                        interval_ms: 15,
                    },
                },
                tap_step(80, Key(0x0D)),
            ];
        }
    }
}

fn engine_settings(c: &crate::script::AppConfig) -> engine::EngineSettings {
    engine::EngineSettings {
        estop: c.estop_enabled,
        simulate: c.simulate,
        feedback: crate::feedback::FeedbackSettings {
            light: c.light_enabled,
            flash: c.flash_on_fire,
            rumble: c.rumble_feedback,
            mute_led: c.mute_led_paused,
            battery: c.battery_warning,
            trigger_kick: c.trigger_kick,
        },
        overlay: c.overlay,
        deadzones: c.deadzones,
    }
}

fn ss(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

/// Actualiza un modelo fila por fila (o completo si cambio el largo).
fn sync_vec<T: Clone + PartialEq + 'static>(model: &VecModel<T>, items: Vec<T>) {
    if model.row_count() != items.len() {
        model.set_vec(items);
        return;
    }
    for (i, it) in items.into_iter().enumerate() {
        if model.row_data(i).as_ref() != Some(&it) {
            model.set_row_data(i, it);
        }
    }
}

/// Opciones de "Giroscopio como raton", en el orden del selector.
const GYRO_ACTIVATIONS: [GyroActivation; 6] = [
    GyroActivation::Always,
    GyroActivation::Touching,
    GyroActivation::Hold(Button::L1),
    GyroActivation::Hold(Button::R1),
    GyroActivation::Hold(Button::L2),
    GyroActivation::Hold(Button::R2),
];

fn trig_index(t: &TriggerKind) -> i32 {
    match t {
        TriggerKind::Combo { .. } => 0,
        TriggerKind::Hold { .. } => 1,
        TriggerKind::DoubleTap { .. } => 2,
        TriggerKind::Release { .. } => 3,
        TriggerKind::Stick { .. } => 4,
        TriggerKind::Trigger { .. } => 5,
        TriggerKind::Tap { .. } => 6,
        TriggerKind::Touch { .. } => 7,
        TriggerKind::Motion { .. } => 8,
        TriggerKind::Sequence { .. } => 9,
    }
}

fn primary_button(t: &TriggerKind) -> Button {
    match t {
        TriggerKind::Combo { buttons } => buttons.last().copied().unwrap_or(Button::Cross),
        TriggerKind::Hold { button, .. }
        | TriggerKind::DoubleTap { button, .. }
        | TriggerKind::Release { button }
        | TriggerKind::Tap { button, .. } => *button,
        _ => Button::Cross,
    }
}

fn make_trigger(kind: i32, b: Button) -> TriggerKind {
    match kind {
        0 => TriggerKind::Combo { buttons: vec![b] },
        1 => TriggerKind::Hold { button: b, ms: 500 },
        2 => TriggerKind::DoubleTap {
            button: b,
            max_gap_ms: 300,
        },
        3 => TriggerKind::Release { button: b },
        4 => TriggerKind::Stick {
            stick: Stick::Left,
            dir: Dir8::Up,
            min_mag: 0.7,
        },
        6 => TriggerKind::Tap {
            button: b,
            max_ms: 250,
        },
        7 => TriggerKind::Touch {
            gesture: TouchGesture::SwipeUp,
        },
        8 => TriggerKind::Motion {
            gesture: MotionGesture::Shake,
        },
        9 => TriggerKind::Sequence {
            buttons: Vec::new(),
            max_gap_ms: 300,
        },
        _ => TriggerKind::Trigger {
            trigger: Trigger::R2,
            threshold: 200,
        },
    }
}

fn selected_buttons(t: &TriggerKind) -> Vec<Button> {
    match t {
        TriggerKind::Combo { buttons } => buttons.clone(),
        TriggerKind::Hold { button, .. }
        | TriggerKind::DoubleTap { button, .. }
        | TriggerKind::Release { button }
        | TriggerKind::Tap { button, .. } => vec![*button],
        TriggerKind::Touch { .. } => vec![Button::Touchpad],
        TriggerKind::Motion { .. } => vec![],
        TriggerKind::Sequence { buttons, .. } => buttons.clone(),
        TriggerKind::Stick {
            stick: Stick::Left, ..
        } => vec![Button::L3],
        TriggerKind::Stick {
            stick: Stick::Right,
            ..
        } => vec![Button::R3],
        TriggerKind::Trigger {
            trigger: Trigger::L2,
            ..
        } => vec![Button::L2],
        TriggerKind::Trigger {
            trigger: Trigger::R2,
            ..
        } => vec![Button::R2],
    }
}

fn action_kind(a: &Action) -> i32 {
    match a {
        Action::KeyTap { .. } => 0,
        Action::KeyDown { .. } => 1,
        Action::KeyUp { .. } => 2,
        Action::MouseClick { .. } => 3,
        Action::MouseDown { .. } => 4,
        Action::MouseUp { .. } => 5,
        Action::MouseMove { .. } => 6,
        Action::Wheel { .. } => 7,
        Action::Wait => 8,
        Action::Text { .. } => 9,
        Action::Repeat { .. } => 10,
        Action::WaitUntil { .. } => 11,
        Action::CycleOption => 12,
        Action::Profile { .. } => 13,
    }
}

fn action_key(a: &Action) -> Key {
    match a {
        Action::KeyTap { key, .. } | Action::KeyDown { key } | Action::KeyUp { key } => *key,
        _ => Key(0x41),
    }
}

fn action_button(a: &Action) -> MouseButton {
    match a {
        Action::MouseClick { button, .. }
        | Action::MouseDown { button }
        | Action::MouseUp { button } => *button,
        _ => MouseButton::Left,
    }
}

fn make_action(kind: i32, old: &Action) -> Action {
    let key = action_key(old);
    let button = action_button(old);
    match kind {
        0 => Action::KeyTap { key, hold_ms: 30 },
        1 => Action::KeyDown { key },
        2 => Action::KeyUp { key },
        3 => Action::MouseClick {
            button,
            hold_ms: 30,
        },
        4 => Action::MouseDown { button },
        5 => Action::MouseUp { button },
        6 => Action::MouseMove { dx: 0, dy: 0 },
        7 => Action::Wheel { delta: 120 },
        9 => Action::Text {
            text: String::new(),
            interval_ms: 15,
        },
        10 => Action::Repeat { steps: 1, times: 2 },
        11 => Action::WaitUntil {
            cond: WaitCond::ButtonUp(Button::Cross),
            timeout_ms: 5000,
            stop_on_timeout: false,
        },
        12 => Action::CycleOption,
        13 => Action::Profile {
            target: ProfileTarget::Next,
        },
        _ => Action::Wait,
    }
}

/// Numero de cada condicion de espera en el selector y boton/color asociados.
fn wait_fields(a: &Action) -> (i32, i32, [u8; 3], i32, i32, i32, i32, bool) {
    let btn = |b: &Button| Button::ALL.iter().position(|x| x == b).unwrap_or(0) as i32;
    match a {
        Action::WaitUntil {
            cond,
            timeout_ms,
            stop_on_timeout,
        } => {
            let t = *timeout_ms as i32;
            match cond {
                WaitCond::ButtonUp(b) => (0, btn(b), [0; 3], 0, 0, 0, t, *stop_on_timeout),
                WaitCond::ButtonDown(b) => (1, btn(b), [0; 3], 0, 0, 0, t, *stop_on_timeout),
                WaitCond::Pixel {
                    x,
                    y,
                    rgb,
                    tolerance,
                    appear,
                } => (
                    if *appear { 2 } else { 3 },
                    0,
                    *rgb,
                    *x,
                    *y,
                    *tolerance as i32,
                    t,
                    *stop_on_timeout,
                ),
            }
        }
        _ => (0, 0, [0; 3], 0, 0, 0, 0, false),
    }
}

/// Numero del paso "Cambiar perfil" en su selector (0 siguiente, 1 anterior, 2+ perfil).
fn profile_target_index(t: &ProfileTarget, profiles: &[String]) -> i32 {
    match t {
        ProfileTarget::Next => 0,
        ProfileTarget::Prev => 1,
        ProfileTarget::Named(n) => profiles
            .iter()
            .position(|p| p == n)
            .map_or(0, |i| i as i32 + 2),
    }
}

fn step_row(step: &Step, capturing: bool, option: i32, profiles: &[String]) -> StepRow {
    let a = &step.action;
    let (wcond, wbutton, [r, g, b], wx, wy, wtol, wtimeout, wstop) = wait_fields(a);
    let (hold, dx, dy, delta) = match a {
        Action::KeyTap { hold_ms, .. } | Action::MouseClick { hold_ms, .. } => {
            (*hold_ms as i32, 0, 0, 0)
        }
        Action::MouseMove { dx, dy } => (0, *dx, *dy, 0),
        Action::Wheel { delta } => (0, 0, 0, *delta),
        _ => (0, 0, 0, 0),
    };
    let (text, interval) = match a {
        Action::Text { text, interval_ms } => (text.clone(), *interval_ms as i32),
        _ => (String::new(), 0),
    };
    let (rsteps, rtimes) = match a {
        Action::Repeat { steps, times } => (*steps as i32, *times as i32),
        _ => (0, 0),
    };
    StepRow {
        kind: action_kind(a),
        delay: step.delay_ms as i32,
        key: ss(action_key(a).name()),
        mouse: MouseButton::ALL
            .iter()
            .position(|b| *b == action_button(a))
            .unwrap_or(0) as i32,
        hold,
        dx,
        dy,
        delta,
        capturing,
        text: ss(text),
        interval,
        rsteps,
        rtimes,
        jitter: step.jitter_ms as i32,
        wcond,
        wbutton,
        wcolor: slint::Color::from_rgb_u8(r, g, b),
        wx,
        wy,
        wtol,
        wtimeout,
        wstop,
        option,
        prof: match a {
            Action::Profile { target } => profile_target_index(target, profiles),
            _ => 0,
        },
    }
}

fn total_ms(steps: &[Step]) -> u64 {
    engine::steps_duration(steps)
}

fn target_label(t: Target) -> String {
    match t {
        Target::None => "(ninguna)".into(),
        Target::Key(k) => format!("Tecla {}", k.name()),
        Target::Mouse(b) => b.label().into(),
    }
}

impl Ctl {
    fn pad(&self) -> PadState {
        self.shared.lock().map(|s| s.pad).unwrap_or_default()
    }

    fn sync_engine(&self) {
        engine::send_scripts(&self.tx, &self.lib);
    }

    fn set_macros(&mut self, on: bool) {
        self.lib.config.macros_enabled = on;
        self.macros_on.store(on, Ordering::Relaxed);
        let r = self.lib.save_config();
        self.report(r);
        let _ = self.tx.send(EngineMsg::Enabled(on));
        self.toast(
            if on {
                "Macros activadas"
            } else {
                "Macros en pausa"
            },
            false,
        );
    }

    /// Atiende lo que se eligio en el icono de la bandeja.
    fn tray_events(&mut self, ui: &AppWindow) -> bool {
        let mut dirty = false;
        while let Ok(ev) = self.tray_rx.try_recv() {
            dirty = true;
            match ev {
                TrayEvent::Show => {
                    let _ = ui.show();
                    tray::bring_to_front("DualSense Macros");
                }
                TrayEvent::ToggleMacros => {
                    let on = !self.lib.config.macros_enabled;
                    self.set_macros(on);
                    tray::notify(
                        "DualSense Macros",
                        if on {
                            "Macros activadas"
                        } else {
                            "Macros en pausa"
                        },
                    );
                }
                TrayEvent::StopAll => {
                    let _ = self.tx.send(EngineMsg::StopAll);
                }
                TrayEvent::Quit => {
                    let _ = slint::quit_event_loop();
                }
            }
        }
        dirty
    }

    fn sync_settings(&self) {
        let _ = self
            .tx
            .send(EngineMsg::Settings(engine_settings(&self.lib.config)));
    }

    /// Copia el registro del motor a la lista (lo mas nuevo arriba).
    fn refresh_log(&mut self) {
        let Ok(st) = self.status.lock() else { return };
        if st.log_seq == self.log_seen {
            return;
        }
        self.log_seen = st.log_seq;
        let rows: Vec<LogRow> = st
            .log
            .iter()
            .rev()
            .map(|l| LogRow {
                time: ss(&l.time),
                script: ss(&l.script),
                text: ss(&l.text),
            })
            .collect();
        drop(st);
        self.log.set_vec(rows);
    }

    fn setting_rows(&self) -> Vec<SettingRow> {
        let c = &self.lib.config;
        let row = |id: &str, title: &str, detail: &str, on: bool| SettingRow {
            id: ss(id),
            title: ss(title),
            detail: ss(detail),
            on,
        };
        vec![
            row(
                "estop",
                "Parada de emergencia",
                "Mantener PS un segundo corta todas las macros y suelta las teclas.",
                c.estop_enabled,
            ),
            row(
                "light",
                "Barra de luz por juego",
                "La barra del mando toma el color del juego activo (o azul si no tiene).",
                c.light_enabled,
            ),
            row(
                "flash",
                "Destello al disparar",
                "La barra destella un instante cada vez que se ejecuta una macro.",
                c.flash_on_fire,
            ),
            row(
                "rumble",
                "Vibracion de aviso",
                "Una vibracion al encender un bucle y dos al apagarlo o en la parada de emergencia.",
                c.rumble_feedback,
            ),
            row(
                "mute_led",
                "LED de mute en pausa",
                "El LED del boton de mute se enciende mientras las macros estan en pausa.",
                c.mute_led_paused,
            ),
            row(
                "battery",
                "Aviso de bateria baja",
                "Por debajo del 15% la barra parpadea en rojo.",
                c.battery_warning,
            ),
            row(
                "trigger_kick",
                "Golpe en los gatillos",
                "L2 y R2 vibran un instante cada vez que se ejecuta una macro.",
                c.trigger_kick,
            ),
            row(
                "overlay",
                "Aviso en pantalla",
                "Un cartel chico sobre el juego que se desvanece solo. No se ve en pantalla completa exclusiva: usa ventana sin bordes en el juego.",
                c.overlay.enabled,
            ),
            row(
                "close_to_tray",
                "Cerrar a la bandeja",
                "Al cerrar la ventana la app sigue funcionando junto al reloj. Para salir, usa Salir en el icono.",
                c.close_to_tray,
            ),
            row(
                "autostart",
                "Iniciar con Windows",
                "Arranca minimizada en la bandeja al iniciar sesion.",
                tray::autostart_enabled(),
            ),
        ]
    }

    fn set_setting(&mut self, id: &str, on: bool) {
        let c = &mut self.lib.config;
        match id {
            "estop" => c.estop_enabled = on,
            "close_to_tray" => c.close_to_tray = on,
            "light" => c.light_enabled = on,
            "flash" => c.flash_on_fire = on,
            "rumble" => c.rumble_feedback = on,
            "mute_led" => c.mute_led_paused = on,
            "battery" => c.battery_warning = on,
            "trigger_kick" => c.trigger_kick = on,
            "overlay" => c.overlay.enabled = on,
            "ov_fire" => c.overlay.on_fire = on,
            "ov_loop" => c.overlay.on_loop = on,
            "ov_profile" => c.overlay.on_profile = on,
            "autostart" => {
                let r = tray::set_autostart(on);
                self.report(r);
                return;
            }
            _ => return,
        }
        let r = self.lib.save_config();
        self.report(r);
        self.sync_settings();
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some((text.into(), error, Instant::now()));
    }

    fn report<T>(&mut self, r: std::io::Result<T>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.toast(format!("Error: {e}"), true);
                None
            }
        }
    }

    fn game_active(&self, gi: usize) -> bool {
        let c = &self.lib.games[gi].config;
        match c.mode {
            GameMode::Always => true,
            GameMode::Off => false,
            GameMode::Foreground => {
                !c.exe.trim().is_empty() && c.exe.trim().eq_ignore_ascii_case(&self.fg_exe)
            }
        }
    }

    fn cur(&self) -> Option<(usize, usize)> {
        let gi = self.sel_game?;
        let si = self.sel_script?;
        (gi < self.lib.games.len() && si < self.lib.games[gi].scripts.len()).then_some((gi, si))
    }

    /// Modifica el script actual y lo guarda si cambio.
    fn edit(&mut self, f: impl FnOnce(&mut Script)) {
        let Some((gi, si)) = self.cur() else { return };
        let before = self.lib.games[gi].scripts[si].clone();
        f(&mut self.lib.games[gi].scripts[si]);
        if self.lib.games[gi].scripts[si] != before {
            self.push_history(gi, before);
            let r = self.lib.save_script(gi, si);
            self.report(r);
            self.sync_engine();
        }
    }

    /// Guarda la version anterior de un script para Ctrl+Z. Los cambios seguidos
    /// (escribir un numero, arrastrar) se juntan en uno solo.
    fn push_history(&mut self, gi: usize, before: Script) {
        let game = self.lib.games[gi].name.clone();
        let now = Instant::now();
        if let Some(last) = self.history.last_mut() {
            if last.game == game
                && last.script.file == before.file
                && now.duration_since(last.at) < HISTORY_MERGE
            {
                last.at = now;
                return;
            }
        }
        self.history.push(EditSnapshot {
            game,
            script: before,
            at: now,
        });
        if self.history.len() > HISTORY_CAP {
            self.history.remove(0);
        }
    }

    /// Ctrl+Z: primero recupera lo borrado (si esta el aviso), si no deshace el ultimo cambio del editor.
    fn undo_shortcut(&mut self) {
        if !self.undo.is_empty() {
            self.undo_last();
            return;
        }
        while let Some(snap) = self.history.pop() {
            let found = self
                .lib
                .games
                .iter()
                .position(|g| g.name == snap.game)
                .and_then(|gi| {
                    self.lib.games[gi]
                        .scripts
                        .iter()
                        .position(|s| s.file == snap.script.file)
                        .map(|si| (gi, si))
                });
            let Some((gi, si)) = found else { continue };
            self.lib.games[gi].scripts[si] = snap.script;
            let r = self.lib.save_script(gi, si);
            self.report(r);
            self.sync_engine();
            if self.cur() != Some((gi, si)) {
                self.select_game(gi);
                self.sel_script = Some(si);
            }
            self.toast("Cambio deshecho", false);
            return;
        }
        self.toast("No hay cambios para deshacer", false);
    }

    /// Modifica la configuracion del juego seleccionado y la guarda si cambio.
    fn edit_game(&mut self, f: impl FnOnce(&mut crate::script::GameConfig)) {
        let Some(gi) = self.sel_game.filter(|g| *g < self.lib.games.len()) else {
            return;
        };
        let before = self.lib.games[gi].config.clone();
        f(&mut self.lib.games[gi].config);
        if self.lib.games[gi].config != before {
            let r = self.lib.save_game_config(gi);
            self.report(r);
            self.sync_engine();
        }
    }

    fn edit_step(&mut self, i: usize, f: impl FnOnce(&mut Step)) {
        self.edit(|s| {
            if let Some(st) = s.steps.get_mut(i) {
                f(st);
            }
        });
    }

    fn select_game(&mut self, gi: usize) {
        if gi >= self.lib.games.len() {
            return;
        }
        if self.sel_game != Some(gi) {
            self.sel_script = None;
        }
        self.sel_game = Some(gi);
        self.expanded.insert(self.lib.games[gi].name.clone());
    }

    fn close_dialog(&mut self) {
        if let Dialog::RecPad(..) = self.dialog {
            let _ = self.tx.send(EngineMsg::Paused(false));
            self.pad_rec.lock().unwrap().take();
        }
        if let Dialog::RecKb(..) = self.dialog {
            recorder::hook_stop();
        }
        if let Dialog::Testing(flags) = &self.dialog {
            flags.cancel.store(true, Ordering::Relaxed);
        }
        self.dialog = Dialog::None;
    }

    fn start_capture(&mut self, c: Capture) {
        recorder::hook_start(HookMode::Capture, self.lib.config.stop_record_key);
        self.capture = Some(c);
    }

    fn stop_capture(&mut self) {
        if self.capture.take().is_some() {
            recorder::hook_stop();
        }
    }

    fn apply_picked(&mut self, target: Target) {
        match self.picker {
            Some(PickFor::Step(gi, si, i)) => {
                if let Target::Key(k) = target {
                    if self.cur() == Some((gi, si)) {
                        self.edit_step(i, |st| match &mut st.action {
                            Action::KeyTap { key, .. }
                            | Action::KeyDown { key }
                            | Action::KeyUp { key } => *key = k,
                            _ => {}
                        });
                    }
                }
            }
            Some(PickFor::Map(i)) => {
                if let Dialog::Mapping(m) = &mut self.dialog {
                    if let Some(t) = m.targets.get_mut(i) {
                        *t = target;
                    }
                }
            }
            None => {}
        }
        self.stop_capture();
        self.picker = None;
    }

    fn finish_kb_recording(&mut self) {
        if let Dialog::RecKb(gi, si) = self.dialog {
            self.dialog = Dialog::None;
            let steps = recorder::hook_stop()
                .map(|r| recorder::timed_to_steps(&r.events))
                .unwrap_or_default();
            if steps.is_empty() {
                self.toast("No se grabo ninguna tecla", false);
            } else {
                self.dialog = Dialog::Result(gi, si, steps);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Envio del estado a la ventana
    // -----------------------------------------------------------------------

    fn refresh(&mut self, ui: &AppWindow) {
        let g = ui.global::<App>();

        // Lista de juegos y scripts.
        let mut rows = Vec::new();
        let q = self.search.trim().to_lowercase();
        for (gi, game) in self.lib.games.iter().enumerate() {
            // Con busqueda: solo los scripts que coinciden (o todos si coincide el juego).
            let game_hit = !q.is_empty() && game.name.to_lowercase().contains(&q);
            let shown: Vec<usize> = (0..game.scripts.len())
                .filter(|&si| {
                    let s = &game.scripts[si];
                    q.is_empty()
                        || game_hit
                        || s.name.to_lowercase().contains(&q)
                        || s.trigger.describe().to_lowercase().contains(&q)
                        || s.layer
                            .is_some_and(|b| b.label().to_lowercase().contains(&q))
                })
                .collect();
            if !q.is_empty() && !game_hit && shown.is_empty() {
                continue;
            }
            let expanded = !q.is_empty() || self.expanded.contains(&game.name);
            let n = game.scripts.len();
            rows.push(TreeRow {
                is_game: true,
                game: gi as i32,
                script: -1,
                name: ss(&game.name),
                detail: ss(match self.active_profile(gi) {
                    Some(p) => format!("{p} · {n}"),
                    None => format!("{n}"),
                }),
                enabled: true,
                running: false,
                glow: false,
                active_now: self.game_active(gi),
                expanded,
                selected: self.sel_game == Some(gi) && self.sel_script.is_none(),
            });
            if expanded {
                for &si in &shown {
                    let s = &game.scripts[si];
                    rows.push(TreeRow {
                        is_game: false,
                        game: gi as i32,
                        script: si as i32,
                        name: ss(&s.name),
                        detail: ss(match s.layer {
                            Some(b) => format!("[{}] {}", b.label(), s.trigger.describe()),
                            None => s.trigger.describe(),
                        }),
                        enabled: s.enabled,
                        running: self.running.contains(&format!("{}/{}", game.name, s.file)),
                        glow: self.glow.contains_key(&format!("{}/{}", game.name, s.file)),
                        active_now: false,
                        expanded: false,
                        selected: self.sel_game == Some(gi) && self.sel_script == Some(si),
                    });
                }
            }
        }
        sync_vec(&self.tree, rows);

        g.set_searching(!q.is_empty());
        g.set_macros_enabled(self.lib.config.macros_enabled);
        g.set_simulate(self.lib.config.simulate);
        g.set_log_open(self.log_open);
        g.set_stop_key_name(ss(self.lib.config.stop_record_key.name()));
        g.set_opt_mouse(self.opt_mouse);
        g.set_opt_moves(self.opt_moves);

        // Juego seleccionado.
        let game = self.sel_game.filter(|gi| *gi < self.lib.games.len());
        g.set_has_game(game.is_some());
        if let Some(gi) = game {
            let gm = &self.lib.games[gi];
            g.set_game_name(ss(&gm.name));
            g.set_game_mode(match gm.config.mode {
                GameMode::Always => 0,
                GameMode::Foreground => 1,
                GameMode::Off => 2,
            });
            if g.get_game_exe().as_str() != gm.config.exe {
                g.set_game_exe(ss(&gm.config.exe));
            }
            g.set_game_active_now(self.game_active(gi));
            let sm = &gm.config.stick_mouse;
            g.set_sm_on(sm.enabled);
            g.set_game_light(
                gm.config
                    .light
                    .and_then(|l| LIGHT_PRESETS.iter().position(|p| *p == l))
                    .map_or(-1, |i| i as i32),
            );
            let preset = |p: TriggerPreset| {
                TriggerPreset::ALL.iter().position(|x| *x == p).unwrap_or(0) as i32
            };
            let ad = gm.config.adaptive;
            g.set_game_l2(preset(ad.l2));
            g.set_game_r2(preset(ad.r2));
            g.set_game_l2_start(ad.l2_custom.start as i32);
            g.set_game_l2_force(ad.l2_custom.strength as i32);
            g.set_game_r2_start(ad.r2_custom.start as i32);
            g.set_game_r2_force(ad.r2_custom.strength as i32);
            g.set_game_light_mode(
                LightMode::ALL
                    .iter()
                    .position(|m| *m == gm.config.light_mode)
                    .unwrap_or(0) as i32,
            );
            let gy = gm.config.gyro_mouse;
            g.set_gy_on(gy.enabled);
            g.set_gy_speed(gy.speed.round() as i32);
            g.set_gy_invert(gy.invert_y);
            let profiles = &gm.config.profiles;
            sync_vec(&self.game_profiles, profiles.iter().map(ss).collect());
            g.set_game_profile_active(if profiles.is_empty() {
                -1
            } else {
                self.active_profiles.get(&gm.name).copied().unwrap_or(0) as i32
            });
            sync_vec(
                &self.profile_names,
                std::iter::once(ss("Todos los perfiles"))
                    .chain(profiles.iter().map(ss))
                    .collect(),
            );
            sync_vec(
                &self.profile_targets,
                [ss("Siguiente perfil"), ss("Perfil anterior")]
                    .into_iter()
                    .chain(profiles.iter().map(|p| ss(format!("Perfil: {p}"))))
                    .collect(),
            );
            g.set_gy_act(
                GYRO_ACTIVATIONS
                    .iter()
                    .position(|a| *a == gy.activation)
                    .unwrap_or(0) as i32,
            );
            g.set_sm_right(sm.stick == Stick::Right);
            g.set_sm_speed(sm.speed.round() as i32);
            g.set_sm_dead((sm.deadzone * 100.0).round() as i32);
            g.set_sm_curve(if sm.curve < 1.5 {
                0
            } else if sm.curve < 2.5 {
                1
            } else {
                2
            });
            g.set_detect_text(match self.detect {
                Some((dg, t)) if dg == gi => ss(format!(
                    "Cambia al juego... {:.0}",
                    (5.0 - t.elapsed().as_secs_f32()).max(0.0).ceil()
                )),
                _ => ss(""),
            });
        }

        // Script seleccionado.
        let cur = self.cur();
        g.set_has_script(cur.is_some());
        let mut sel = vec![false; Button::ALL.len()];
        if let Some((gi, si)) = cur {
            let key = format!(
                "{}/{}",
                self.lib.games[gi].name, self.lib.games[gi].scripts[si].file
            );
            let s = &self.lib.games[gi].scripts[si];
            if g.get_s_name().as_str() != s.name {
                g.set_s_name(ss(&s.name));
            }
            g.set_s_enabled(s.enabled);
            g.set_trig_kind(trig_index(&s.trigger));
            g.set_trig_desc(ss(s.trigger.describe()));
            g.set_s_profile(
                s.profile
                    .as_ref()
                    .and_then(|p| {
                        self.lib.games[gi]
                            .config
                            .profiles
                            .iter()
                            .position(|x| x == p)
                    })
                    .map_or(0, |i| i as i32 + 1),
            );
            g.set_s_layer(
                s.layer
                    .and_then(|b| Button::ALL.iter().position(|x| *x == b))
                    .map_or(0, |i| i as i32 + 1),
            );
            for b in selected_buttons(&s.trigger) {
                sel[b as usize] = true;
            }
            match &s.trigger {
                TriggerKind::Hold { ms, .. } => g.set_hold_ms(*ms as i32),
                TriggerKind::Tap { max_ms, .. } => g.set_tap_ms(*max_ms as i32),
                TriggerKind::Touch { gesture } => g.set_gesture(
                    TouchGesture::ALL
                        .iter()
                        .position(|x| x == gesture)
                        .unwrap_or(0) as i32,
                ),
                TriggerKind::Motion { gesture } => g.set_gesture(
                    MotionGesture::ALL
                        .iter()
                        .position(|x| x == gesture)
                        .unwrap_or(0) as i32,
                ),
                TriggerKind::DoubleTap { max_gap_ms, .. }
                | TriggerKind::Sequence { max_gap_ms, .. } => g.set_gap_ms(*max_gap_ms as i32),
                TriggerKind::Stick {
                    stick,
                    dir,
                    min_mag,
                } => {
                    g.set_stick_right(*stick == Stick::Right);
                    g.set_stick_dir(DIRS.iter().position(|d| d == dir).unwrap_or(0) as i32);
                    if (g.get_stick_mag() - *min_mag).abs() > 0.001 {
                        g.set_stick_mag(*min_mag);
                    }
                }
                TriggerKind::Trigger { trigger, threshold } => {
                    g.set_trig_r2(*trigger == Trigger::R2);
                    if g.get_threshold().round() as u8 != *threshold {
                        g.set_threshold(*threshold as f32);
                    }
                }
                _ => {}
            }
            g.set_run_mode(match s.run_mode {
                RunMode::Once => 0,
                RunMode::RepeatWhileHeld => 1,
                RunMode::Toggle => 2,
                RunMode::Cycle => 3,
            });
            g.set_cancel_release(s.cancel_on_release);
            let capturing = match self.capture {
                Some(Capture::Step(cg, cs, i)) if cg == gi && cs == si => Some(i),
                _ => None,
            };
            // Numero de opcion que empieza en cada separador del modo Ciclo.
            let mut option = 1;
            let rows: Vec<StepRow> = s
                .steps
                .iter()
                .enumerate()
                .map(|(i, st)| {
                    if st.action == Action::CycleOption {
                        option += 1;
                    }
                    step_row(
                        st,
                        capturing == Some(i),
                        option,
                        &self.lib.games[gi].config.profiles,
                    )
                })
                .collect();
            sync_vec(&self.steps, rows);
            g.set_total_text(ss(format!(
                "{} pasos - {} ms en total",
                s.steps.len(),
                total_ms(&s.steps)
            )));
            g.set_running_now(self.running.contains(&key));
            g.set_conflict_text(ss(conflict_text(&self.lib.games[gi].scripts, si)));
            let tl = engine::timeline(&s.steps);
            g.set_tl_total(tl.total.min(i32::MAX as u64) as i32);
            sync_vec(
                &self.tl_bars,
                tl.bars
                    .iter()
                    .map(|b| TlBar {
                        row: b.row as i32,
                        start: b.start as i32,
                        dur: b.dur as i32,
                        step: b.step as i32,
                        label: ss(&tl.rows[b.row]),
                    })
                    .collect(),
            );
            sync_vec(&self.tl_rows, tl.rows.into_iter().map(ss).collect());
            // El paso marcado desde la linea de tiempo es de este script.
            if self.hl_for != Some((gi, si)) {
                self.hl_for = Some((gi, si));
                g.set_hl_step(-1);
            }
        } else {
            sync_vec(&self.steps, Vec::new());
            sync_vec(&self.tl_bars, Vec::new());
            sync_vec(&self.tl_rows, Vec::new());
            self.hl_for = None;
        }
        sync_vec(&self.selected_buttons, sel);

        self.refresh_dialog(ui);
        self.refresh_toast(ui);
    }

    fn refresh_dialog(&mut self, ui: &AppWindow) {
        let g = ui.global::<App>();
        let stop = self.lib.config.stop_record_key.name();
        let (title, text) = match &self.dialog {
            Dialog::None => (String::new(), String::new()),
            Dialog::Confirm(Delete::Game(gi)) => {
                let name = self.lib.games.get(*gi).map_or("", |g| g.name.as_str());
                let n = self.lib.games.get(*gi).map_or(0, |g| g.scripts.len());
                (
                    "Borrar juego".into(),
                    if n == 0 {
                        format!("Se manda \"{name}\" a la Papelera. Lo podes restaurar desde ahi durante 7 dias.")
                    } else {
                        format!(
                            "Se manda \"{name}\" a la Papelera con sus {n} scripts. Lo podes restaurar desde ahi durante 7 dias.\n\nPara confirmar, escribi el nombre del juego:"
                        )
                    },
                )
            }
            Dialog::Confirm(Delete::Script(gi, si)) => (
                "Borrar script".into(),
                format!(
                    "Se manda \"{}\" a la Papelera. Lo podes restaurar desde ahi durante 7 dias.",
                    self.lib.games.get(*gi).and_then(|g| g.scripts.get(*si)).map_or("", |s| s.name.as_str())
                ),
            ),
            Dialog::Countdown(t, _, _) => (
                "Probar script".into(),
                format!(
                    "Cambia a la ventana donde quieras probar. Empieza en {:.1} s.",
                    (3.0 - t.elapsed().as_secs_f32()).max(0.0)
                ),
            ),
            Dialog::Testing(_) => ("Probando...".into(), "La secuencia se esta ejecutando.".into()),
            Dialog::RecKb(..) => (
                "Grabando teclado".into(),
                format!(
                    "Cambia a la ventana que quieras y toca las teclas. Presiona {stop} para terminar.\nEventos grabados: {}",
                    recorder::hook_event_count()
                ),
            ),
            Dialog::RecPad(..) => (
                "Grabando el mando".into(),
                format!(
                    "Presiona la secuencia en el DualSense con los tiempos que quieras (tambien se graban las direcciones de los sticks).\nEventos grabados: {}",
                    self.pad_rec.lock().unwrap().as_ref().map_or(0, |r| r.events.len())
                ),
            ),
            Dialog::Mapping(_) => (
                "Asignar teclas".into(),
                "Toca cada entrada grabada para elegir que tecla o boton del raton manda.".into(),
            ),
            Dialog::Result(_, _, steps) => (
                "Grabacion lista".into(),
                format!("Se grabaron {} pasos ({} ms).", steps.len(), total_ms(steps)),
            ),
            Dialog::NewGame => ("Nuevo juego".into(), "Se crea una carpeta para sus scripts.".into()),
            Dialog::RenameGame(_) => ("Renombrar juego".into(), String::new()),
            Dialog::ProfileName(_, None) => (
                "Nuevo perfil".into(),
                "Por ejemplo: A pie, En auto, Menu.".into(),
            ),
            Dialog::ProfileName(_, Some(_)) => ("Renombrar perfil".into(), String::new()),
            Dialog::Trash(items) => (
                "Papelera".into(),
                if items.is_empty() {
                    "Esta vacia. Lo que borres queda aca 7 dias por si te arrepentis.".into()
                } else {
                    "Lo borrado queda aca 7 dias. Restaurar lo devuelve a su lugar sin pisar nada.".into()
                },
            ),
            Dialog::Calibration => (
                "Zonas muertas".into(),
                "Mueve los sticks y aprieta los gatillos: el punto gris es lo que manda el mando y el de color lo que usan las macros. Sube la zona muerta si un stick se mueve solo.".into(),
            ),
            Dialog::ImportChoice(f, _) => (
                "Importar juego".into(),
                format!(
                    "Ya tenes un juego llamado \"{}\". Podes agregarle los {} scripts del archivo (los nombres repetidos quedan con (2)) o crear un juego nuevo aparte.",
                    f.game.as_ref().map_or("", |g| g.name.as_str()),
                    f.scripts.len()
                ),
            ),
            Dialog::Settings => ("Ajustes".into(), String::new()),
            Dialog::Templates => (
                "Plantillas".into(),
                "Reemplazan los pasos y el modo de ejecucion del script. La tecla se toma del primer paso de tecla (o E).".into(),
            ),
        };
        if let Some(text) = self.dialog_input.take() {
            g.set_dialog_input(ss(text));
        }
        let code = self.dialog.code();
        g.set_dialog_open(code != 0);
        if code != 0 {
            g.set_dialog(code);
            g.set_dialog_title(ss(title));
            g.set_dialog_text(ss(text));
        }
        if let Dialog::ImportChoice(_, gi) = &self.dialog {
            g.set_import_target(ss(&self.lib.games[*gi].name));
        }
        if let Dialog::Settings = self.dialog {
            sync_vec(&self.settings, self.setting_rows());
            let o = self.lib.config.overlay;
            g.set_ov_on(o.enabled);
            g.set_ov_corner(
                crate::overlay::Corner::ALL
                    .iter()
                    .position(|c| *c == o.corner)
                    .unwrap_or(1) as i32,
            );
            g.set_ov_fire(o.on_fire);
            g.set_ov_loop(o.on_loop);
            g.set_ov_profile(o.on_profile);
        }
        if let Dialog::Mapping(m) = &self.dialog {
            let rows = m
                .inputs
                .iter()
                .zip(&m.targets)
                .map(|(i, t)| MapRow {
                    input: ss(i.label()),
                    target: ss(target_label(*t)),
                })
                .collect();
            sync_vec(&self.mapping, rows);
        }
        g.set_picker_open(self.picker.is_some());
        g.set_picker_allow_mouse(matches!(self.picker, Some(PickFor::Map(_))));
        g.set_picker_capturing(self.capture == Some(Capture::Picker));
    }

    /// Barra de "Deshacer": el ultimo borrado y cuanto tiempo le queda.
    /// Pregunta donde guardar y escribe el archivo .dsmacros.
    fn export_to(&mut self, name: &str, file: &crate::script::ExportFile) {
        let Some(path) = crate::filedialog::save(
            "Exportar",
            name,
            "DualSense Macros",
            crate::script::EXPORT_EXT,
        ) else {
            return;
        };
        match crate::script::write_export(&path, file) {
            Ok(()) => self.toast(
                format!(
                    "Exportado: {}",
                    path.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into())
                ),
                false,
            ),
            Err(e) => self.toast(format!("No se pudo guardar: {e}"), true),
        }
    }

    fn import_into(&mut self, gi: usize, scripts: Vec<Script>) {
        let r = self.lib.import_scripts(gi, scripts);
        if let Some(n) = self.report(r) {
            self.select_game(gi);
            self.expanded.insert(self.lib.games[gi].name.clone());
            self.sync_engine();
            self.toast(
                format!("Se importaron {n} scripts en {}", self.lib.games[gi].name),
                false,
            );
        }
    }

    fn import_new_game(&mut self, file: crate::script::ExportFile) {
        let r = self.lib.import_game(file);
        if let Some(gi) = self.report(r) {
            self.select_game(gi);
            self.expanded.insert(self.lib.games[gi].name.clone());
            self.sync_engine();
            self.toast(
                format!("Juego importado: {}", self.lib.games[gi].name),
                false,
            );
        }
    }

    /// Nombre del perfil activo de un juego (si tiene perfiles).
    fn active_profile(&self, gi: usize) -> Option<&str> {
        let g = &self.lib.games[gi];
        if g.config.profiles.is_empty() {
            return None;
        }
        let i = self.active_profiles.get(&g.name).copied().unwrap_or(0);
        g.config.profiles.get(i).map(String::as_str)
    }

    /// Cambia el nombre de un perfil (o lo borra con `None`) en el juego y en sus scripts.
    fn change_profile(&mut self, gi: usize, pi: usize, new: Option<String>) {
        let Some(old) = self.lib.games[gi].config.profiles.get(pi).cloned() else {
            return;
        };
        match &new {
            Some(n) => self.lib.games[gi].config.profiles[pi] = n.clone(),
            None => {
                self.lib.games[gi].config.profiles.remove(pi);
            }
        }
        let r = self.lib.save_game_config(gi);
        self.report(r);
        for si in 0..self.lib.games[gi].scripts.len() {
            let s = &mut self.lib.games[gi].scripts[si];
            let mut changed = false;
            if s.profile.as_deref() == Some(old.as_str()) {
                s.profile = new.clone();
                changed = true;
            }
            for st in &mut s.steps {
                if let Action::Profile {
                    target: ProfileTarget::Named(n),
                } = &mut st.action
                {
                    if *n == old {
                        match &new {
                            Some(x) => *n = x.clone(),
                            None => {
                                st.action = Action::Profile {
                                    target: ProfileTarget::Next,
                                }
                            }
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                let r = self.lib.save_script(gi, si);
                self.report(r);
            }
        }
        self.sync_engine();
    }

    /// Busca un script por su clave "Juego/archivo".
    fn find_key(&self, key: &str) -> Option<(usize, usize)> {
        self.lib.games.iter().enumerate().find_map(|(gi, g)| {
            g.scripts
                .iter()
                .position(|s| format!("{}/{}", g.name, s.file) == key)
                .map(|si| (gi, si))
        })
    }

    /// Ilumina los scripts recien disparados y muestra los choques. Devuelve si hay que redibujar la lista.
    fn tick_fired(&mut self, ui: &AppWindow) -> bool {
        let g = ui.global::<App>();
        let (fired, clash): (Vec<(u64, String)>, _) = match self.status.lock() {
            Ok(st) => (
                st.fired
                    .iter()
                    .filter(|(n, _)| *n > self.fire_seen)
                    .cloned()
                    .collect(),
                st.clash.clone(),
            ),
            Err(_) => return false,
        };
        let mut changed = false;
        let now = Instant::now();
        for (n, key) in fired {
            self.fire_seen = self.fire_seen.max(n);
            changed |= self.glow.insert(key, now).is_none();
        }
        let before = self.glow.len();
        self.glow.retain(|_, t| t.elapsed() < GLOW_TIME);
        changed |= self.glow.len() != before;

        if let Some((n, keys)) = clash {
            if n > self.clash_seen {
                self.clash_seen = n;
                let found: Vec<(usize, usize)> =
                    keys.iter().filter_map(|k| self.find_key(k)).collect();
                if found.len() >= 2 {
                    self.clash = Some((now, found));
                }
            }
        }
        if self
            .clash
            .as_ref()
            .is_some_and(|(t, _)| t.elapsed() > CLASH_TIME)
        {
            self.clash = None;
        }
        match &self.clash {
            Some((_, found)) => {
                let name = |(gi, si): (usize, usize)| self.lib.games[gi].scripts[si].name.clone();
                let extra = found.len().saturating_sub(2);
                let text = if extra > 0 {
                    format!("Chocan: {} y {} (+{extra})", name(found[0]), name(found[1]))
                } else {
                    format!("Chocan: {} y {}", name(found[0]), name(found[1]))
                };
                g.set_clash_text(ss(text));
                g.set_clash_a(ss(name(found[0])));
                g.set_clash_b(ss(name(found[1])));
                g.set_clash_visible(true);
            }
            None => {
                if g.get_clash_visible() {
                    g.set_clash_visible(false);
                }
            }
        }
        changed
    }

    fn refresh_undo(&mut self, ui: &AppWindow) {
        let g = ui.global::<App>();
        self.undo.retain(|(_, t)| t.elapsed() < UNDO_TIME);
        match self.undo.last() {
            Some((t, at)) => {
                let more = self.undo.len() - 1;
                let text = if more > 0 {
                    format!("{} (y {more} mas)", t.describe())
                } else {
                    t.describe()
                };
                let left = UNDO_TIME.saturating_sub(at.elapsed());
                g.set_undo_text(ss(text));
                g.set_undo_progress(left.as_secs_f32() / UNDO_TIME.as_secs_f32());
                g.set_undo_secs(left.as_secs_f32().ceil() as i32);
                g.set_undo_visible(true);
            }
            None => {
                if g.get_undo_visible() {
                    g.set_undo_visible(false);
                }
            }
        }
    }

    /// Devuelve el ultimo borrado a su lugar y lo deja seleccionado.
    fn undo_last(&mut self) {
        let Some((t, _)) = self.undo.pop() else {
            return;
        };
        self.restore_item(&t);
    }

    /// Devuelve algo de la papelera a su lugar y lo deja elegido.
    fn restore_item(&mut self, t: &Trashed) {
        // Si tambien estaba en la barra de Deshacer, ya no hace falta ahi.
        self.undo.retain(|(u, _)| u != t);
        let r = self.lib.restore(t);
        if let Some((game, file)) = self.report(r) {
            self.sel_game = None;
            self.sel_script = None;
            if let Some(gi) = self.lib.games.iter().position(|g| g.name == game) {
                self.select_game(gi);
                self.sel_script =
                    file.and_then(|f| self.lib.games[gi].scripts.iter().position(|s| s.file == f));
            }
            self.sync_engine();
            self.toast(
                match t {
                    Trashed::Game { .. } => "Juego recuperado",
                    Trashed::Script { .. } => "Script recuperado",
                },
                false,
            );
        }
    }

    /// Filas de la Papelera para la interfaz.
    fn trash_rows(items: &[TrashEntry]) -> Vec<TrashRow> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        items
            .iter()
            .map(|e| {
                let mins = (now.saturating_sub(e.stamp) / 60_000) as u64;
                let ago = match mins {
                    0 => "recien".to_string(),
                    1..=59 => format!("hace {mins} min"),
                    60..=1439 => format!("hace {} h", mins / 60),
                    _ => format!("hace {} dias", mins / 1440),
                };
                let left = 7u64.saturating_sub(mins / 1440).max(1);
                let left = if left == 1 {
                    "queda 1 dia".to_string()
                } else {
                    format!("quedan {left} dias")
                };
                let (title, detail, game) = match &e.item {
                    Trashed::Game { name, .. } => (
                        name.clone(),
                        format!(
                            "Juego con {} script{} - borrado {ago} - {left}",
                            e.scripts,
                            if e.scripts == 1 { "" } else { "s" }
                        ),
                        true,
                    ),
                    Trashed::Script { game, name, .. } => (
                        name.clone(),
                        format!("Script de {game} - borrado {ago} - {left}"),
                        false,
                    ),
                };
                TrashRow {
                    title: ss(title),
                    detail: ss(detail),
                    game,
                }
            })
            .collect()
    }

    fn refresh_toast(&mut self, ui: &AppWindow) {
        let g = ui.global::<App>();
        match &self.toast {
            Some((text, error, t)) if t.elapsed() < Duration::from_millis(2600) => {
                g.set_toast_text(ss(text));
                g.set_toast_error(*error);
                g.set_toast_visible(true);
            }
            _ => g.set_toast_visible(false),
        }
    }

    /// Lo que se revisa periodicamente. Devuelve `true` si hay que refrescar todo.
    /// Cuenta regresiva de "Tomar color": a los 3 s guarda el punto del cursor y su color.
    fn tick_color_pick(&mut self) -> bool {
        let Some((i, t0)) = self.color_pick else {
            return false;
        };
        let left = COLOR_PICK_SECS.saturating_sub(t0.elapsed().as_secs());
        if left > 0 {
            self.toast(
                format!("Pone el raton sobre el punto a vigilar... {left}"),
                false,
            );
            return true;
        }
        self.color_pick = None;
        let (x, y) = crate::output::cursor_pos();
        let Some(rgb) = crate::output::pixel(x, y) else {
            self.toast("No se pudo leer el color de la pantalla", true);
            return true;
        };
        self.edit_step(i, |st| {
            if let Action::WaitUntil { cond, .. } = &mut st.action {
                let (tolerance, appear) = match *cond {
                    WaitCond::Pixel {
                        tolerance, appear, ..
                    } => (tolerance, appear),
                    _ => (20, true),
                };
                *cond = WaitCond::Pixel {
                    x,
                    y,
                    rgb,
                    tolerance,
                    appear,
                };
            }
        });
        self.toast(
            format!(
                "Color tomado en {x}, {y}: #{:02X}{:02X}{:02X}",
                rgb[0], rgb[1], rgb[2]
            ),
            false,
        );
        true
    }

    fn stop_seq_rec(&mut self) {
        if self.seq_rec.take().is_some() {
            let _ = self.tx.send(EngineMsg::Paused(false));
        }
    }

    /// Agrega a la secuencia los botones que se acaban de apretar. Termina sola
    /// despues de 1,5 s sin botones nuevos (o 10 s en total).
    fn tick_seq_rec(&mut self, pad: &PadState) -> bool {
        let Some((start, last, prev)) = self.seq_rec else {
            return false;
        };
        // Si se cambio de script o de tipo de disparador, se deja de grabar.
        let is_seq = matches!(
            self.cur()
                .map(|(gi, si)| &self.lib.games[gi].scripts[si].trigger),
            Some(TriggerKind::Sequence { .. })
        );
        if !is_seq {
            self.stop_seq_rec();
            return true;
        }
        let newly: Vec<Button> = crate::pad::Buttons(pad.buttons.0 & !prev.0)
            .iter()
            .collect();
        let mut last = last;
        if !newly.is_empty() {
            last = Instant::now();
            self.edit(|s| {
                if let TriggerKind::Sequence { buttons, .. } = &mut s.trigger {
                    buttons.extend(newly);
                }
            });
        }
        let has_any = matches!(
            self.cur().map(|(gi, si)| &self.lib.games[gi].scripts[si].trigger),
            Some(TriggerKind::Sequence { buttons, .. }) if !buttons.is_empty()
        );
        if (has_any && last.elapsed() > Duration::from_millis(1500))
            || start.elapsed() > Duration::from_secs(10)
        {
            self.stop_seq_rec();
        } else {
            self.seq_rec = Some((start, last, pad.buttons));
        }
        true
    }

    fn tick(&mut self, ui: &AppWindow) -> bool {
        let g = ui.global::<App>();
        let mut dirty = false;

        let (conn, pad, fg, blocked) = {
            let s = self.shared.lock().unwrap();
            (s.conn, s.pad, s.fg_exe.clone(), s.fg_blocked)
        };
        g.set_conn_ok(conn != Connection::Disconnected);
        g.set_conn_text(ss(match conn {
            Connection::Disconnected => "DualSense desconectado".to_string(),
            c => format!("DualSense - {}", c.label()),
        }));
        g.set_battery(ss(pad.battery.map(|b| format!("{b}%")).unwrap_or_default()));
        if let (true, Dialog::Trash(items)) = (std::mem::take(&mut self.trash_dirty), &self.dialog)
        {
            // Solo al abrir o restaurar: rehacer la lista en cada refresco borraria los clics.
            let shown = &items[..items.len().min(TRASH_SHOWN)];
            g.set_trash_items(ModelRc::from(Rc::new(VecModel::from(Self::trash_rows(
                shown,
            )))));
            g.set_trash_more((items.len() - shown.len()) as i32);
        }
        g.set_confirm_name(ss(match &self.dialog {
            Dialog::Confirm(Delete::Game(gi)) => self
                .lib
                .games
                .get(*gi)
                .filter(|g| !g.scripts.is_empty())
                .map_or(String::new(), |g| g.name.clone()),
            _ => String::new(),
        }));
        if let Dialog::Calibration = self.dialog {
            let dz = self.lib.config.deadzones;
            let fixed = dz.apply(&pad);
            // Coordenadas de pantalla: -1..1 con y hacia abajo.
            let norm = |v: u8| (v as f32 - 128.0) / 127.0;
            g.set_cal_raw(ModelRc::from(Rc::new(VecModel::from(vec![
                norm(pad.lx),
                norm(pad.ly),
                norm(pad.rx),
                norm(pad.ry),
                pad.l2 as f32 / 255.0,
                pad.r2 as f32 / 255.0,
            ]))));
            g.set_cal_fixed(ModelRc::from(Rc::new(VecModel::from(vec![
                norm(fixed.lx),
                norm(fixed.ly),
                norm(fixed.rx),
                norm(fixed.ry),
                fixed.l2 as f32 / 255.0,
                fixed.r2 as f32 / 255.0,
            ]))));
            g.set_dz_values(ModelRc::from(Rc::new(VecModel::from(vec![
                dz.stick_l as i32,
                dz.stick_r as i32,
                dz.l2 as i32,
                dz.r2 as i32,
            ]))));
        }
        g.set_fg_exe(ss(&fg));
        g.set_fg_blocked(blocked);
        if fg != self.fg_exe {
            self.fg_exe = fg;
            dirty = true;
        }
        let pressed: Vec<bool> = Button::ALL.iter().map(|b| pad.buttons.has(*b)).collect();
        sync_vec(&self.pressed, pressed);
        g.set_seq_recording(self.seq_rec.is_some());
        if self.tick_seq_rec(&pad) {
            dirty = true;
        }
        if self.tick_color_pick() {
            dirty = true;
        }
        let (lx, ly) = pad.stick(Stick::Left);
        let (rx, ry) = pad.stick(Stick::Right);
        g.set_lx(lx);
        g.set_ly(ly);
        g.set_rx(rx);
        g.set_ry(ry);
        g.set_l2(pad.l2 as f32 / 255.0);
        g.set_r2(pad.r2 as f32 / 255.0);
        let touches: Vec<TouchPoint> = pad
            .touch
            .iter()
            .flatten()
            .map(|(x, y)| TouchPoint {
                x: (*x as f32 / TOUCH_W as f32).clamp(0.0, 1.0),
                y: (*y as f32 / TOUCH_H as f32).clamp(0.0, 1.0),
            })
            .collect();
        if self.touches.row_count() != touches.len()
            || touches
                .iter()
                .enumerate()
                .any(|(i, t)| self.touches.row_data(i).as_ref() != Some(t))
        {
            self.touches.set_vec(touches);
        }
        let matching = match self
            .cur()
            .map(|(gi, si)| &self.lib.games[gi].scripts[si].trigger)
        {
            Some(TriggerKind::Stick {
                stick,
                dir,
                min_mag,
            }) => pad.stick_dir(*stick, *min_mag) == Some(*dir),
            _ => false,
        };
        g.set_stick_matching(matching);

        // Scripts en ejecucion.
        let (running, estops, profiles) = self
            .status
            .lock()
            .map(|s| (s.running.clone(), s.estops, s.profiles.clone()))
            .unwrap_or_default();
        if profiles != self.active_profiles {
            self.active_profiles = profiles;
            dirty = true;
        }
        if self.log_open {
            self.refresh_log();
        }
        if estops != self.estops_seen {
            self.estops_seen = estops;
            self.toast("Parada de emergencia: se cortaron todas las macros", true);
        }
        if running != self.running {
            self.running = running;
            dirty = true;
        }

        // Captura de tecla terminada.
        if let Some(c) = self.capture {
            if recorder::hook_finished() {
                let key = recorder::hook_stop().and_then(|r| r.captured);
                self.capture = None;
                if let Some(k) = key {
                    match c {
                        Capture::Step(gi, si, i) => {
                            if self.cur() == Some((gi, si)) {
                                self.edit_step(i, |st| match &mut st.action {
                                    Action::KeyTap { key, .. }
                                    | Action::KeyDown { key }
                                    | Action::KeyUp { key } => *key = k,
                                    _ => {}
                                });
                            }
                        }
                        Capture::Picker => self.apply_picked(Target::Key(k)),
                    }
                    self.toast(format!("Tecla {}", k.name()), false);
                }
                dirty = true;
            }
        }

        // Dialogos con tiempo.
        match &self.dialog {
            Dialog::Countdown(t, name, steps) => {
                if t.elapsed() >= Duration::from_secs(3) {
                    let ctx = engine::RunCtx {
                        name: format!("{name} (prueba)"),
                        status: Some(self.status.clone()),
                        simulate: self.lib.config.simulate,
                        pad: Some({
                            let shared = self.shared.clone();
                            Arc::new(move || shared.lock().map(|s| s.pad).unwrap_or_default())
                        }),
                        // La prueba no cambia el perfil del juego.
                        profile: None,
                    };
                    let flags = engine::spawn_run(steps.clone(), false, ctx);
                    self.dialog = Dialog::Testing(flags);
                }
                dirty = true;
            }
            Dialog::Testing(flags) => {
                if flags.done.load(Ordering::Relaxed) {
                    self.dialog = Dialog::None;
                    dirty = true;
                }
            }
            Dialog::RecKb(..) => {
                if recorder::hook_finished() {
                    self.finish_kb_recording();
                }
                dirty = true;
            }
            Dialog::RecPad(..) => dirty = true,
            _ => {}
        }

        // Deteccion del ejecutable.
        if let Some((gi, t)) = self.detect {
            if t.elapsed() >= Duration::from_secs(5) {
                self.detect = None;
                let exe = self.fg_exe.clone();
                if gi < self.lib.games.len() && !exe.is_empty() {
                    self.lib.games[gi].config.exe = exe.clone();
                    let r = self.lib.save_game_config(gi);
                    self.report(r);
                    self.sync_engine();
                    self.toast(format!("Ejecutable detectado: {exe}"), false);
                }
            }
            dirty = true;
        }

        self.refresh_undo(ui);
        if self.tick_fired(ui) {
            dirty = true;
        }

        if self.toast.is_some() {
            if self
                .toast
                .as_ref()
                .is_some_and(|(_, _, t)| t.elapsed() > Duration::from_secs(4))
            {
                self.toast = None;
            }
            self.refresh_toast(ui);
        }
        dirty
    }
}

macro_rules! on {
    ($ui:expr, $ctl:expr, $name:ident, |$c:ident $(, $a:ident)*| $body:block) => {{
        let ctl = $ctl.clone();
        let weak = $ui.as_weak();
        $ui.global::<App>().$name(move |$($a),*| {
            let Some(ui) = weak.upgrade() else { return };
            let Ok(mut guard) = ctl.try_borrow_mut() else { return };
            let $c: &mut Ctl = &mut guard;
            $body
            $c.refresh(&ui);
        });
    }};
}

/// Crea la ventana, conecta los callbacks y la ejecuta hasta que se cierre.
pub fn run(
    lib: Library,
    tx: Sender<EngineMsg>,
    shared: Arc<Mutex<Shared>>,
    status: Arc<Mutex<EngineStatus>>,
    pad_rec: Arc<Mutex<Option<PadRecorder>>>,
    start_minimized: bool,
) -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let macros_on = Arc::new(AtomicBool::new(lib.config.macros_enabled));
    let (tray_tx, tray_rx) = std::sync::mpsc::channel();
    tray::spawn(tray_tx, macros_on.clone());
    engine::send_scripts(&tx, &lib);
    let _ = tx.send(EngineMsg::Settings(engine_settings(&lib.config)));

    let ctl = Rc::new(RefCell::new(Ctl {
        sel_game: if lib.games.is_empty() { None } else { Some(0) },
        expanded: lib
            .games
            .first()
            .map(|g| g.name.clone())
            .into_iter()
            .collect(),
        lib,
        tx,
        shared,
        status,
        pad_rec,
        sel_script: None,
        dialog: Dialog::None,
        picker: None,
        capture: None,
        detect: None,
        opt_mouse: false,
        opt_moves: false,
        toast: None,
        undo: Vec::new(),
        running: HashSet::new(),
        estops_seen: 0,
        log_seen: u64::MAX,
        log_open: false,
        fg_exe: String::new(),
        dialog_input: None,
        trash_dirty: false,
        tree: Rc::new(VecModel::default()),
        steps: Rc::new(VecModel::default()),
        tl_bars: Rc::new(VecModel::default()),
        tl_rows: Rc::new(VecModel::default()),
        hl_for: None,
        pressed: Rc::new(VecModel::from(vec![false; Button::ALL.len()])),
        selected_buttons: Rc::new(VecModel::from(vec![false; Button::ALL.len()])),
        mapping: Rc::new(VecModel::default()),
        settings: Rc::new(VecModel::default()),
        log: Rc::new(VecModel::default()),
        tray_rx,
        macros_on,
        tray_hint_shown: false,
        touches: Rc::new(VecModel::default()),
        seq_rec: None,
        color_pick: None,
        fire_seen: 0,
        glow: HashMap::new(),
        clash_seen: 0,
        clash: None,
        history: Vec::new(),
        search: String::new(),
        active_profiles: HashMap::new(),
        game_profiles: Rc::new(VecModel::default()),
        profile_names: Rc::new(VecModel::default()),
        profile_targets: Rc::new(VecModel::default()),
    }));

    {
        let c = ctl.borrow();
        let g = ui.global::<App>();
        g.set_tree(ModelRc::from(c.tree.clone()));
        g.set_steps(ModelRc::from(c.steps.clone()));
        g.set_tl_bars(ModelRc::from(c.tl_bars.clone()));
        g.set_game_profiles(ModelRc::from(c.game_profiles.clone()));
        g.set_profile_names(ModelRc::from(c.profile_names.clone()));
        g.set_profile_targets(ModelRc::from(c.profile_targets.clone()));
        g.set_tl_rows(ModelRc::from(c.tl_rows.clone()));
        g.set_pressed(ModelRc::from(c.pressed.clone()));
        g.set_sel_buttons(ModelRc::from(c.selected_buttons.clone()));
        g.set_mapping(ModelRc::from(c.mapping.clone()));
        g.set_settings(ModelRc::from(c.settings.clone()));
        g.set_touches(ModelRc::from(c.touches.clone()));
        let templates: Vec<TemplateRow> = TEMPLATES
            .iter()
            .map(|(t, d)| TemplateRow {
                title: ss(t),
                detail: ss(d),
            })
            .collect();
        g.set_templates(ModelRc::from(Rc::new(VecModel::from(templates))));
        g.set_log(ModelRc::from(c.log.clone()));
        let keys: Vec<SharedString> = Key::all().iter().map(|k| ss(k.name())).collect();
        g.set_key_names(ModelRc::from(Rc::new(VecModel::from(keys))));
        let mice: Vec<SharedString> = MouseButton::ALL.iter().map(|b| ss(b.label())).collect();
        g.set_mouse_names(ModelRc::from(Rc::new(VecModel::from(mice))));
        let buttons: Vec<SharedString> = Button::ALL.iter().map(|b| ss(b.label())).collect();
        g.set_button_names(ModelRc::from(Rc::new(VecModel::from(buttons))));
        let layers: Vec<SharedString> = std::iter::once(ss("Sin capa"))
            .chain(Button::ALL.iter().map(|b| ss(b.label())))
            .collect();
        g.set_layer_names(ModelRc::from(Rc::new(VecModel::from(layers))));
        let presets: Vec<SharedString> = TriggerPreset::ALL.iter().map(|p| ss(p.label())).collect();
        g.set_trigger_presets(ModelRc::from(Rc::new(VecModel::from(presets))));
        let modes: Vec<SharedString> = LightMode::ALL.iter().map(|m| ss(m.label())).collect();
        g.set_light_modes(ModelRc::from(Rc::new(VecModel::from(modes))));
    }

    // --- Barra superior ---
    on!(ui, ctl, on_toggle_macros, |c, on| {
        c.set_macros(on);
    });
    on!(ui, ctl, on_open_settings, |c| {
        c.dialog = Dialog::Settings;
    });
    on!(ui, ctl, on_set_setting, |c, id, on| {
        c.set_setting(id.as_str(), on);
    });
    on!(ui, ctl, on_set_ov_corner, |c, i| {
        if let Some(&corner) = crate::overlay::Corner::ALL.get(i as usize) {
            c.lib.config.overlay.corner = corner;
            let r = c.lib.save_config();
            c.report(r);
            c.sync_settings();
            crate::overlay::show("Aviso en pantalla: aca aparece", corner);
        }
    });
    on!(ui, ctl, on_open_calibration, |c| {
        c.dialog = Dialog::Calibration;
    });
    on!(ui, ctl, on_set_deadzone, |c, which, v| {
        let v = v.clamp(0, crate::pad::DEADZONE_MAX as i32) as u8;
        let dz = &mut c.lib.config.deadzones;
        match which {
            0 => dz.stick_l = v,
            1 => dz.stick_r = v,
            2 => dz.l2 = v,
            _ => dz.r2 = v,
        }
        let r = c.lib.save_config();
        c.report(r);
        c.sync_settings();
    });
    on!(ui, ctl, on_test_overlay, |c| {
        crate::overlay::show(
            "Aviso de prueba: Bucle encendido",
            c.lib.config.overlay.corner,
        );
    });
    on!(ui, ctl, on_toggle_simulate, |c, on| {
        c.lib.config.simulate = on;
        let r = c.lib.save_config();
        c.report(r);
        c.sync_settings();
        c.toast(
            if on {
                "Modo simulacion: las macros no mandan teclas, solo se anotan en el registro"
            } else {
                "Modo simulacion apagado"
            },
            false,
        );
    });
    on!(ui, ctl, on_open_templates, |c| {
        if c.cur().is_some() {
            c.dialog = Dialog::Templates;
        }
    });
    on!(ui, ctl, on_apply_template, |c, i| {
        c.dialog = Dialog::None;
        c.edit(|s| apply_template(s, i as usize));
        c.toast(
            format!(
                "Plantilla \"{}\" aplicada",
                TEMPLATES[(i as usize).min(3)].0
            ),
            false,
        );
    });
    on!(ui, ctl, on_toggle_log, |c| {
        c.log_open = !c.log_open;
        c.log_seen = u64::MAX;
        if c.log_open {
            c.refresh_log();
        }
    });
    on!(ui, ctl, on_clear_log, |c| {
        if let Ok(mut st) = c.status.lock() {
            st.log.clear();
            st.log_seq += 1;
        }
        c.refresh_log();
    });
    on!(ui, ctl, on_stop_all, |c| {
        let _ = c.tx.send(EngineMsg::StopAll);
        c.toast("Se detuvieron todas las macros", false);
    });
    on!(ui, ctl, on_open_folder, |c| {
        let _ = std::process::Command::new("explorer")
            .arg(&c.lib.root)
            .spawn();
    });
    on!(ui, ctl, on_undo, |c| {
        c.undo_last();
    });
    on!(ui, ctl, on_pick_profile, |c, i| {
        if let Some(gi) = c.sel_game {
            let name = c.lib.games[gi].name.clone();
            let _ = c.tx.send(EngineMsg::SetProfile(name, i as usize));
        }
    });
    on!(ui, ctl, on_ask_add_profile, |c| {
        if let Some(gi) = c.sel_game {
            c.dialog_input = Some(String::new());
            c.dialog = Dialog::ProfileName(gi, None);
        }
    });
    on!(ui, ctl, on_ask_rename_profile, |c, i| {
        if let Some(gi) = c.sel_game {
            if let Some(p) = c.lib.games[gi].config.profiles.get(i as usize) {
                c.dialog_input = Some(p.clone());
                c.dialog = Dialog::ProfileName(gi, Some(i as usize));
            }
        }
    });
    on!(ui, ctl, on_delete_profile, |c, i| {
        if let Some(gi) = c.sel_game {
            c.change_profile(gi, i as usize, None);
            c.toast(
                "Perfil borrado: sus scripts ahora funcionan en todos los perfiles",
                false,
            );
        }
    });
    on!(ui, ctl, on_set_script_profile, |c, i| {
        let Some(gi) = c.sel_game else { return };
        let p = usize::try_from(i - 1)
            .ok()
            .and_then(|i| c.lib.games[gi].config.profiles.get(i).cloned());
        c.edit(|s| s.profile = p);
    });
    on!(ui, ctl, on_step_profile, |c, i, v| {
        let Some(gi) = c.sel_game else { return };
        let target = match v {
            0 => ProfileTarget::Next,
            1 => ProfileTarget::Prev,
            n => match c.lib.games[gi].config.profiles.get(n as usize - 2) {
                Some(p) => ProfileTarget::Named(p.clone()),
                None => return,
            },
        };
        c.edit_step(i as usize, |st| {
            if let Action::Profile { target: t } = &mut st.action {
                *t = target;
            }
        });
    });
    on!(ui, ctl, on_export_game, |c| {
        let Some(gi) = c.sel_game else { return };
        let name = format!("{}.{}", c.lib.games[gi].name, crate::script::EXPORT_EXT);
        let file = c.lib.export_game(gi);
        c.export_to(&name, &file);
    });
    on!(ui, ctl, on_export_script, |c| {
        let Some((gi, si)) = c.cur() else { return };
        let name = format!(
            "{}.{}",
            c.lib.games[gi].scripts[si]
                .name
                .replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_"),
            crate::script::EXPORT_EXT
        );
        let file = c.lib.export_script(gi, si);
        c.export_to(&name, &file);
    });
    on!(ui, ctl, on_import_file, |c| {
        let Some(path) = crate::filedialog::open(
            "Importar scripts",
            "DualSense Macros",
            crate::script::EXPORT_EXT,
        ) else {
            return;
        };
        let file = match crate::script::read_export(&path) {
            Ok(f) => f,
            Err(e) => {
                c.toast(format!("No se pudo leer el archivo: {e}"), true);
                return;
            }
        };
        match &file.game {
            Some(g) => match c.lib.games.iter().position(|x| x.name == g.name) {
                Some(existing) => c.dialog = Dialog::ImportChoice(Box::new(file), existing),
                None => c.import_new_game(file),
            },
            None => match c.sel_game {
                Some(gi) => c.import_into(gi, file.scripts),
                None => c.toast("Elegi un juego para importar el script", true),
            },
        }
    });
    on!(ui, ctl, on_import_choice, |c, which| {
        if let Dialog::ImportChoice(file, gi) = std::mem::replace(&mut c.dialog, Dialog::None) {
            if which == 0 {
                c.import_into(gi, file.scripts);
            } else {
                c.import_new_game(*file);
            }
        }
    });
    on!(ui, ctl, on_undo_shortcut, |c| {
        c.undo_shortcut();
    });
    on!(ui, ctl, on_search_changed, |c, text| {
        c.search = text.to_string();
    });
    on!(ui, ctl, on_clash_go, |c, which| {
        let target = c
            .clash
            .as_ref()
            .and_then(|(_, found)| found.get(which as usize).copied());
        if let Some((gi, si)) = target {
            c.select_game(gi);
            c.sel_script = Some(si);
            c.stop_capture();
        }
    });
    on!(ui, ctl, on_clash_dismiss, |c| {
        c.clash = None;
    });
    on!(ui, ctl, on_undo_dismiss, |c| {
        c.undo.clear();
    });
    on!(ui, ctl, on_reload, |c| {
        let r = c.lib.reload();
        c.report(r);
        c.sel_script = None;
        if c.sel_game.is_some_and(|g| g >= c.lib.games.len()) {
            c.sel_game = None;
        }
        c.sync_engine();
        c.toast("Scripts recargados", false);
    });

    // --- Lista ---
    on!(ui, ctl, on_select_game, |c, gi| {
        c.select_game(gi as usize);
        c.sel_script = None;
    });
    on!(ui, ctl, on_toggle_expand, |c, gi| {
        if let Some(name) = c.lib.games.get(gi as usize).map(|g| g.name.clone()) {
            if !c.expanded.remove(&name) {
                c.expanded.insert(name);
            }
        }
    });
    on!(ui, ctl, on_select_script, |c, gi, si| {
        c.select_game(gi as usize);
        c.sel_script = Some(si as usize);
        c.stop_capture();
    });
    on!(ui, ctl, on_toggle_script, |c, gi, si, on| {
        let (gi, si) = (gi as usize, si as usize);
        if let Some(s) = c.lib.games.get_mut(gi).and_then(|g| g.scripts.get_mut(si)) {
            s.enabled = on;
            let r = c.lib.save_script(gi, si);
            c.report(r);
            c.sync_engine();
        }
    });
    on!(ui, ctl, on_ask_new_game, |c| {
        c.dialog_input = Some(String::new());
        c.dialog = Dialog::NewGame;
    });
    on!(ui, ctl, on_ask_rename_game, |c| {
        if let Some(gi) = c.sel_game {
            c.dialog_input = Some(c.lib.games[gi].name.clone());
            c.dialog = Dialog::RenameGame(gi);
        }
    });
    on!(ui, ctl, on_ask_delete_game, |c| {
        if let Some(gi) = c.sel_game {
            c.dialog_input = Some(String::new());
            c.dialog = Dialog::Confirm(Delete::Game(gi));
        }
    });
    on!(ui, ctl, on_open_trash, |c| {
        c.dialog = Dialog::Trash(c.lib.list_trash());
        c.trash_dirty = true;
    });
    on!(ui, ctl, on_restore_trash, |c, i| {
        let Dialog::Trash(items) = &c.dialog else {
            return;
        };
        let Some(entry) = items.get(i as usize).cloned() else {
            return;
        };
        c.restore_item(&entry.item);
        c.dialog = Dialog::Trash(c.lib.list_trash());
        c.trash_dirty = true;
    });
    on!(ui, ctl, on_ask_delete_script, |c| {
        if let Some((gi, si)) = c.cur() {
            c.dialog = Dialog::Confirm(Delete::Script(gi, si));
        }
    });
    on!(ui, ctl, on_new_script, |c| {
        if let Some(gi) = c.sel_game {
            let r = c.lib.add_script(gi, Script::default());
            if let Some(si) = c.report(r) {
                c.sel_script = Some(si);
                c.expanded.insert(c.lib.games[gi].name.clone());
            }
            c.sync_engine();
        }
    });
    on!(ui, ctl, on_duplicate_script, |c| {
        if let Some((gi, si)) = c.cur() {
            let mut copy = c.lib.games[gi].scripts[si].clone();
            copy.name = format!("{} (copia)", copy.name);
            copy.file.clear();
            copy.enabled = false;
            let r = c.lib.add_script(gi, copy);
            if let Some(new) = c.report(r) {
                c.sel_script = Some(new);
            }
            c.sync_engine();
            c.toast("Script duplicado", false);
        }
    });
    on!(ui, ctl, on_set_game_mode, |c, m| {
        if let Some(gi) = c.sel_game {
            c.lib.games[gi].config.mode = match m {
                0 => GameMode::Always,
                1 => GameMode::Foreground,
                _ => GameMode::Off,
            };
            let r = c.lib.save_game_config(gi);
            c.report(r);
            c.sync_engine();
        }
    });
    on!(ui, ctl, on_set_game_exe, |c, exe| {
        if let Some(gi) = c.sel_game {
            c.lib.games[gi].config.exe = exe.trim().to_string();
            let r = c.lib.save_game_config(gi);
            c.report(r);
            c.sync_engine();
        }
    });
    on!(ui, ctl, on_set_game_light, |c, i| {
        c.edit_game(|g| {
            g.light = usize::try_from(i)
                .ok()
                .and_then(|i| LIGHT_PRESETS.get(i).copied())
        });
    });
    on!(ui, ctl, on_set_game_trigger, |c, right, i| {
        let p = usize::try_from(i)
            .ok()
            .and_then(|i| TriggerPreset::ALL.get(i).copied())
            .unwrap_or_default();
        c.edit_game(|g| {
            if right {
                g.adaptive.r2 = p;
            } else {
                g.adaptive.l2 = p;
            }
        });
    });
    on!(ui, ctl, on_set_game_light_mode, |c, i| {
        let m = usize::try_from(i)
            .ok()
            .and_then(|i| LightMode::ALL.get(i).copied())
            .unwrap_or_default();
        c.edit_game(|g| g.light_mode = m);
    });
    on!(ui, ctl, on_set_game_custom, |c, right, start, force| {
        let t = CustomTrigger {
            start: start.clamp(0, 9) as u8,
            strength: force.clamp(1, 8) as u8,
        };
        c.edit_game(|g| {
            if right {
                g.adaptive.r2_custom = t;
            } else {
                g.adaptive.l2_custom = t;
            }
        });
    });
    on!(ui, ctl, on_test_triggers, |c| {
        let game = c.sel_game.filter(|gi| *gi < c.lib.games.len());
        if let Some(gi) = game {
            let t = c.lib.games[gi].config.adaptive;
            let _ = c.tx.send(EngineMsg::TestTriggers(t));
            c.toast(
                "Gatillos aplicados 5 segundos: proba apretar L2 y R2",
                false,
            );
        }
    });
    on!(ui, ctl, on_set_gy_on, |c, on| {
        c.edit_game(|g| g.gyro_mouse.enabled = on);
    });
    on!(ui, ctl, on_set_gy_speed, |c, v| {
        c.edit_game(|g| g.gyro_mouse.speed = v.clamp(1, 60) as f32);
    });
    on!(ui, ctl, on_set_gy_invert, |c, on| {
        c.edit_game(|g| g.gyro_mouse.invert_y = on);
    });
    on!(ui, ctl, on_set_gy_act, |c, i| {
        if let Some(a) = GYRO_ACTIVATIONS.get(i as usize).copied() {
            c.edit_game(|g| g.gyro_mouse.activation = a);
        }
    });
    on!(ui, ctl, on_set_sm_on, |c, on| {
        c.edit_game(|g| g.stick_mouse.enabled = on);
    });
    on!(ui, ctl, on_set_sm_right, |c, right| {
        c.edit_game(|g| g.stick_mouse.stick = if right { Stick::Right } else { Stick::Left });
    });
    on!(ui, ctl, on_set_sm_speed, |c, v| {
        c.edit_game(|g| g.stick_mouse.speed = v.clamp(50, 10000) as f32);
    });
    on!(ui, ctl, on_set_sm_dead, |c, v| {
        c.edit_game(|g| g.stick_mouse.deadzone = v.clamp(0, 90) as f32 / 100.0);
    });
    on!(ui, ctl, on_set_sm_curve, |c, v| {
        c.edit_game(|g| g.stick_mouse.curve = [1.0, 2.0, 3.0][(v as usize).min(2)]);
    });
    on!(ui, ctl, on_detect_exe, |c| {
        if let Some(gi) = c.sel_game {
            c.detect = Some((gi, Instant::now()));
        }
    });

    // --- Script ---
    on!(ui, ctl, on_set_name, |c, name| {
        let name = name.to_string();
        c.edit(|s| s.name = name);
    });
    on!(ui, ctl, on_set_enabled, |c, on| {
        c.edit(|s| s.enabled = on);
    });
    on!(ui, ctl, on_set_trig_kind, |c, k| {
        c.edit(|s| {
            if trig_index(&s.trigger) != k {
                s.trigger = make_trigger(k, primary_button(&s.trigger));
            }
        });
    });
    on!(ui, ctl, on_pad_click, |c, idx| {
        let Some(&b) = Button::ALL.get(idx as usize) else {
            return;
        };
        c.edit(|s| match &mut s.trigger {
            TriggerKind::Combo { buttons } => {
                if let Some(p) = buttons.iter().position(|x| *x == b) {
                    buttons.remove(p);
                } else {
                    buttons.push(b);
                }
            }
            TriggerKind::Hold { button, .. }
            | TriggerKind::DoubleTap { button, .. }
            | TriggerKind::Release { button }
            | TriggerKind::Tap { button, .. } => *button = b,
            TriggerKind::Touch { .. } | TriggerKind::Motion { .. } => {}
            // En la secuencia, cada clic agrega el boton al final.
            TriggerKind::Sequence { buttons, .. } => buttons.push(b),
            TriggerKind::Stick { stick, .. } => match b {
                Button::L3 => *stick = Stick::Left,
                Button::R3 => *stick = Stick::Right,
                _ => {}
            },
            TriggerKind::Trigger { trigger, .. } => match b {
                Button::L2 => *trigger = Trigger::L2,
                Button::R2 => *trigger = Trigger::R2,
                _ => {}
            },
        });
    });
    on!(ui, ctl, on_take_from_pad, |c| {
        let pressed: Vec<Button> = c.pad().buttons.iter().collect();
        if pressed.is_empty() {
            c.toast("Mantene la combinacion presionada en el mando", true);
        } else {
            c.edit(|s| s.trigger = TriggerKind::Combo { buttons: pressed });
        }
    });
    on!(ui, ctl, on_record_sequence, |c| {
        if c.seq_rec.is_some() {
            c.stop_seq_rec();
            return;
        }
        let now = Instant::now();
        c.seq_rec = Some((now, now, c.pad().buttons));
        c.edit(|s| {
            if let TriggerKind::Sequence { buttons, .. } = &mut s.trigger {
                buttons.clear();
            }
        });
        // Mientras se graba, las macros no se disparan.
        let _ = c.tx.send(EngineMsg::Paused(true));
    });
    on!(ui, ctl, on_clear_combo, |c| {
        c.edit(|s| match &mut s.trigger {
            TriggerKind::Combo { buttons } | TriggerKind::Sequence { buttons, .. } => {
                buttons.clear()
            }
            _ => {}
        });
    });
    on!(ui, ctl, on_set_hold, |c, v| {
        c.edit(|s| {
            if let TriggerKind::Hold { ms, .. } = &mut s.trigger {
                *ms = v.max(0) as u32;
            }
        });
    });
    on!(ui, ctl, on_set_tap_ms, |c, v| {
        c.edit(|s| {
            if let TriggerKind::Tap { max_ms, .. } = &mut s.trigger {
                *max_ms = v.max(50) as u32;
            }
        });
    });
    on!(ui, ctl, on_set_gesture, |c, v| {
        let v = v as usize;
        c.edit(|s| match &mut s.trigger {
            TriggerKind::Touch { gesture } => {
                if let Some(&gst) = TouchGesture::ALL.get(v) {
                    *gesture = gst;
                }
            }
            TriggerKind::Motion { gesture } => {
                if let Some(&gst) = MotionGesture::ALL.get(v) {
                    *gesture = gst;
                }
            }
            _ => {}
        });
    });
    on!(ui, ctl, on_set_gap, |c, v| {
        c.edit(|s| match &mut s.trigger {
            TriggerKind::DoubleTap { max_gap_ms, .. }
            | TriggerKind::Sequence { max_gap_ms, .. } => *max_gap_ms = v.max(0) as u32,
            _ => {}
        });
    });
    on!(ui, ctl, on_set_stick_right, |c, right| {
        c.edit(|s| {
            if let TriggerKind::Stick { stick, .. } = &mut s.trigger {
                *stick = if right { Stick::Right } else { Stick::Left };
            }
        });
    });
    on!(ui, ctl, on_set_dir, |c, d| {
        c.edit(|s| {
            if let TriggerKind::Stick { dir, .. } = &mut s.trigger {
                *dir = DIRS[(d as usize).min(7)];
            }
        });
    });
    on!(ui, ctl, on_set_mag, |c, v| {
        c.edit(|s| {
            if let TriggerKind::Stick { min_mag, .. } = &mut s.trigger {
                *min_mag = (v * 100.0).round() / 100.0;
            }
        });
    });
    on!(ui, ctl, on_set_r2, |c, r2| {
        c.edit(|s| {
            if let TriggerKind::Trigger { trigger, .. } = &mut s.trigger {
                *trigger = if r2 { Trigger::R2 } else { Trigger::L2 };
            }
        });
    });
    on!(ui, ctl, on_set_threshold, |c, v| {
        c.edit(|s| {
            if let TriggerKind::Trigger { threshold, .. } = &mut s.trigger {
                *threshold = v.clamp(1, 255) as u8;
            }
        });
    });
    on!(ui, ctl, on_set_layer, |c, i| {
        let layer = usize::try_from(i - 1)
            .ok()
            .and_then(|i| Button::ALL.get(i).copied());
        c.edit(|s| s.layer = layer);
    });
    on!(ui, ctl, on_set_run_mode, |c, m| {
        c.edit(|s| {
            s.run_mode = match m {
                0 => RunMode::Once,
                1 => RunMode::RepeatWhileHeld,
                2 => RunMode::Toggle,
                _ => RunMode::Cycle,
            }
        });
    });
    on!(ui, ctl, on_set_cancel, |c, on| {
        c.edit(|s| s.cancel_on_release = on);
    });

    // --- Pasos ---
    on!(ui, ctl, on_add_step, |c, kind| {
        let action = make_action(kind, &Action::Wait);
        c.edit(|s| {
            s.steps.push(Step {
                jitter_ms: 0,
                delay_ms: 100,
                action,
            })
        });
    });
    on!(ui, ctl, on_clear_steps, |c| {
        c.edit(|s| s.steps.clear());
    });
    on!(ui, ctl, on_step_delay, |c, i, v| {
        c.edit_step(i as usize, |st| st.delay_ms = v.max(0) as u32);
    });
    on!(ui, ctl, on_step_kind, |c, i, k| {
        c.edit_step(i as usize, |st| {
            if action_kind(&st.action) != k {
                st.action = make_action(k, &st.action);
            }
        });
    });
    on!(ui, ctl, on_step_pick_key, |c, i| {
        if let Some((gi, si)) = c.cur() {
            c.stop_capture();
            c.picker = Some(PickFor::Step(gi, si, i as usize));
        }
    });
    on!(ui, ctl, on_step_capture, |c, i| {
        if let Some((gi, si)) = c.cur() {
            c.start_capture(Capture::Step(gi, si, i as usize));
        }
    });
    on!(ui, ctl, on_step_mouse, |c, i, m| {
        let b = MouseButton::ALL[(m as usize).min(4)];
        c.edit_step(i as usize, |st| match &mut st.action {
            Action::MouseClick { button, .. }
            | Action::MouseDown { button }
            | Action::MouseUp { button } => *button = b,
            _ => {}
        });
    });
    on!(ui, ctl, on_step_hold, |c, i, v| {
        c.edit_step(i as usize, |st| match &mut st.action {
            Action::KeyTap { hold_ms, .. } | Action::MouseClick { hold_ms, .. } => {
                *hold_ms = v.max(0) as u32
            }
            _ => {}
        });
    });
    on!(ui, ctl, on_step_dx, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::MouseMove { dx, .. } = &mut st.action {
                *dx = v;
            }
        });
    });
    on!(ui, ctl, on_step_dy, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::MouseMove { dy, .. } = &mut st.action {
                *dy = v;
            }
        });
    });
    on!(ui, ctl, on_step_delta, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::Wheel { delta } = &mut st.action {
                *delta = v;
            }
        });
    });
    on!(ui, ctl, on_step_text, |c, i, t| {
        let t = t.to_string();
        c.edit_step(i as usize, |st| {
            if let Action::Text { text, .. } = &mut st.action {
                *text = t;
            }
        });
    });
    on!(ui, ctl, on_step_wcond, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::WaitUntil { cond, .. } = &mut st.action {
                let (button, pixel) = match *cond {
                    WaitCond::ButtonUp(b) | WaitCond::ButtonDown(b) => (b, None),
                    WaitCond::Pixel {
                        x,
                        y,
                        rgb,
                        tolerance,
                        ..
                    } => (Button::Cross, Some((x, y, rgb, tolerance))),
                };
                let (x, y, rgb, tolerance) = pixel.unwrap_or((0, 0, [255, 255, 255], 20));
                *cond = match v {
                    0 => WaitCond::ButtonUp(button),
                    1 => WaitCond::ButtonDown(button),
                    _ => WaitCond::Pixel {
                        x,
                        y,
                        rgb,
                        tolerance,
                        appear: v == 2,
                    },
                };
            }
        });
    });
    on!(ui, ctl, on_step_wbutton, |c, i, v| {
        let Some(&b) = Button::ALL.get(v as usize) else {
            return;
        };
        c.edit_step(i as usize, |st| {
            if let Action::WaitUntil { cond, .. } = &mut st.action {
                match cond {
                    WaitCond::ButtonUp(x) | WaitCond::ButtonDown(x) => *x = b,
                    WaitCond::Pixel { .. } => {}
                }
            }
        });
    });
    on!(ui, ctl, on_step_wtol, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::WaitUntil {
                cond: WaitCond::Pixel { tolerance, .. },
                ..
            } = &mut st.action
            {
                *tolerance = v.clamp(0, 255) as u8;
            }
        });
    });
    on!(ui, ctl, on_step_wtimeout, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::WaitUntil { timeout_ms, .. } = &mut st.action {
                *timeout_ms = v.max(0) as u32;
            }
        });
    });
    on!(ui, ctl, on_step_wstop, |c, i, on| {
        c.edit_step(i as usize, |st| {
            if let Action::WaitUntil {
                stop_on_timeout, ..
            } = &mut st.action
            {
                *stop_on_timeout = on;
            }
        });
    });
    on!(ui, ctl, on_step_pick_color, |c, i| {
        c.color_pick = Some((i as usize, Instant::now()));
    });
    on!(ui, ctl, on_step_interval, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::Text { interval_ms, .. } = &mut st.action {
                *interval_ms = v.max(0) as u32;
            }
        });
    });
    on!(ui, ctl, on_step_rsteps, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::Repeat { steps, .. } = &mut st.action {
                *steps = v.max(1) as u32;
            }
        });
    });
    on!(ui, ctl, on_step_rtimes, |c, i, v| {
        c.edit_step(i as usize, |st| {
            if let Action::Repeat { times, .. } = &mut st.action {
                *times = v.max(1) as u32;
            }
        });
    });
    on!(ui, ctl, on_step_jitter, |c, i, v| {
        c.edit_step(i as usize, |st| st.jitter_ms = v.max(0) as u32);
    });
    on!(ui, ctl, on_step_move, |c, i, dir| {
        let i = i as usize;
        c.edit(|s| {
            let j = i as i64 + dir as i64;
            if j >= 0 && (j as usize) < s.steps.len() && i < s.steps.len() {
                s.steps.swap(i, j as usize);
            }
        });
    });
    on!(ui, ctl, on_step_dup, |c, i| {
        c.edit(|s| {
            if let Some(st) = s.steps.get(i as usize).cloned() {
                s.steps.insert(i as usize + 1, st);
            }
        });
    });
    on!(ui, ctl, on_step_remove, |c, i| {
        c.edit(|s| {
            if (i as usize) < s.steps.len() {
                s.steps.remove(i as usize);
            }
        });
    });

    // --- Grabacion y prueba ---
    on!(ui, ctl, on_set_opt_mouse, |c, on| {
        c.opt_mouse = on;
        if !on {
            c.opt_moves = false;
        }
    });
    on!(ui, ctl, on_set_opt_moves, |c, on| {
        c.opt_moves = on;
    });
    on!(ui, ctl, on_record_kb, |c| {
        if let Some((gi, si)) = c.cur() {
            c.stop_capture();
            let mode = HookMode::Record {
                mouse: c.opt_mouse,
                moves: c.opt_mouse && c.opt_moves,
            };
            recorder::hook_start(mode, c.lib.config.stop_record_key);
            c.dialog = Dialog::RecKb(gi, si);
        }
    });
    on!(ui, ctl, on_record_pad, |c| {
        if let Some((gi, si)) = c.cur() {
            let _ = c.tx.send(EngineMsg::Paused(true));
            let pad = c.pad();
            *c.pad_rec.lock().unwrap() = Some(PadRecorder::new(pad));
            c.dialog = Dialog::RecPad(gi, si);
        }
    });
    on!(ui, ctl, on_test_run, |c| {
        if let Some((gi, si)) = c.cur() {
            let s = &c.lib.games[gi].scripts[si];
            let (name, steps) = (s.name.clone(), s.steps.clone());
            if steps.is_empty() {
                c.toast("El script no tiene pasos", true);
            } else {
                c.dialog = Dialog::Countdown(Instant::now(), name, steps);
            }
        }
    });
    on!(ui, ctl, on_rec_stop, |c| {
        match std::mem::replace(&mut c.dialog, Dialog::None) {
            Dialog::Testing(flags) => flags.cancel.store(true, Ordering::Relaxed),
            Dialog::RecKb(gi, si) => {
                c.dialog = Dialog::RecKb(gi, si);
                c.finish_kb_recording();
            }
            Dialog::RecPad(gi, si) => {
                let _ = c.tx.send(EngineMsg::Paused(false));
                let rec = c.pad_rec.lock().unwrap().take();
                match rec {
                    Some(rec) if !rec.inputs().is_empty() => {
                        let inputs = rec.inputs();
                        c.dialog = Dialog::Mapping(Mapping {
                            gi,
                            si,
                            targets: vec![Target::None; inputs.len()],
                            inputs,
                            events: rec.events,
                        });
                    }
                    _ => c.toast("No se grabo ningun boton", false),
                }
            }
            other => c.dialog = other,
        }
    });
    on!(ui, ctl, on_map_pick, |c, i| {
        c.picker = Some(PickFor::Map(i as usize));
    });
    on!(ui, ctl, on_result_choice, |c, choice| {
        if let Dialog::Result(gi, si, steps) = std::mem::replace(&mut c.dialog, Dialog::None) {
            if choice != 3 && gi < c.lib.games.len() && si < c.lib.games[gi].scripts.len() {
                let list = &mut c.lib.games[gi].scripts[si].steps;
                if choice == 1 {
                    *list = steps;
                } else {
                    list.extend(steps);
                }
                let r = c.lib.save_script(gi, si);
                c.report(r);
                c.sync_engine();
                c.toast("Pasos guardados", false);
            }
        }
    });
    on!(ui, ctl, on_dialog_cancel, |c| {
        c.close_dialog();
    });
    on!(ui, ctl, on_dialog_ok, |c, text| {
        let text = text.trim().to_string();
        match std::mem::replace(&mut c.dialog, Dialog::None) {
            Dialog::Confirm(Delete::Game(gi)) => {
                // Con scripts, solo se borra si se escribio el nombre exacto.
                let g = &c.lib.games[gi];
                if !g.scripts.is_empty() && !text.eq_ignore_ascii_case(&g.name) {
                    c.dialog = Dialog::Confirm(Delete::Game(gi));
                    c.toast("El nombre no coincide: no se borro nada", true);
                    return;
                }
                let r = c.lib.delete_game(gi);
                if let Some(t) = c.report(r) {
                    c.undo.push((t, Instant::now()));
                }
                c.sel_game = None;
                c.sel_script = None;
                c.sync_engine();
            }
            Dialog::Confirm(Delete::Script(gi, si)) => {
                let r = c.lib.delete_script(gi, si);
                if let Some(t) = c.report(r) {
                    c.undo.push((t, Instant::now()));
                }
                c.sel_script = None;
                c.sync_engine();
            }
            Dialog::NewGame => {
                if text.is_empty() {
                    c.dialog = Dialog::NewGame;
                } else {
                    let r = c.lib.create_game(&text);
                    if let Some(gi) = c.report(r) {
                        c.select_game(gi);
                    }
                }
            }
            Dialog::ProfileName(gi, which) => {
                let taken = c.lib.games[gi]
                    .config
                    .profiles
                    .iter()
                    .enumerate()
                    .any(|(i, p)| *p == text && Some(i) != which);
                if text.is_empty() || taken {
                    if taken {
                        c.toast("Ya hay un perfil con ese nombre", true);
                    }
                    c.dialog = Dialog::ProfileName(gi, which);
                } else if let Some(pi) = which {
                    c.change_profile(gi, pi, Some(text));
                } else {
                    c.lib.games[gi].config.profiles.push(text);
                    let r = c.lib.save_game_config(gi);
                    c.report(r);
                    c.sync_engine();
                }
            }
            Dialog::RenameGame(gi) => {
                if !text.is_empty() {
                    let old = c.lib.games[gi].name.clone();
                    let r = c.lib.rename_game(gi, &text);
                    if c.report(r).is_some() {
                        c.expanded.remove(&old);
                        c.expanded.insert(c.lib.games[gi].name.clone());
                    }
                    c.sync_engine();
                }
            }
            Dialog::Mapping(m) => {
                let pairs: Vec<(PadInput, Target)> = m
                    .inputs
                    .iter()
                    .copied()
                    .zip(m.targets.iter().copied())
                    .collect();
                let lookup = move |inp: PadInput| {
                    pairs
                        .iter()
                        .find(|(i, _)| *i == inp)
                        .map_or(Target::None, |(_, t)| *t)
                };
                let steps = recorder::pad_events_to_steps(&m.events, &lookup);
                if steps.is_empty() {
                    c.toast("Asigna al menos una tecla", true);
                    c.dialog = Dialog::Mapping(m);
                } else {
                    c.dialog = Dialog::Result(m.gi, m.si, steps);
                }
            }
            other => c.dialog = other,
        }
    });

    // --- Selector de teclas ---
    on!(ui, ctl, on_picker_key, |c, i| {
        if let Some(&k) = Key::all().get(i as usize) {
            c.apply_picked(Target::Key(k));
        }
    });
    on!(ui, ctl, on_picker_mouse, |c, i| {
        if let Some(&b) = MouseButton::ALL.get(i as usize) {
            c.apply_picked(Target::Mouse(b));
        }
    });
    on!(ui, ctl, on_picker_none, |c| {
        c.apply_picked(Target::None);
    });
    on!(ui, ctl, on_picker_capture, |c| {
        c.start_capture(Capture::Picker);
    });
    on!(ui, ctl, on_picker_close, |c| {
        if c.capture == Some(Capture::Picker) {
            c.stop_capture();
        }
        c.picker = None;
    });

    ctl.borrow_mut().refresh(&ui);

    // Refresco periodico: mando en vivo, estado del motor, dialogos con tiempo.
    let timer = Timer::default();
    {
        let ctl = ctl.clone();
        let weak = ui.as_weak();
        timer.start(TimerMode::Repeated, Duration::from_millis(30), move || {
            let Some(ui) = weak.upgrade() else { return };
            let Ok(mut c) = ctl.try_borrow_mut() else {
                return;
            };
            let tray_dirty = c.tray_events(&ui);
            if c.tick(&ui) || tray_dirty {
                c.refresh(&ui);
            }
        });
    }

    // Cerrar la ventana la deja en la bandeja (si esta activado).
    {
        let ctl = ctl.clone();
        ui.window().on_close_requested(move || {
            if let Ok(mut c) = ctl.try_borrow_mut() {
                if c.lib.config.close_to_tray {
                    if !c.tray_hint_shown {
                        c.tray_hint_shown = true;
                        tray::notify(
                            "DualSense Macros sigue activo",
                            "Las macros siguen funcionando. Abri la ventana desde el icono junto al reloj.",
                        );
                    }
                    return slint::CloseRequestResponse::HideWindow;
                }
            }
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        });
    }

    if !start_minimized {
        ui.show()?;
    }
    let r = slint::run_event_loop_until_quit();
    tray::remove();
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_keep_the_key() {
        let mut s = Script::default();
        s.steps = vec![tap_step(0, Key(0x51))];
        apply_template(&mut s, 0);
        assert_eq!(s.run_mode, RunMode::RepeatWhileHeld);
        assert!(s.cancel_on_release);
        assert_eq!(
            s.steps[0].action,
            Action::KeyTap {
                key: Key(0x51),
                hold_ms: 30
            }
        );
        apply_template(&mut s, 2);
        assert_eq!(s.run_mode, RunMode::Toggle);
        apply_template(&mut s, 3);
        assert!(matches!(s.steps[1].action, Action::Text { .. }));
    }

    #[test]
    fn detects_same_trigger() {
        let mk = |name: &str, enabled: bool| Script {
            name: name.into(),
            enabled,
            ..Default::default()
        };
        let mut list = vec![mk("A", true), mk("B", true), mk("C", false)];
        assert_eq!(conflicts(&list, 0), vec!["B".to_string()]);
        assert!(conflict_text(&list, 2).is_empty());
        list[1].trigger = TriggerKind::Release {
            button: Button::Cross,
        };
        assert!(conflict_text(&list, 0).is_empty());
    }
}
