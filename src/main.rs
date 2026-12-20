#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod feedback;
mod filedialog;
mod foreground;
mod hid;
mod keys;
mod output;
mod overlay;
mod pad;
mod recorder;
mod script;
mod tray;
mod ui;

use engine::{EngineMsg, EngineStatus};
use recorder::PadRecorder;
use std::sync::{mpsc, Arc, Mutex};
use ui::Shared;

fn main() -> Result<(), slint::PlatformError> {
    // Con otra carpeta de datos (DUALSENSE_MACROS_DIR, para pruebas) es otra instancia.
    let own_dir = std::env::var_os("DUALSENSE_MACROS_DIR").is_some_and(|d| !d.is_empty());
    if !own_dir && !tray::claim_single_instance() {
        // Ya habia una copia abierta: se le pidio que se muestre.
        return Ok(());
    }
    let start_minimized = std::env::args().any(|a| a == "--minimized");
    tray::use_dark_menus();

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
    let (tx, rx) = mpsc::channel::<EngineMsg>();

    let (out_tx, out_rx) = std::sync::mpsc::channel();
    engine::spawn(rx, status.clone(), lib.config.macros_enabled, out_tx);

    {
        let shared = shared.clone();
        let pad_rec = pad_rec.clone();
        let tx = tx.clone();
        hid::spawn(
            move |conn, state| {
                let pad = state.unwrap_or_default();
                {
                    let mut s = shared.lock().unwrap();
                    s.conn = conn;
                    s.pad = pad;
                }
                let _ = tx.send(EngineMsg::Pad(pad));
                if let Some(r) = pad_rec.lock().unwrap().as_mut() {
                    r.feed(&pad);
                }
            },
            out_rx,
        );
    }

    {
        let shared = shared.clone();
        let tx = tx.clone();
        foreground::spawn(move |fg| {
            let exe = fg.exe.clone();
            {
                let mut s = shared.lock().unwrap();
                s.fg_exe = fg.exe;
                s.fg_blocked = fg.blocked;
            }
            let _ = tx.send(EngineMsg::Foreground(exe));
        });
    }

    let exit_tx = tx.clone();
    let r = ui::run(lib, tx, shared, status, pad_rec, start_minimized);
    // Devuelve los gatillos a la normalidad antes de salir (el hilo del mando los escribe).
    let _ = exit_tx.send(EngineMsg::Shutdown);
    std::thread::sleep(std::time::Duration::from_millis(200));
    r
}
