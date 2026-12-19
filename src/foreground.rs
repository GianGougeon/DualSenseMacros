//! Deteccion del ejecutable de la ventana en primer plano.

use std::time::Duration;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Nombre del .exe en primer plano (ej. "GTA5.exe"), o vacio si no se pudo leer.
pub fn foreground_exe() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return String::new();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return String::new();
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return String::new();
        }
        exe_name(&String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Se queda con el nombre de archivo de una ruta completa.
pub fn exe_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or("").to_string()
}

/// Revisa el primer plano periodicamente y avisa cuando cambia.
pub fn spawn<F: FnMut(String) + Send + 'static>(mut on_change: F) {
    std::thread::Builder::new()
        .name("primer-plano".into())
        .spawn(move || {
            let mut last = String::from("\0");
            loop {
                let exe = foreground_exe();
                if exe != last {
                    last = exe.clone();
                    on_change(exe);
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        })
        .expect("no se pudo crear el hilo de primer plano");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_file_name() {
        assert_eq!(exe_name(r"C:\Games\GTA V\GTA5.exe"), "GTA5.exe");
        assert_eq!(exe_name("notepad.exe"), "notepad.exe");
    }
}
