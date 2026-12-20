//! Dialogos de Windows para elegir donde guardar o que archivo abrir.

use std::path::PathBuf;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Filtro "Descripcion\0*.ext\0\0" para el dialogo.
fn filter(desc: &str, ext: &str) -> Vec<u16> {
    let mut f: Vec<u16> = format!("{desc} (*.{ext})").encode_utf16().collect();
    f.push(0);
    f.extend(format!("*.{ext}").encode_utf16());
    f.extend([0, 0]);
    f
}

/// Arma y muestra el dialogo. `name` es el nombre propuesto (solo al guardar).
fn run(save: bool, title: &str, name: &str, desc: &str, ext: &str) -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    for (i, c) in name.encode_utf16().take(buf.len() - 1).enumerate() {
        buf[i] = c;
    }
    let title = wide(title);
    let filter = filter(desc, ext);
    let def_ext = wide(ext);
    let dir = dirs::document_dir().map(|d| wide(&d.to_string_lossy()));
    // SAFETY: todos los punteros apuntan a buffers vivos durante la llamada (modal).
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = GetActiveWindow();
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.lpstrDefExt = def_ext.as_ptr();
        if let Some(d) = &dir {
            ofn.lpstrInitialDir = d.as_ptr();
        }
        ofn.Flags = OFN_NOCHANGEDIR
            | if save {
                OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST
            } else {
                OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
            };
        let ok = if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        };
        if ok == 0 {
            return None;
        }
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Pregunta donde guardar. Devuelve None si se cancelo.
pub fn save(title: &str, name: &str, desc: &str, ext: &str) -> Option<PathBuf> {
    run(true, title, name, desc, ext)
}

/// Pregunta que archivo abrir. Devuelve None si se cancelo.
pub fn open(title: &str, desc: &str, ext: &str) -> Option<PathBuf> {
    run(false, title, "", desc, ext)
}
