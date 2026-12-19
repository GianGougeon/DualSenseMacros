//! Panel izquierdo: juegos (carpetas) y sus scripts.

use eframe::egui;
use super::{App, PendingDelete};
use crate::script::{GameMode, Script};
use std::time::Instant;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.heading("Juegos");
        if ui.button("+ Juego").clicked() {
            app.new_game_name = Some(String::new());
        }
    });

    if let Some(name) = &mut app.new_game_name {
        let mut create = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            let r = ui.text_edit_singleline(name);
            r.request_focus();
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                create = true;
            }
            if ui.button("Crear").clicked() {
                create = true;
            }
            if ui.button("X").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                cancel = true;
            }
        });
        if create && !name.trim().is_empty() {
            let n = name.clone();
            let r = app.lib.create_game(&n);
            if let Some(gi) = app.report(r) {
                app.sel_game = Some(gi);
                app.sel = None;
            }
            app.new_game_name = None;
        } else if cancel {
            app.new_game_name = None;
        }
    }
    ui.separator();

    let running = app.status.lock().map(|s| s.running.clone()).unwrap_or_default();
    let fg = app.shared.lock().map(|s| s.fg_exe.clone()).unwrap_or_default();

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for gi in 0..app.lib.games.len() {
            if gi >= app.lib.games.len() {
                break;
            }
            game_block(app, ui, gi, &running, &fg);
        }
    });
}

fn game_block(app: &mut App, ui: &mut egui::Ui, gi: usize, running: &std::collections::HashSet<String>, fg: &str) {
    let game = &app.lib.games[gi];
    let active_now = match game.config.mode {
        GameMode::Always => true,
        GameMode::Off => false,
        GameMode::Foreground => !game.config.exe.is_empty() && game.config.exe.eq_ignore_ascii_case(fg),
    };
    let dot = if active_now { "●" } else { "○" };
    let title = format!("{dot} {}  ({})", game.name, game.scripts.len());
    let header = egui::CollapsingHeader::new(title)
        .id_salt(("juego", gi))
        .default_open(app.sel_game == Some(gi))
        .show(ui, |ui| {
            game_settings(app, ui, gi);
            ui.add_space(4.0);

            let mut toggled = None;
            let mut select = None;
            let mut duplicate = None;
            let mut delete = None;
            for si in 0..app.lib.games[gi].scripts.len() {
                let key = format!("{}/{}", app.lib.games[gi].name, app.lib.games[gi].scripts[si].file);
                let s = &mut app.lib.games[gi].scripts[si];
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut s.enabled, "").on_hover_text("Activar / desactivar").changed() {
                        toggled = Some(si);
                    }
                    let run = if running.contains(&key) { "▶ " } else { "" };
                    let text = format!("{run}{}", s.name);
                    let r = ui
                        .selectable_label(app.sel == Some((gi, si)), text)
                        .on_hover_text(s.trigger.describe());
                    if r.clicked() {
                        select = Some(si);
                    }
                    r.context_menu(|ui| {
                        if ui.button("Duplicar").clicked() {
                            duplicate = Some(si);
                            ui.close();
                        }
                        if ui.button("Eliminar").clicked() {
                            delete = Some(si);
                            ui.close();
                        }
                    });
                });
            }
            if let Some(si) = toggled {
                app.save_script(gi, si);
            }
            if let Some(si) = select {
                app.sel = Some((gi, si));
                app.sel_game = Some(gi);
            }
            if let Some(si) = duplicate {
                let mut copy = app.lib.games[gi].scripts[si].clone();
                copy.name = format!("{} copia", copy.name);
                copy.file.clear();
                copy.enabled = false;
                let r = app.lib.add_script(gi, copy);
                if let Some(new) = app.report(r) {
                    app.sel = Some((gi, new));
                }
                app.sync_engine();
            }
            if let Some(si) = delete {
                app.pending_delete = Some(PendingDelete::Script(gi, si));
            }

            ui.horizontal(|ui| {
                if ui.button("+ Script").clicked() {
                    let r = app.lib.add_script(gi, Script::default());
                    if let Some(si) = app.report(r) {
                        app.sel = Some((gi, si));
                        app.sel_game = Some(gi);
                    }
                    app.sync_engine();
                }
                if ui.button("Renombrar").clicked() {
                    app.rename_game = Some((gi, app.lib.games[gi].name.clone()));
                }
                if ui.button("Borrar juego").clicked() {
                    app.pending_delete = Some(PendingDelete::Game(gi));
                }
            });

            if let Some((rg, name)) = &mut app.rename_game {
                if *rg == gi {
                    let mut done = false;
                    let mut cancel = false;
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(name);
                        done = ui.button("OK").clicked();
                        cancel = ui.button("X").clicked();
                    });
                    if done {
                        let n = name.clone();
                        let r = app.lib.rename_game(gi, &n);
                        app.report(r);
                        app.rename_game = None;
                        app.sel = None;
                        app.sync_engine();
                    } else if cancel {
                        app.rename_game = None;
                    }
                }
            }
        });
    if header.header_response.clicked() {
        app.sel_game = Some(gi);
    }
}

fn game_settings(app: &mut App, ui: &mut egui::Ui, gi: usize) {
    let mut changed = false;
    let detecting = app.detect_exe;
    let cfg = &mut app.lib.games[gi].config;
    ui.horizontal(|ui| {
        ui.label("Activo:");
        egui::ComboBox::from_id_salt(("modo", gi))
            .selected_text(cfg.mode.label())
            .show_ui(ui, |ui| {
                for m in [GameMode::Always, GameMode::Foreground, GameMode::Off] {
                    changed |= ui.selectable_value(&mut cfg.mode, m, m.label()).changed();
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label("Ejecutable:");
        let r = ui.add(egui::TextEdit::singleline(&mut cfg.exe).hint_text("GTA5.exe").desired_width(110.0));
        changed |= r.lost_focus();
        match detecting {
            Some((g, t)) if g == gi => {
                let left = 5.0 - t.elapsed().as_secs_f32();
                ui.label(format!("cambia al juego... {:.0}", left.max(0.0)));
            }
            _ => {
                if ui
                    .button("Detectar")
                    .on_hover_text("Tenes 5 segundos para poner el juego en primer plano")
                    .clicked()
                {
                    app.detect_exe = Some((gi, Instant::now()));
                }
            }
        }
    });
    if changed {
        let r = app.lib.save_game_config(gi);
        app.report(r);
        app.sync_engine();
    }
}
