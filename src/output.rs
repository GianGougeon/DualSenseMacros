//! Envio de teclado y raton con SendInput (por scancode, para que lo tomen los juegos).

use crate::keys::Key;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

/// Color del pixel de la pantalla en (x, y), o `None` si no se pudo leer.
pub fn pixel(x: i32, y: i32) -> Option<[u8; 3]> {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC, CLR_INVALID};
    // SAFETY: DC de toda la pantalla, que se libera enseguida.
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let c = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        if c == CLR_INVALID {
            return None;
        }
        Some([
            (c & 0xFF) as u8,
            ((c >> 8) & 0xFF) as u8,
            ((c >> 16) & 0xFF) as u8,
        ])
    }
}

/// Posicion actual del cursor en la pantalla.
pub fn cursor_pos() -> (i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: puntero a una variable local valida.
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Marca en `dwExtraInfo` para reconocer los eventos que envia esta app.
pub const OUR_EXTRA_INFO: usize = 0x0D5E_0D5E;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

impl MouseButton {
    pub const ALL: [MouseButton; 5] = [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::X1,
        MouseButton::X2,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "Clic izquierdo",
            MouseButton::Right => "Clic derecho",
            MouseButton::Middle => "Clic medio",
            MouseButton::X1 => "Boton lateral 1",
            MouseButton::X2 => "Boton lateral 2",
        }
    }
}

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

/// Escribe un caracter cualquiera (unicode). Salto de linea y tab se mandan como teclas.
pub fn unicode_char(c: char) {
    match c {
        '\n' => return tap_vk(0x0D),
        '\t' => return tap_vk(0x09),
        '\r' => return,
        _ => {}
    }
    let mut buf = [0u16; 2];
    let mut inputs = Vec::with_capacity(4);
    for &unit in c.encode_utf16(&mut buf).iter() {
        for up in [false, true] {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { 0 },
                        time: 0,
                        dwExtraInfo: OUR_EXTRA_INFO,
                    },
                },
            });
        }
    }
    send(&inputs);
}

fn tap_vk(vk: u16) {
    key(Key(vk), true);
    key(Key(vk), false);
}

/// Presiona o suelta una tecla.
pub fn key(k: Key, down: bool) {
    let sc = unsafe { MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_VSC_EX) };
    let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
    let (vk, scan) = if sc != 0 {
        flags |= KEYEVENTF_SCANCODE;
        if k.is_extended() || (sc >> 8) == 0xE0 || (sc >> 8) == 0xE1 {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        (0, (sc & 0xFF) as u16)
    } else {
        // Sin scancode conocido: se envia por codigo virtual.
        if k.is_extended() {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        (k.0, 0)
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OUR_EXTRA_INFO,
            },
        },
    };
    send(&[input]);
}

fn mouse(dx: i32, dy: i32, data: i32, flags: u32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OUR_EXTRA_INFO,
            },
        },
    };
    send(&[input]);
}

pub fn mouse_button(b: MouseButton, down: bool) {
    let (flags, data) = match (b, down) {
        (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
        (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (MouseButton::X1, true) => (MOUSEEVENTF_XDOWN, 1),
        (MouseButton::X1, false) => (MOUSEEVENTF_XUP, 1),
        (MouseButton::X2, true) => (MOUSEEVENTF_XDOWN, 2),
        (MouseButton::X2, false) => (MOUSEEVENTF_XUP, 2),
    };
    mouse(0, 0, data, flags);
}

/// Mueve el raton en forma relativa (pixeles "mickeys").
pub fn mouse_move(dx: i32, dy: i32) {
    mouse(dx, dy, 0, MOUSEEVENTF_MOVE);
}

/// Rueda del raton: 120 = una muesca hacia arriba, -120 hacia abajo.
pub fn wheel(delta: i32) {
    mouse(0, 0, delta, MOUSEEVENTF_WHEEL);
}

/// Sube la resolucion del temporizador de Windows a 1 ms (llamar una vez al iniciar).
pub fn init_timer() {
    unsafe {
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
}

/// Espera precisa y cancelable. Devuelve `false` si se cancelo.
pub fn precise_sleep(dur: Duration, cancel: &AtomicBool) -> bool {
    let end = Instant::now() + dur;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let now = Instant::now();
        if now >= end {
            return true;
        }
        let left = end - now;
        if left > Duration::from_millis(2) {
            std::thread::sleep((left - Duration::from_millis(1)).min(Duration::from_millis(10)));
        } else {
            std::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precise_sleep_waits_and_cancels() {
        init_timer();
        let flag = AtomicBool::new(false);
        let t = Instant::now();
        assert!(precise_sleep(Duration::from_millis(30), &flag));
        let el = t.elapsed();
        assert!(
            el >= Duration::from_millis(30) && el < Duration::from_millis(60),
            "{el:?}"
        );
        flag.store(true, Ordering::Relaxed);
        assert!(!precise_sleep(Duration::from_secs(5), &flag));
    }
}
