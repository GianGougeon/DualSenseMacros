#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod foreground;
mod hid;
mod keys;
mod output;
mod pad;
mod recorder;
mod script;
mod ui;

use eframe::egui;
use engine::{EngineMsg, EngineStatus};
use recorder::PadRecorder;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use ui::Shared;

fn main() -> eframe::Result {
    let lib = match script::Library::load(script::default_root()) {
        Ok(lib) => lib,
        Err(e) => {
            eprintln!("No se pudo abrir la carpeta de scripts: {e}");
            std::process::exit(1);
        }
    };

    let shared = Arc::new(Mutex::new(Shared::default()));
    let status = Arc::new(Mutex::new(EngineStatus::default()));
    let pad_rec: Arc<Mutex<Option<PadRecorder>>> = Arc::new(Mutex::new(None));
    let egui_ctx: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    let (tx, rx) = mpsc::channel::<EngineMsg>();

    engine::spawn(rx, status.clone(), lib.config.macros_enabled);

    {
        let shared = shared.clone();
        let pad_rec = pad_rec.clone();
        let ctx = egui_ctx.clone();
        let tx = tx.clone();
        hid::spawn(move |conn, state| {
            let pad = state.unwrap_or_default();
            let changed = {
                let mut s = shared.lock().unwrap();
                let (a, b) = (s.pad, pad);
                // La bateria cambia sola: no cuenta como cambio visible.
                let changed = s.conn != conn
                    || a.buttons != b.buttons
                    || (a.lx, a.ly, a.rx, a.ry, a.l2, a.r2) != (b.lx, b.ly, b.rx, b.ry, b.l2, b.r2);
                s.conn = conn;
                s.pad = pad;
                changed
            };
            let _ = tx.send(EngineMsg::Pad(pad));
            if let Some(r) = pad_rec.lock().unwrap().as_mut() {
                r.feed(&pad);
            }
            if changed {
                if let Some(c) = ctx.get() {
                    c.request_repaint();
                }
            }
        });
    }

    {
        let shared = shared.clone();
        let tx = tx.clone();
        foreground::spawn(move |exe| {
            shared.lock().unwrap().fg_exe = exe.clone();
            let _ = tx.send(EngineMsg::Foreground(exe));
        });
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("DualSense Macros")
            .with_inner_size([1200.0, 820.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "DualSense Macros",
        options,
        Box::new(move |cc| {
            let _ = egui_ctx.set(cc.egui_ctx.clone());
            Ok(Box::new(ui::App::new(lib, tx, shared, status, pad_rec)))
        }),
    )
}
