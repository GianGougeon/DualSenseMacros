//! Dialogos de grabacion (mando y teclado) y captura de teclas.

use eframe::egui;
use super::{mando, App};
use crate::engine::EngineMsg;
use crate::keys::Key;
use crate::output::MouseButton;
use crate::recorder::{self, HookMode, PadEvent, PadInput, PadRecorder, Target};
use crate::script::{Action, Step};

/// Asignacion de teclas a lo grabado en el mando.
pub struct Mapping {
    gi: usize,
    si: usize,
    events: Vec<PadEvent>,
    inputs: Vec<PadInput>,
    targets: Vec<Target>,
    capturing: Option<usize>,
}

/// Pasos grabados esperando que el usuario decida que hacer.
pub struct RecResult {
    gi: usize,
    si: usize,
    steps: Vec<Step>,
}

#[derive(Default)]
pub struct RecState {
    /// Captura de una tecla para un paso: (juego, script, paso).
    pub capture: Option<(usize, usize, usize)>,
    kb: Option<(usize, usize)>,
    pad: Option<(usize, usize)>,
    mapping: Option<Mapping>,
    result: Option<RecResult>,
    pub opt_mouse: bool,
    pub opt_moves: bool,
}

impl RecState {
    pub fn is_busy(&self) -> bool {
        self.capture.is_some() || self.kb.is_some() || self.pad.is_some() || self.mapping.is_some() || self.result.is_some()
    }
}

pub fn start_capture(app: &mut App, gi: usize, si: usize, step: usize) {
    recorder::hook_start(HookMode::Capture, app.lib.config.stop_record_key);
    app.rec.capture = Some((gi, si, step));
}

pub fn start_kb(app: &mut App, gi: usize, si: usize) {
    let mode = HookMode::Record {
        mouse: app.rec.opt_mouse,
        moves: app.rec.opt_mouse && app.rec.opt_moves,
    };
    recorder::hook_start(mode, app.lib.config.stop_record_key);
    app.rec.capture = None;
    app.rec.kb = Some((gi, si));
}

pub fn start_pad(app: &mut App, gi: usize, si: usize) {
    let _ = app.tx.send(EngineMsg::Paused(true));
    *app.pad_rec.lock().unwrap() = Some(PadRecorder::new(app.pad()));
    app.rec.pad = Some((gi, si));
}

fn target_label(t: Target) -> String {
    match t {
        Target::None => "(ninguna)".into(),
        Target::Key(k) => format!("Tecla {}", k.name()),
        Target::Mouse(b) => b.label().into(),
    }
}

fn valid(app: &App, gi: usize, si: usize) -> bool {
    gi < app.lib.games.len() && si < app.lib.games[gi].scripts.len()
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    capture_poll(app);
    keyboard_dialog(app, ctx);
    pad_dialog(app, ctx);
    mapping_dialog(app, ctx);
    result_dialog(app, ctx);
}

fn capture_poll(app: &mut App) {
    if let Some((gi, si, step)) = app.rec.capture {
        if recorder::hook_finished() {
            let res = recorder::hook_stop();
            app.rec.capture = None;
            if let (Some(k), true) = (res.and_then(|r| r.captured), valid(app, gi, si)) {
                if let Some(st) = app.lib.games[gi].scripts[si].steps.get_mut(step) {
                    match &mut st.action {
                        Action::KeyTap { key, .. } | Action::KeyDown { key } | Action::KeyUp { key } => *key = k,
                        _ => {}
                    }
                    app.save_script(gi, si);
                }
            }
        }
    }
    if let Some(m) = &mut app.rec.mapping {
        if let Some(i) = m.capturing {
            if recorder::hook_finished() {
                if let Some(k) = recorder::hook_stop().and_then(|r| r.captured) {
                    m.targets[i] = Target::Key(k);
                }
                m.capturing = None;
            }
        }
    }
}

fn keyboard_dialog(app: &mut App, ctx: &egui::Context) {
    let Some((gi, si)) = app.rec.kb else { return };
    let mut stop = recorder::hook_finished();
    let stop_key = app.lib.config.stop_record_key.name();
    egui::Modal::new(egui::Id::unique("grabar_teclado")).show(ctx, |ui| {
        ui.heading("Grabando teclado");
        ui.label(format!("Cambia a la ventana que quieras y toca las teclas. Presiona {stop_key} para terminar."));
        ui.label(format!("Eventos grabados: {}", recorder::hook_event_count()));
        if ui.button("Detener").clicked() {
            stop = true;
        }
    });
    if stop {
        app.rec.kb = None;
        if let Some(res) = recorder::hook_stop() {
            let steps = recorder::timed_to_steps(&res.events);
            if !steps.is_empty() {
                app.rec.result = Some(RecResult { gi, si, steps });
            }
        }
    }
}

fn pad_dialog(app: &mut App, ctx: &egui::Context) {
    let Some((gi, si)) = app.rec.pad else { return };
    let pad = app.pad();
    let count = app.pad_rec.lock().unwrap().as_ref().map_or(0, |r| r.events.len());
    let mut stop = false;
    let mut cancel = false;
    egui::Modal::new(egui::Id::unique("grabar_mando")).show(ctx, |ui| {
        ui.heading("Grabando el mando");
        ui.label("Presiona la secuencia en el DualSense con los tiempos que quieras.");
        ui.label("Tambien se graban las direcciones de los sticks.");
        mando::draw_pad(ui, &pad, &[], 420.0);
        ui.label(format!("Eventos grabados: {count}"));
        ui.horizontal(|ui| {
            stop = ui.button("Detener y asignar teclas").clicked();
            cancel = ui.button("Cancelar").clicked();
        });
    });
    if stop || cancel {
        app.rec.pad = None;
        let _ = app.tx.send(EngineMsg::Paused(false));
        let rec = app.pad_rec.lock().unwrap().take();
        if let (true, Some(rec)) = (stop, rec) {
            let inputs = rec.inputs();
            if !inputs.is_empty() {
                app.rec.mapping = Some(Mapping {
                    gi,
                    si,
                    targets: vec![Target::None; inputs.len()],
                    inputs,
                    events: rec.events,
                    capturing: None,
                });
            }
        }
    }
}

fn mapping_dialog(app: &mut App, ctx: &egui::Context) {
    let Some(m) = &mut app.rec.mapping else { return };
    let mut create = false;
    let mut cancel = false;
    let mut start_capture = None;
    egui::Modal::new(egui::Id::unique("asignar")).show(ctx, |ui| {
        ui.heading("Asignar teclas");
        ui.label("Elegi que tecla o boton del raton manda cada entrada grabada del mando.");
        ui.add_space(6.0);
        egui::Grid::new("mapeo").striped(true).num_columns(3).show(ui, |ui| {
            for i in 0..m.inputs.len() {
                ui.label(m.inputs[i].label());
                let t = &mut m.targets[i];
                egui::ComboBox::from_id_salt(("mapeo", i))
                    .selected_text(target_label(*t))
                    .height(300.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(t, Target::None, target_label(Target::None));
                        for b in MouseButton::ALL {
                            ui.selectable_value(t, Target::Mouse(b), b.label());
                        }
                        for k in Key::all() {
                            ui.selectable_value(t, Target::Key(k), format!("Tecla {}", k.name()));
                        }
                    });
                if m.capturing == Some(i) {
                    ui.colored_label(egui::Color32::from_rgb(255, 190, 0), "presiona una tecla...");
                } else if ui.button("Capturar").clicked() {
                    start_capture = Some(i);
                }
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            create = ui
                .add_enabled(m.targets.iter().any(|t| *t != Target::None), egui::Button::new("Crear pasos"))
                .clicked();
            cancel = ui.button("Cancelar").clicked();
        });
    });
    if let Some(i) = start_capture {
        recorder::hook_start(HookMode::Capture, app.lib.config.stop_record_key);
        m.capturing = Some(i);
    }
    if create {
        let map: Vec<(PadInput, Target)> = m.inputs.iter().copied().zip(m.targets.iter().copied()).collect();
        let lookup = move |inp: PadInput| map.iter().find(|(i, _)| *i == inp).map_or(Target::None, |(_, t)| *t);
        let steps = recorder::pad_events_to_steps(&m.events, &lookup);
        app.rec.result = Some(RecResult { gi: m.gi, si: m.si, steps });
    }
    if create || cancel {
        if m.capturing.is_some() {
            recorder::hook_stop();
        }
        app.rec.mapping = None;
    }
}

fn result_dialog(app: &mut App, ctx: &egui::Context) {
    let Some(r) = &app.rec.result else { return };
    let (gi, si, n) = (r.gi, r.si, r.steps.len());
    let mut choice = 0;
    egui::Modal::new(egui::Id::unique("resultado")).show(ctx, |ui| {
        ui.heading("Grabacion lista");
        ui.label(format!("Se grabaron {n} pasos."));
        ui.horizontal(|ui| {
            if ui.button("Reemplazar pasos").clicked() {
                choice = 1;
            }
            if ui.button("Agregar al final").clicked() {
                choice = 2;
            }
            if ui.button("Descartar").clicked() {
                choice = 3;
            }
        });
    });
    if choice == 0 {
        return;
    }
    let r = app.rec.result.take().unwrap();
    if choice != 3 && valid(app, gi, si) {
        let steps = &mut app.lib.games[gi].scripts[si].steps;
        if choice == 1 {
            *steps = r.steps;
        } else {
            steps.extend(r.steps);
        }
        app.save_script(gi, si);
    }
}
