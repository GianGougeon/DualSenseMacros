//! Panel central: editor del script seleccionado.

use eframe::egui;
use super::{grabacion, mando, App, PendingDelete, TestRun};
use crate::keys::Key;
use crate::output::MouseButton;
use crate::pad::{Button, Dir8, PadState, Stick, Trigger};
use crate::script::{Action, RunMode, Script, Step, TriggerKind};
use std::time::Instant;

#[derive(Default)]
struct Requests {
    capture_step: Option<usize>,
    record_pad: bool,
    record_kb: bool,
    test: bool,
    delete: bool,
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some((gi, si)) = app.sel else {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.heading("DualSense Macros");
            ui.label("Elegi un script de la lista o crea uno nuevo con \"+ Script\" dentro de un juego.");
            ui.add_space(20.0);
            let pad = app.pad();
            mando::draw_pad(ui, &pad, &[], 520.0);
            ui.weak("Los botones que presiones en el mando se iluminan.");
        });
        return;
    };
    if gi >= app.lib.games.len() || si >= app.lib.games[gi].scripts.len() {
        app.sel = None;
        return;
    }
    let pad = app.pad();
    let capturing = match app.rec.capture {
        Some((g, s, step)) if g == gi && s == si => Some(step),
        _ => None,
    };
    let before = app.lib.games[gi].scripts[si].clone();
    let mut req = Requests::default();
    let mut opt_mouse = app.rec.opt_mouse;
    let mut opt_moves = app.rec.opt_moves;
    let stop_key = app.lib.config.stop_record_key;

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let s = &mut app.lib.games[gi].scripts[si];
        header(ui, s, &mut req);
        ui.separator();
        trigger_section(ui, s, &pad);
        ui.separator();
        mode_section(ui, s);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.heading("Pasos");
            ui.weak(format!("duracion total: {} ms", total_ms(&s.steps)));
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Grabar mando").on_hover_text("Presiona botones en el DualSense; despues elegis que tecla manda cada uno").clicked() {
                req.record_pad = true;
            }
            if ui
                .button("Grabar teclado")
                .on_hover_text(format!("Graba lo que tocas en el teclado. Termina con {}", stop_key.name()))
                .clicked()
            {
                req.record_kb = true;
            }
            ui.checkbox(&mut opt_mouse, "con clics/rueda");
            ui.add_enabled(opt_mouse, egui::Checkbox::new(&mut opt_moves, "y movimiento"));
            ui.separator();
            if ui.button("Probar").on_hover_text("Ejecuta los pasos una vez despues de 3 segundos").clicked() {
                req.test = true;
            }
        });
        steps_section(ui, s, capturing, &mut req);
    });

    app.rec.opt_mouse = opt_mouse;
    app.rec.opt_moves = opt_moves;
    if app.lib.games[gi].scripts[si] != before {
        app.save_script(gi, si);
    }
    if let Some(step) = req.capture_step {
        grabacion::start_capture(app, gi, si, step);
    }
    if req.record_pad {
        grabacion::start_pad(app, gi, si);
    }
    if req.record_kb {
        grabacion::start_kb(app, gi, si);
    }
    if req.test {
        let steps = app.lib.games[gi].scripts[si].steps.clone();
        app.test = Some(TestRun::Countdown(Instant::now(), steps));
    }
    if req.delete {
        app.pending_delete = Some(PendingDelete::Script(gi, si));
    }
}

fn total_ms(steps: &[Step]) -> u64 {
    steps
        .iter()
        .map(|s| {
            s.delay_ms as u64
                + match s.action {
                    Action::KeyTap { hold_ms, .. } | Action::MouseClick { hold_ms, .. } => hold_ms as u64,
                    _ => 0,
                }
        })
        .sum()
}

fn header(ui: &mut egui::Ui, s: &mut Script, req: &mut Requests) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Nombre:");
        ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(260.0));
        ui.checkbox(&mut s.enabled, "Activo");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Eliminar script").clicked() {
                req.delete = true;
            }
        });
    });
}

// ---------------------------------------------------------------------------
// Disparador
// ---------------------------------------------------------------------------

const TRIGGER_KINDS: [&str; 6] = ["Combinacion", "Mantener", "Doble toque", "Al soltar", "Stick", "Gatillo"];

fn primary_button(t: &TriggerKind) -> Button {
    match t {
        TriggerKind::Combo { buttons } => buttons.last().copied().unwrap_or(Button::Cross),
        TriggerKind::Hold { button, .. } | TriggerKind::DoubleTap { button, .. } | TriggerKind::Release { button } => *button,
        _ => Button::Cross,
    }
}

fn make_trigger(kind: &str, b: Button) -> TriggerKind {
    match kind {
        "Combinacion" => TriggerKind::Combo { buttons: vec![b] },
        "Mantener" => TriggerKind::Hold { button: b, ms: 500 },
        "Doble toque" => TriggerKind::DoubleTap { button: b, max_gap_ms: 300 },
        "Al soltar" => TriggerKind::Release { button: b },
        "Stick" => TriggerKind::Stick { stick: Stick::Left, dir: Dir8::Up, min_mag: 0.7 },
        _ => TriggerKind::Trigger { trigger: Trigger::R2, threshold: 200 },
    }
}

fn selected_buttons(t: &TriggerKind) -> Vec<Button> {
    match t {
        TriggerKind::Combo { buttons } => buttons.clone(),
        TriggerKind::Hold { button, .. } | TriggerKind::DoubleTap { button, .. } | TriggerKind::Release { button } => vec![*button],
        TriggerKind::Stick { stick: Stick::Left, .. } => vec![Button::L3],
        TriggerKind::Stick { stick: Stick::Right, .. } => vec![Button::R3],
        TriggerKind::Trigger { trigger: Trigger::L2, .. } => vec![Button::L2],
        TriggerKind::Trigger { trigger: Trigger::R2, .. } => vec![Button::R2],
    }
}

fn trigger_section(ui: &mut egui::Ui, s: &mut Script, pad: &PadState) {
    ui.horizontal(|ui| {
        ui.heading("Disparador");
        let current = s.trigger.kind_label();
        egui::ComboBox::from_id_salt("tipo_disparador")
            .selected_text(current)
            .show_ui(ui, |ui| {
                for k in TRIGGER_KINDS {
                    if ui.selectable_label(k == current, k).clicked() && k != current {
                        s.trigger = make_trigger(k, primary_button(&s.trigger));
                    }
                }
            });
        ui.strong(s.trigger.describe());
    });

    ui.horizontal_top(|ui| {
        let width = (ui.available_width() * 0.6).min(560.0);
        if let Some(b) = mando::draw_pad(ui, pad, &selected_buttons(&s.trigger), width) {
            match &mut s.trigger {
                TriggerKind::Combo { buttons } => {
                    if let Some(p) = buttons.iter().position(|x| *x == b) {
                        buttons.remove(p);
                    } else {
                        buttons.push(b);
                    }
                }
                TriggerKind::Hold { button, .. } | TriggerKind::DoubleTap { button, .. } | TriggerKind::Release { button } => {
                    *button = b
                }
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
            }
        }
        ui.vertical(|ui| trigger_params(ui, s, pad));
    });
}

fn trigger_params(ui: &mut egui::Ui, s: &mut Script, pad: &PadState) {
    match &mut s.trigger {
        TriggerKind::Combo { buttons } => {
            ui.label("Clic en los botones del dibujo para agregarlos o quitarlos.");
            ui.label("Se dispara cuando todos estan presionados a la vez.");
            ui.horizontal(|ui| {
                let pressed: Vec<Button> = pad.buttons.iter().collect();
                if ui
                    .add_enabled(!pressed.is_empty(), egui::Button::new("Tomar del mando"))
                    .on_hover_text("Mantene presionada la combinacion en el DualSense y hace clic")
                    .clicked()
                {
                    *buttons = pressed;
                }
                if ui.button("Limpiar").clicked() {
                    buttons.clear();
                }
            });
            ui.weak("Si otro script usa una combinacion mas grande que incluye esta, gana la mas grande.");
        }
        TriggerKind::Hold { ms, .. } => {
            ui.label("Clic en un boton del dibujo para elegirlo.");
            ui.horizontal(|ui| {
                ui.label("Mantener al menos:");
                ui.add(egui::DragValue::new(ms).range(50..=10_000).suffix(" ms"));
            });
        }
        TriggerKind::DoubleTap { max_gap_ms, .. } => {
            ui.label("Clic en un boton del dibujo para elegirlo.");
            ui.horizontal(|ui| {
                ui.label("Tiempo maximo entre toques:");
                ui.add(egui::DragValue::new(max_gap_ms).range(50..=2_000).suffix(" ms"));
            });
        }
        TriggerKind::Release { .. } => {
            ui.label("Clic en un boton del dibujo para elegirlo.");
            ui.label("Se dispara al soltar el boton.");
        }
        TriggerKind::Stick { stick, dir, min_mag } => {
            ui.horizontal(|ui| {
                ui.selectable_value(stick, Stick::Left, "Izquierdo");
                ui.selectable_value(stick, Stick::Right, "Derecho");
            });
            ui.label(format!("Direccion: {}", dir.label()));
            if let Some(d) = mando::dir_picker(ui, pad, *stick, *dir, *min_mag) {
                *dir = d;
            }
            ui.add(egui::Slider::new(min_mag, 0.2..=1.0).text("inclinacion minima"));
        }
        TriggerKind::Trigger { trigger, threshold } => {
            ui.horizontal(|ui| {
                ui.selectable_value(trigger, Trigger::L2, "L2");
                ui.selectable_value(trigger, Trigger::R2, "R2");
            });
            ui.add(egui::Slider::new(threshold, 1..=255).text("umbral"));
            mando::trigger_bar(ui, pad.trigger(*trigger), *threshold);
        }
    }
}

fn mode_section(ui: &mut egui::Ui, s: &mut Script) {
    ui.horizontal(|ui| {
        ui.label("Ejecucion:");
        egui::ComboBox::from_id_salt("modo_ejecucion")
            .selected_text(s.run_mode.label())
            .show_ui(ui, |ui| {
                for m in RunMode::ALL {
                    ui.selectable_value(&mut s.run_mode, m, m.label());
                }
            });
        ui.checkbox(&mut s.cancel_on_release, "Cortar al soltar")
            .on_hover_text("Si soltas el disparador antes de que termine, se corta y se sueltan las teclas");
    });
}

// ---------------------------------------------------------------------------
// Pasos
// ---------------------------------------------------------------------------

const ACTION_KINDS: [&str; 9] = [
    "Tecla (pulsar)",
    "Tecla abajo",
    "Tecla arriba",
    "Clic raton",
    "Raton abajo",
    "Raton arriba",
    "Mover raton",
    "Rueda",
    "Esperar",
];

fn action_key(a: &Action) -> Key {
    match a {
        Action::KeyTap { key, .. } | Action::KeyDown { key } | Action::KeyUp { key } => *key,
        _ => Key(0x41),
    }
}

fn action_button(a: &Action) -> MouseButton {
    match a {
        Action::MouseClick { button, .. } | Action::MouseDown { button } | Action::MouseUp { button } => *button,
        _ => MouseButton::Left,
    }
}

fn convert(a: &Action, kind: &str) -> Action {
    let key = action_key(a);
    let button = action_button(a);
    match kind {
        "Tecla (pulsar)" => Action::KeyTap { key, hold_ms: 30 },
        "Tecla abajo" => Action::KeyDown { key },
        "Tecla arriba" => Action::KeyUp { key },
        "Clic raton" => Action::MouseClick { button, hold_ms: 30 },
        "Raton abajo" => Action::MouseDown { button },
        "Raton arriba" => Action::MouseUp { button },
        "Mover raton" => Action::MouseMove { dx: 0, dy: 0 },
        "Rueda" => Action::Wheel { delta: 120 },
        _ => Action::Wait,
    }
}

/// Selector de tecla: lista desplegable + boton para capturarla del teclado.
fn key_picker(ui: &mut egui::Ui, id: usize, key: &mut Key, capturing: bool, capture: &mut bool) {
    egui::ComboBox::from_id_salt(("tecla", id))
        .selected_text(key.name())
        .width(90.0)
        .height(300.0)
        .show_ui(ui, |ui| {
            for k in Key::all() {
                ui.selectable_value(key, k, k.name());
            }
        });
    if capturing {
        ui.colored_label(egui::Color32::from_rgb(255, 190, 0), "presiona una tecla...");
    } else if ui.small_button("Capturar").on_hover_text("Presiona la tecla en el teclado").clicked() {
        *capture = true;
    }
}

fn mouse_picker(ui: &mut egui::Ui, id: usize, button: &mut MouseButton) {
    egui::ComboBox::from_id_salt(("raton", id))
        .selected_text(button.label())
        .show_ui(ui, |ui| {
            for b in MouseButton::ALL {
                ui.selectable_value(button, b, b.label());
            }
        });
}

fn steps_section(ui: &mut egui::Ui, s: &mut Script, capturing: Option<usize>, req: &mut Requests) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Agregar:");
        let add = |a: Action| Step { delay_ms: 100, action: a };
        if ui.button("+ Tecla").clicked() {
            s.steps.push(add(Action::KeyTap { key: Key(0x41), hold_ms: 30 }));
        }
        if ui.button("+ Clic").clicked() {
            s.steps.push(add(Action::MouseClick { button: MouseButton::Left, hold_ms: 30 }));
        }
        if ui.button("+ Espera").clicked() {
            s.steps.push(add(Action::Wait));
        }
        if ui.button("+ Mover raton").clicked() {
            s.steps.push(add(Action::MouseMove { dx: 0, dy: 0 }));
        }
        if ui.button("+ Rueda").clicked() {
            s.steps.push(add(Action::Wheel { delta: 120 }));
        }
        if !s.steps.is_empty() && ui.button("Borrar todos").clicked() {
            s.steps.clear();
        }
    });
    ui.add_space(4.0);
    if s.steps.is_empty() {
        ui.weak("Sin pasos todavia. Agrega pasos o graba una secuencia.");
        return;
    }

    let mut move_up = None;
    let mut move_down = None;
    let mut dup = None;
    let mut remove = None;
    let len = s.steps.len();
    egui::Grid::new("pasos").striped(true).num_columns(5).spacing([10.0, 6.0]).show(ui, |ui| {
        ui.strong("#");
        ui.strong("Espera antes");
        ui.strong("Accion");
        ui.strong("Detalle");
        ui.strong("");
        ui.end_row();
        for (i, step) in s.steps.iter_mut().enumerate() {
            ui.label(format!("{}", i + 1));
            ui.add(egui::DragValue::new(&mut step.delay_ms).range(0..=600_000).suffix(" ms"));

            let current = step.action.kind_label();
            egui::ComboBox::from_id_salt(("accion", i))
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for k in ACTION_KINDS {
                        if ui.selectable_label(k == current, k).clicked() && k != current {
                            step.action = convert(&step.action, k);
                        }
                    }
                });

            ui.horizontal(|ui| {
                let mut cap = false;
                let is_cap = capturing == Some(i);
                match &mut step.action {
                    Action::KeyTap { key, hold_ms } => {
                        key_picker(ui, i, key, is_cap, &mut cap);
                        ui.label("mantener");
                        ui.add(egui::DragValue::new(hold_ms).range(0..=60_000).suffix(" ms"));
                    }
                    Action::KeyDown { key } | Action::KeyUp { key } => key_picker(ui, i, key, is_cap, &mut cap),
                    Action::MouseClick { button, hold_ms } => {
                        mouse_picker(ui, i, button);
                        ui.label("mantener");
                        ui.add(egui::DragValue::new(hold_ms).range(0..=60_000).suffix(" ms"));
                    }
                    Action::MouseDown { button } | Action::MouseUp { button } => mouse_picker(ui, i, button),
                    Action::MouseMove { dx, dy } => {
                        ui.label("X");
                        ui.add(egui::DragValue::new(dx).range(-5000..=5000));
                        ui.label("Y");
                        ui.add(egui::DragValue::new(dy).range(-5000..=5000));
                    }
                    Action::Wheel { delta } => {
                        ui.add(egui::DragValue::new(delta).range(-1200..=1200).speed(10));
                        ui.weak("(120 = una muesca arriba, -120 abajo)");
                    }
                    Action::Wait => {
                        ui.weak("solo espera");
                    }
                }
                if cap {
                    req.capture_step = Some(i);
                }
            });

            ui.horizontal(|ui| {
                if ui.add_enabled(i > 0, egui::Button::new("▲").small()).on_hover_text("Subir").clicked() {
                    move_up = Some(i);
                }
                if ui.add_enabled(i + 1 < len, egui::Button::new("▼").small()).on_hover_text("Bajar").clicked() {
                    move_down = Some(i);
                }
                if ui.small_button("⧉").on_hover_text("Duplicar").clicked() {
                    dup = Some(i);
                }
                if ui.small_button("✖").on_hover_text("Eliminar").clicked() {
                    remove = Some(i);
                }
            });
            ui.end_row();
        }
    });
    if let Some(i) = move_up {
        s.steps.swap(i, i - 1);
    }
    if let Some(i) = move_down {
        s.steps.swap(i, i + 1);
    }
    if let Some(i) = dup {
        let c = s.steps[i].clone();
        s.steps.insert(i + 1, c);
    }
    if let Some(i) = remove {
        s.steps.remove(i);
    }
}
