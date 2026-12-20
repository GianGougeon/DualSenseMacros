//! Aviso en pantalla: un cartel chico encima de todo (tambien de los juegos en ventana)
//! que se desvanece solo. No roba el foco y los clics lo atraviesan.
//!
//! No se ve en juegos con pantalla completa exclusiva: para eso hay que usar
//! "ventana sin bordes" en el juego.

use serde::{Deserialize, Serialize};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Esquina de la pantalla donde aparece el aviso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Corner; 4] = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];
}

/// Cuanto queda visible el aviso y cuanto tarda en desvanecerse.
const VISIBLE: Duration = Duration::from_millis(1100);
const FADE: Duration = Duration::from_millis(400);
/// Opacidad maxima (0-255).
const ALPHA: u8 = 235;

const CLASS: &str = "DualSenseMacrosAviso";

struct Notice {
    text: String,
    corner: Corner,
}

static TX: OnceLock<Mutex<Sender<Notice>>> = OnceLock::new();
/// Texto que dibuja la ventana (lo lee WM_PAINT).
static TEXT: Mutex<Vec<u16>> = Mutex::new(Vec::new());

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Muestra un aviso (crea la ventana la primera vez).
pub fn show(text: impl Into<String>, corner: Corner) {
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new()
            .name("aviso".into())
            .spawn(move || run(rx));
        Mutex::new(tx)
    });
    if let Ok(tx) = tx.lock() {
        let _ = tx.send(Notice {
            text: text.into(),
            corner,
        });
    }
}

/// Colores en formato COLORREF (0x00BBGGRR).
const BG: COLORREF = 0x0028_2220;
const ACCENT: COLORREF = 0x00FF_7E3D;
const FG: COLORREF = 0x00EF_EBE9;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let scale = GetDeviceCaps(dc, LOGPIXELSY as _) as f32 / 96.0;
            let bg = CreateSolidBrush(BG);
            FillRect(dc, &rc, bg);
            DeleteObject(bg as _);
            let bar = CreateSolidBrush(ACCENT);
            let bar_rc = RECT {
                left: 0,
                top: 0,
                right: (4.0 * scale) as i32,
                bottom: rc.bottom,
            };
            FillRect(dc, &bar_rc, bar);
            DeleteObject(bar as _);
            let font = make_font(scale);
            let old = SelectObject(dc, font as _);
            SetBkMode(dc, TRANSPARENT as _);
            SetTextColor(dc, FG);
            if let Ok(mut text) = TEXT.lock() {
                let mut text_rc = RECT {
                    left: (18.0 * scale) as i32,
                    top: 0,
                    right: rc.right - (14.0 * scale) as i32,
                    bottom: rc.bottom,
                };
                let len = text.len().saturating_sub(1) as i32;
                DrawTextW(
                    dc,
                    text.as_mut_ptr(),
                    len,
                    &mut text_rc,
                    DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
            SelectObject(dc, old);
            DeleteObject(font as _);
            EndPaint(hwnd, &ps);
            0
        }
        // Los clics atraviesan el aviso.
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn make_font(scale: f32) -> HFONT {
    let face = wide("Segoe UI");
    CreateFontW(
        -(17.0 * scale) as i32,
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        DEFAULT_CHARSET as _,
        OUT_DEFAULT_PRECIS as _,
        CLIP_DEFAULT_PRECIS as _,
        CLEARTYPE_QUALITY as _,
        (DEFAULT_PITCH as u32 | FF_DONTCARE as u32) as _,
        face.as_ptr(),
    )
}

/// Ubica y muestra la ventana con el texto nuevo.
unsafe fn present(hwnd: HWND, n: &Notice) {
    let text = wide(&n.text);
    // Tamano del texto con la fuente del aviso.
    let dc = GetDC(hwnd);
    let scale = GetDeviceCaps(dc, LOGPIXELSY as _) as f32 / 96.0;
    let font = make_font(scale);
    let old = SelectObject(dc, font as _);
    let mut size = SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(
        dc,
        text.as_ptr(),
        text.len().saturating_sub(1) as i32,
        &mut size,
    );
    SelectObject(dc, old);
    DeleteObject(font as _);
    ReleaseDC(hwnd, dc);
    if let Ok(mut t) = TEXT.lock() {
        *t = text;
    }

    let w = (size.cx + (32.0 * scale) as i32).min((640.0 * scale) as i32);
    let h = size.cy + (22.0 * scale) as i32;
    // Pantalla de la ventana en primer plano (la del juego).
    let mon = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(mon, &mut mi);
    let area = mi.rcWork;
    let m = (24.0 * scale) as i32;
    let x = match n.corner {
        Corner::TopLeft | Corner::BottomLeft => area.left + m,
        Corner::TopRight | Corner::BottomRight => area.right - m - w,
    };
    let y = match n.corner {
        Corner::TopLeft | Corner::TopRight => area.top + m,
        Corner::BottomLeft | Corner::BottomRight => area.bottom - m - h,
    };
    let r = (10.0 * scale) as i32;
    let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r);
    SetWindowRgn(hwnd, rgn, 1);
    SetLayeredWindowAttributes(hwnd, 0, ALPHA, LWA_ALPHA);
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        x,
        y,
        w,
        h,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    InvalidateRect(hwnd, std::ptr::null(), 1);
}

fn run(rx: Receiver<Notice>) {
    // SAFETY: ventana propia de este hilo; todas las llamadas usan punteros validos.
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinst;
        wc.lpszClassName = class.as_ptr();
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            10,
            10,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        let mut shown: Option<Instant> = None;
        let mut msg: MSG = std::mem::zeroed();
        loop {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let wait = if shown.is_some() {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(200)
            };
            match rx.recv_timeout(wait) {
                Ok(mut n) => {
                    // Si llegaron varios juntos, se muestra el ultimo.
                    while let Ok(next) = rx.try_recv() {
                        n = next;
                    }
                    present(hwnd, &n);
                    shown = Some(Instant::now());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if let Some(t) = shown {
                let el = t.elapsed();
                if el >= VISIBLE + FADE {
                    ShowWindow(hwnd, SW_HIDE);
                    shown = None;
                } else if el > VISIBLE {
                    let k = 1.0 - (el - VISIBLE).as_secs_f32() / FADE.as_secs_f32();
                    SetLayeredWindowAttributes(hwnd, 0, (ALPHA as f32 * k) as u8, LWA_ALPHA);
                }
            }
        }
    }
}
