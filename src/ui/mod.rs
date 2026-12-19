//! Interfaz: barra superior, lista de juegos/scripts y editor.

mod editor;
mod grabacion;
mod lista;
pub mod mando;

use eframe::egui;
use crate::engine::{self, EngineMsg, EngineStatus, RunFlags};
use crate::hid::Connection;
use crate::pad::PadState;
use crate::recorder::PadRecorder;
use crate::script::{Library, Step};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Estado que actualizan los hilos de fondo.
pub struct Shared {
    pub conn: Connection,
    pub pad: PadState,
    pub fg_exe: String,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            conn: Connection::Disconnected,
            pad: PadState::default(),
            fg_exe: String::new(),
        }
    }
}

/// Que se esta por borrar (pide confirmacion).
#[derive(Clone, Copy)]
enum PendingDelete {
    Game(usize),
    Script(usize, usize),
}

pub struct App {
    lib: Library,
    tx: Sender<EngineMsg>,
    shared: Arc<Mutex<Shared>>,
    status: Arc<Mutex<EngineStatus>>,
    pad_rec: Arc<Mutex<Option<PadRecorder>>>,

    sel: Option<(usize, usize)>,
    sel_game: Option<usize>,
    new_game_name: Option<String>,
    rename_game: Option<(usize, String)>,
    pending_delete: Option<PendingDelete>,
    detect_exe: Option<(usize, Instant)>,
    error: Option<String>,

    rec: grabacion::RecState,
    test: Option<TestRun>,
}

enum TestRun {
    Countdown(Instant, Vec<Step>),
    Running(RunFlags),
}

impl App {
    pub fn new(
        lib: Library,
        tx: Sender<EngineMsg>,
        shared: Arc<Mutex<Shared>>,
        status: Arc<Mutex<EngineStatus>>,
        pad_rec: Arc<Mutex<Option<PadRecorder>>>,
    ) -> Self {
        engine::send_scripts(&tx, &lib);
        let sel_game = if lib.games.is_empty() { None } else { Some(0) };
        App {
            lib,
            tx,
            shared,
            status,
            pad_rec,
            sel: None,
            sel_game,
            new_game_name: None,
            rename_game: None,
            pending_delete: None,
            detect_exe: None,
            error: None,
            rec: grabacion::RecState::default(),
            test: None,
        }
    }

    fn pad(&self) -> PadState {
        self.shared.lock().map(|s| s.pad).unwrap_or_default()
    }

    /// Avisa al motor que cambiaron los scripts.
    fn sync_engine(&self) {
        engine::send_scripts(&self.tx, &self.lib);
    }

    fn report<T>(&mut self, r: std::io::Result<T>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.error = Some(e.to_string());
                None
            }
        }
    }

    fn save_script(&mut self, gi: usize, si: usize) {
        let r = self.lib.save_script(gi, si);
        self.report(r);
        self.sync_engine();
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let (conn, battery, fg) = {
            let s = self.shared.lock().unwrap();
            (s.conn, s.pad.battery, s.fg_exe.clone())
        };
        ui.horizontal(|ui| {
            let (color, text) = match conn {
                Connection::Disconnected => (egui::Color32::from_rgb(220, 80, 80), "DualSense: desconectado".to_string()),
                c => {
                    let bat = battery.map(|b| format!("  bateria {b}%")).unwrap_or_default();
                    (egui::Color32::from_rgb(80, 200, 120), format!("DualSense: {}{}", c.label(), bat))
                }
            };
            ui.colored_label(color, "●");
            ui.label(text);
            ui.separator();
            ui.label(format!("Primer plano: {}", if fg.is_empty() { "-" } else { &fg }));
            ui.separator();
            let mut on = self.lib.config.macros_enabled;
            let label = if on { "Macros ACTIVAS" } else { "Macros pausadas" };
            if ui.toggle_value(&mut on, label).changed() {
                self.lib.config.macros_enabled = on;
                let r = self.lib.save_config();
                self.report(r);
                let _ = self.tx.send(EngineMsg::Enabled(on));
            }
            if ui.button("Detener todo").clicked() {
                let _ = self.tx.send(EngineMsg::StopAll);
            }
            if ui.button("Abrir carpeta").on_hover_text(self.lib.root.display().to_string()).clicked() {
                let _ = std::process::Command::new("explorer").arg(&self.lib.root).spawn();
            }
            if ui.button("Recargar").on_hover_text("Volver a leer los archivos del disco").clicked() {
                let r = self.lib.reload();
                self.report(r);
                self.sel = None;
                self.sync_engine();
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(msg) = self.error.clone() {
            egui::Modal::new(egui::Id::unique("error")).show(ctx, |ui| {
                ui.heading("Error");
                ui.label(msg);
                if ui.button("Cerrar").clicked() {
                    self.error = None;
                }
            });
        }

        if let Some(del) = self.pending_delete {
            let what = match del {
                PendingDelete::Game(gi) => format!(
                    "el juego \"{}\" y sus {} scripts (se borra la carpeta)",
                    self.lib.games[gi].name,
                    self.lib.games[gi].scripts.len()
                ),
                PendingDelete::Script(gi, si) => format!("el script \"{}\"", self.lib.games[gi].scripts[si].name),
            };
            egui::Modal::new(egui::Id::unique("borrar")).show(ctx, |ui| {
                ui.heading("Confirmar");
                ui.label(format!("Se va a borrar {what}. No se puede deshacer."));
                ui.horizontal(|ui| {
                    if ui.button("Borrar").clicked() {
                        let r = match del {
                            PendingDelete::Game(gi) => {
                                self.sel = None;
                                self.sel_game = None;
                                self.lib.delete_game(gi)
                            }
                            PendingDelete::Script(gi, si) => {
                                self.sel = None;
                                self.lib.delete_script(gi, si)
                            }
                        };
                        self.report(r);
                        self.sync_engine();
                        self.pending_delete = None;
                    }
                    if ui.button("Cancelar").clicked() {
                        self.pending_delete = None;
                    }
                });
            });
        }

        // Prueba del script con cuenta regresiva.
        let mut clear = false;
        match &mut self.test {
            Some(TestRun::Countdown(start, steps)) => {
                let left = 3.0 - start.elapsed().as_secs_f32();
                if left <= 0.0 {
                    let flags = engine::spawn_run(std::mem::take(steps), false);
                    self.test = Some(TestRun::Running(flags));
                } else {
                    egui::Modal::new(egui::Id::unique("prueba")).show(ctx, |ui| {
                        ui.heading("Probar script");
                        ui.label(format!("Cambia a la ventana donde quieras probar. Empieza en {:.1} s", left));
                        if ui.button("Cancelar").clicked() {
                            clear = true;
                        }
                    });
                }
            }
            Some(TestRun::Running(flags)) => {
                if flags.done.load(Ordering::Relaxed) {
                    clear = true;
                } else {
                    egui::Window::new("Probando...")
                        .collapsible(false)
                        .resizable(false)
                        .show(ctx, |ui| {
                            if ui.button("Detener").clicked() {
                                flags.cancel.store(true, Ordering::Relaxed);
                            }
                        });
                }
            }
            None => {}
        }
        if clear {
            self.test = None;
        }

        grabacion::show(self, ctx);
    }

    fn check_detect_exe(&mut self) {
        if let Some((gi, start)) = self.detect_exe {
            if start.elapsed() >= Duration::from_secs(5) {
                let exe = self.shared.lock().unwrap().fg_exe.clone();
                if gi < self.lib.games.len() && !exe.is_empty() {
                    self.lib.games[gi].config.exe = exe;
                    let r = self.lib.save_game_config(gi);
                    self.report(r);
                    self.sync_engine();
                }
                self.detect_exe = None;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.check_detect_exe();

        egui::Panel::top("barra").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::left("lista").default_size(300.0).show(ui, |ui| {
            lista::show(self, ui);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            editor::show(self, ui);
        });
        self.dialogs(&ctx);

        // Refresco periodico (estado del motor, cuentas regresivas).
        let fast = self.test.is_some() || self.rec.is_busy() || self.detect_exe.is_some();
        ctx.request_repaint_after(Duration::from_millis(if fast { 50 } else { 250 }));
    }
}
