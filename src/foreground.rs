//! Deteccion del ejecutable de la ventana en primer plano.

use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Lo que se sabe de la ventana en primer plano.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Foreground {
    /// Nombre del .exe (ej. "GTA5.exe"), o vacio si no se pudo leer.
    pub exe: String,
    /// Corre como administrador y esta app no: Windows bloquea las teclas que mandamos.
    pub blocked: bool,
}

/// Indica si el token del proceso esta elevado. `None` si no se puede leer
/// (pasa justamente cuando el proceso es elevado y nosotros no).
unsafe fn token_elevated(process: HANDLE) -> Option<bool> {
    let mut token: HANDLE = std::ptr::null_mut();
    if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
        return None;
    }
    let mut info = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut len = 0u32;
    let ok = GetTokenInformation(
        token,
        TokenElevation,
        &mut info as *mut _ as *mut _,
        std::mem::size_of::<TOKEN_ELEVATION>() as u32,
        &mut len,
    );
    CloseHandle(token);
    (ok != 0).then_some(info.TokenIsElevated != 0)
}

/// Esta app corre como administrador.
pub fn self_elevated() -> bool {
    unsafe { token_elevated(GetCurrentProcess()).unwrap_or(false) }
}

/// Datos de la ventana en primer plano.
pub fn foreground(we_are_elevated: bool) -> Foreground {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return Foreground::default();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return Foreground::default();
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return Foreground::default();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        let blocked = !we_are_elevated
            && match token_elevated(h) {
                Some(e) => e,
                None => GetLastError() == ERROR_ACCESS_DENIED,
            };
        CloseHandle(h);
        if ok == 0 {
            return Foreground::default();
        }
        Foreground {
            exe: exe_name(&String::from_utf16_lossy(&buf[..len as usize])),
            blocked,
        }
    }
}

/// Se queda con el nombre de archivo de una ruta completa.
pub fn exe_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or("").to_string()
}

/// Revisa el primer plano periodicamente y avisa cuando cambia.
pub fn spawn<F: FnMut(Foreground) + Send + 'static>(mut on_change: F) {
    std::thread::Builder::new()
        .name("primer-plano".into())
        .spawn(move || {
            let elevated = self_elevated();
            let mut last = Foreground {
                exe: "\0".into(),
                blocked: false,
            };
            loop {
                let fg = foreground(elevated);
                if fg != last {
                    last = fg.clone();
                    on_change(fg);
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

    #[test]
    fn reads_own_elevation() {
        // No importa el valor: solo que se pueda leer sin fallar.
        let _ = self_elevated();
    }
}
