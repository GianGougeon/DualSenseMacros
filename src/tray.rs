//! Icono en la bandeja del sistema, instancia unica e inicio con Windows.
//!
//! La ventana oculta de la bandeja tambien sirve para que una segunda copia de la
//! app le pida a la primera que se muestre.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Lo que se elige desde el icono de la bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    ToggleMacros,
    StopAll,
    Quit,
}

const CLASS: &str = "DualSenseMacrosTray";
const MUTEX: &str = "Local\\DualSenseMacros.Instancia";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "DualSense Macros";

const WM_TRAY: u32 = WM_APP + 1;
/// Mensaje que manda una segunda copia de la app para mostrar la ventana.
const WM_SHOW_ME: u32 = WM_APP + 2;
const WM_NOTIFY_TEXT: u32 = WM_APP + 3;

const ID_SHOW: usize = 1;
const ID_TOGGLE: usize = 2;
const ID_STOP: usize = 3;
const ID_QUIT: usize = 4;

/// Pide a Windows que dibuje oscuros los menus propios (clic derecho y bandeja).
/// Usa funciones sin documentar de uxtheme (por numero); si no estan, no hace nada.
pub fn use_dark_menus() {
    // SAFETY: se buscan por ordinal en uxtheme.dll y solo se llaman si existen,
    // con la firma que usan Explorer y el Bloc de notas: SetPreferredAppMode(i32) y FlushMenuThemes().
    unsafe {
        let lib = LoadLibraryW(wide("uxtheme.dll").as_ptr());
        if lib.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(lib, 135usize as *const u8) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set_mode(2); // 2 = siempre oscuro (la app no tiene tema claro)
        }
        if let Some(f) = GetProcAddress(lib, 136usize as *const u8) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_into(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

struct State {
    events: Sender<TrayEvent>,
    macros_on: Arc<AtomicBool>,
}

static STATE: OnceLock<State> = OnceLock::new();
static HWND_TRAY: AtomicIsize = AtomicIsize::new(0);
static PENDING_TEXT: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

// ---------------------------------------------------------------------------
// Instancia unica
// ---------------------------------------------------------------------------

/// Devuelve `false` si ya hay otra copia abierta (y le pide que se muestre).
pub fn claim_single_instance() -> bool {
    unsafe {
        let name = wide(MUTEX);
        let h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS {
            // El mutex queda abierto mientras viva el proceso.
            return true;
        }
        let class = wide(CLASS);
        let other = FindWindowW(class.as_ptr(), std::ptr::null());
        if !other.is_null() {
            PostMessageW(other, WM_SHOW_ME, 0, 0);
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Inicio con Windows
// ---------------------------------------------------------------------------

/// Esta registrada para arrancar con Windows.
pub fn autostart_enabled() -> bool {
    unsafe {
        let key = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let mut size = 0u32;
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        ) == ERROR_SUCCESS
    }
}

/// Agrega o quita la app del inicio de Windows (arranca minimizada en la bandeja).
pub fn set_autostart(on: bool) -> std::io::Result<()> {
    unsafe {
        let key = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let mut hkey: HKEY = std::ptr::null_mut();
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if r != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(r as i32));
        }
        let r = if on {
            let exe = std::env::current_exe()?;
            let cmd = wide(&format!("\"{}\" --minimized", exe.display()));
            RegSetValueExW(
                hkey,
                value.as_ptr(),
                0,
                REG_SZ,
                cmd.as_ptr() as *const u8,
                (cmd.len() * 2) as u32,
            )
        } else {
            match RegDeleteValueW(hkey, value.as_ptr()) {
                ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                r => r,
            }
        };
        RegCloseKey(hkey);
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(r as i32))
        }
    }
}

// ---------------------------------------------------------------------------
// Icono de la bandeja
// ---------------------------------------------------------------------------

unsafe fn app_icon() -> HICON {
    // El icono del .exe (recurso 1, lo agrega build.rs).
    let icon = LoadIconW(GetModuleHandleW(std::ptr::null()), 1 as PCWSTR);
    if icon.is_null() {
        LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
    } else {
        icon
    }
}

unsafe fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

unsafe fn add_icon(hwnd: HWND) {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = app_icon();
    copy_into(&mut nid.szTip, "DualSense Macros");
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn show_menu(hwnd: HWND) {
    let Some(st) = STATE.get() else { return };
    let menu = CreatePopupMenu();
    let show = wide("Mostrar DualSense Macros");
    let toggle = wide("Macros activas");
    let stop = wide("Detener todo");
    let quit = wide("Salir");
    AppendMenuW(menu, MF_STRING, ID_SHOW, show.as_ptr());
    let checked = if st.macros_on.load(Ordering::Relaxed) {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    AppendMenuW(menu, MF_STRING | checked, ID_TOGGLE, toggle.as_ptr());
    AppendMenuW(menu, MF_STRING, ID_STOP, stop.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, ID_QUIT, quit.as_ptr());
    SetMenuDefaultItem(menu, ID_SHOW as u32, 0);
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // Sin esto el menu no se cierra al hacer clic afuera.
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    DestroyMenu(menu);
    let ev = match cmd as usize {
        ID_SHOW => Some(TrayEvent::Show),
        ID_TOGGLE => Some(TrayEvent::ToggleMacros),
        ID_STOP => Some(TrayEvent::StopAll),
        ID_QUIT => Some(TrayEvent::Quit),
        _ => None,
    };
    if let Some(ev) = ev {
        let _ = st.events.send(ev);
    }
}

fn send(ev: TrayEvent) {
    if let Some(st) = STATE.get() {
        let _ = st.events.send(ev);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
    let taskbar = *TASKBAR_CREATED.get_or_init(|| {
        let name = wide("TaskbarCreated");
        RegisterWindowMessageW(name.as_ptr())
    });
    match msg {
        WM_TRAY => {
            match (lp as u32) & 0xFFFF {
                WM_LBUTTONDBLCLK | WM_LBUTTONUP => send(TrayEvent::Show),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_SHOW_ME => {
            send(TrayEvent::Show);
            0
        }
        WM_NOTIFY_TEXT => {
            if let Some((title, text)) = PENDING_TEXT.lock().ok().and_then(|mut p| p.take()) {
                let mut nid = icon_data(hwnd);
                nid.uFlags = NIF_INFO;
                nid.dwInfoFlags = NIIF_INFO;
                copy_into(&mut nid.szInfoTitle, &title);
                copy_into(&mut nid.szInfo, &text);
                Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
            0
        }
        WM_CLOSE => {
            let nid = icon_data(hwnd);
            Shell_NotifyIconW(NIM_DELETE, &nid);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        m if m == taskbar && m != 0 => {
            // El Explorador se reinicio: hay que volver a poner el icono.
            add_icon(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Crea el icono de la bandeja en su propio hilo.
pub fn spawn(events: Sender<TrayEvent>, macros_on: Arc<AtomicBool>) {
    let _ = STATE.set(State { events, macros_on });
    std::thread::Builder::new()
        .name("bandeja".into())
        .spawn(|| unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let class = wide(CLASS);
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinst;
            wc.lpszClassName = class.as_ptr();
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }
            // Si esta copia corre como administrador, una copia normal igual puede pedirle
            // que se muestre (Windows filtra los mensajes de procesos con menos permisos).
            ChangeWindowMessageFilterEx(hwnd, WM_SHOW_ME, MSGFLT_ALLOW, std::ptr::null_mut());
            HWND_TRAY.store(hwnd as isize, Ordering::Relaxed);
            add_icon(hwnd);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .expect("no se pudo crear el hilo de la bandeja");
}

/// Muestra un globo de notificacion desde el icono de la bandeja.
pub fn notify(title: &str, text: &str) {
    let hwnd = HWND_TRAY.load(Ordering::Relaxed);
    if hwnd == 0 {
        return;
    }
    if let Ok(mut p) = PENDING_TEXT.lock() {
        *p = Some((title.to_string(), text.to_string()));
    }
    unsafe {
        PostMessageW(hwnd as HWND, WM_NOTIFY_TEXT, 0, 0);
    }
}

/// Quita el icono de la bandeja (al salir).
pub fn remove() {
    let hwnd = HWND_TRAY.swap(0, Ordering::Relaxed);
    if hwnd != 0 {
        unsafe {
            SendMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
        }
    }
}

/// Trae al frente la ventana principal (busca por titulo).
pub fn bring_to_front(title: &str) {
    unsafe {
        let t = wide(title);
        let hwnd = FindWindowW(std::ptr::null(), t.as_ptr());
        if !hwnd.is_null() {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }
}
