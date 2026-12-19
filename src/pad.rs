//! Estado del mando: botones, sticks y gatillos.

use serde::{Deserialize, Serialize};

/// Botones digitales del DualSense.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Button {
    Cross,
    Circle,
    Square,
    Triangle,
    L1,
    R1,
    L2,
    R2,
    L3,
    R3,
    Create,
    Options,
    Ps,
    Touchpad,
    Mute,
    Up,
    Down,
    Left,
    Right,
}

impl Button {
    pub const ALL: [Button; 19] = [
        Button::Cross,
        Button::Circle,
        Button::Square,
        Button::Triangle,
        Button::L1,
        Button::R1,
        Button::L2,
        Button::R2,
        Button::L3,
        Button::R3,
        Button::Create,
        Button::Options,
        Button::Ps,
        Button::Touchpad,
        Button::Mute,
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
    ];

    pub fn bit(self) -> u32 {
        1 << (self as u32)
    }

    /// Nombre para mostrar en la interfaz.
    pub fn label(self) -> &'static str {
        match self {
            Button::Cross => "X (Cruz)",
            Button::Circle => "Circulo",
            Button::Square => "Cuadrado",
            Button::Triangle => "Triangulo",
            Button::L1 => "L1",
            Button::R1 => "R1",
            Button::L2 => "L2",
            Button::R2 => "R2",
            Button::L3 => "L3",
            Button::R3 => "R3",
            Button::Create => "Create",
            Button::Options => "Options",
            Button::Ps => "PS",
            Button::Touchpad => "Touchpad",
            Button::Mute => "Mute",
            Button::Up => "Arriba",
            Button::Down => "Abajo",
            Button::Left => "Izquierda",
            Button::Right => "Derecha",
        }
    }
}

/// Conjunto de botones presionados (un bit por `Button`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Buttons(pub u32);

impl Buttons {
    pub fn set(&mut self, b: Button, on: bool) {
        if on {
            self.0 |= b.bit();
        } else {
            self.0 &= !b.bit();
        }
    }

    pub fn has(self, b: Button) -> bool {
        self.0 & b.bit() != 0
    }

    pub fn contains_all(self, other: Buttons) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn from_list(list: &[Button]) -> Buttons {
        let mut out = Buttons::default();
        for &b in list {
            out.set(b, true);
        }
        out
    }

    pub fn iter(self) -> impl Iterator<Item = Button> {
        Button::ALL.into_iter().filter(move |b| self.has(*b))
    }
}

/// Stick izquierdo o derecho.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Stick {
    Left,
    Right,
}

impl Stick {
    pub fn label(self) -> &'static str {
        match self {
            Stick::Left => "Stick izquierdo",
            Stick::Right => "Stick derecho",
        }
    }
}

/// Tamano del touchpad en las unidades del reporte.
pub const TOUCH_W: u16 = 1920;
pub const TOUCH_H: u16 = 1080;

/// Gesto del touchpad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TouchGesture {
    SwipeUp,
    SwipeDown,
    SwipeLeft,
    SwipeRight,
    TapLeft,
    TapRight,
    ClickLeft,
    ClickRight,
}

impl TouchGesture {
    pub const ALL: [TouchGesture; 8] = [
        TouchGesture::SwipeUp,
        TouchGesture::SwipeDown,
        TouchGesture::SwipeLeft,
        TouchGesture::SwipeRight,
        TouchGesture::TapLeft,
        TouchGesture::TapRight,
        TouchGesture::ClickLeft,
        TouchGesture::ClickRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TouchGesture::SwipeUp => "Deslizar arriba",
            TouchGesture::SwipeDown => "Deslizar abajo",
            TouchGesture::SwipeLeft => "Deslizar a la izquierda",
            TouchGesture::SwipeRight => "Deslizar a la derecha",
            TouchGesture::TapLeft => "Tocar a la izquierda",
            TouchGesture::TapRight => "Tocar a la derecha",
            TouchGesture::ClickLeft => "Clic a la izquierda",
            TouchGesture::ClickRight => "Clic a la derecha",
        }
    }
}

/// Gatillo analogico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Trigger {
    L2,
    R2,
}

/// Direccion de 8 vias (para sticks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dir8 {
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
}

impl Dir8 {
    pub fn label(self) -> &'static str {
        match self {
            Dir8::Up => "Arriba",
            Dir8::UpRight => "Arriba-derecha",
            Dir8::Right => "Derecha",
            Dir8::DownRight => "Abajo-derecha",
            Dir8::Down => "Abajo",
            Dir8::DownLeft => "Abajo-izquierda",
            Dir8::Left => "Izquierda",
            Dir8::UpLeft => "Arriba-izquierda",
        }
    }
}

/// Instantanea completa del mando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadState {
    pub buttons: Buttons,
    pub lx: u8,
    pub ly: u8,
    pub rx: u8,
    pub ry: u8,
    pub l2: u8,
    pub r2: u8,
    /// Bateria 0-100 si el reporte la trae.
    pub battery: Option<u8>,
    /// Hasta dos dedos sobre el touchpad (x 0..1919, y 0..1079).
    pub touch: [Option<(u16, u16)>; 2],
    /// Giroscopio crudo (cabeceo, guinada, alabeo). ~1024 unidades = 64 grados/s.
    pub gyro: [i16; 3],
    /// Acelerometro crudo (x, y, z). ~8192 unidades = 1 g.
    pub accel: [i16; 3],
}

impl Default for PadState {
    fn default() -> Self {
        PadState {
            buttons: Buttons::default(),
            lx: 128,
            ly: 128,
            rx: 128,
            ry: 128,
            l2: 0,
            r2: 0,
            battery: None,
            touch: [None; 2],
            gyro: [0; 3],
            accel: [0; 3],
        }
    }
}

impl PadState {
    /// Posicion del stick normalizada a -1..1 (y positivo = arriba).
    pub fn stick(&self, s: Stick) -> (f32, f32) {
        let (x, y) = match s {
            Stick::Left => (self.lx, self.ly),
            Stick::Right => (self.rx, self.ry),
        };
        let nx = (x as f32 - 128.0) / 127.0;
        let ny = (128.0 - y as f32) / 127.0;
        (nx.clamp(-1.0, 1.0), ny.clamp(-1.0, 1.0))
    }

    /// Direccion del stick si su magnitud (0..1) supera `min_mag`.
    pub fn stick_dir(&self, s: Stick, min_mag: f32) -> Option<Dir8> {
        let (x, y) = self.stick(s);
        let mag = (x * x + y * y).sqrt();
        if mag < min_mag.max(0.05) {
            return None;
        }
        let mut a = y.atan2(x);
        if a < 0.0 {
            a += std::f32::consts::TAU;
        }
        let sector = ((a / std::f32::consts::FRAC_PI_4).round() as i32).rem_euclid(8);
        Some(match sector {
            0 => Dir8::Right,
            1 => Dir8::UpRight,
            2 => Dir8::Up,
            3 => Dir8::UpLeft,
            4 => Dir8::Left,
            5 => Dir8::DownLeft,
            6 => Dir8::Down,
            _ => Dir8::DownRight,
        })
    }

    pub fn trigger(&self, t: Trigger) -> u8 {
        match t {
            Trigger::L2 => self.l2,
            Trigger::R2 => self.r2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_set_and_contains() {
        let mut b = Buttons::default();
        b.set(Button::L1, true);
        b.set(Button::Cross, true);
        assert!(b.contains_all(Buttons::from_list(&[Button::L1, Button::Cross])));
        assert!(!b.contains_all(Buttons::from_list(&[Button::R1])));
        b.set(Button::L1, false);
        assert_eq!(b.iter().collect::<Vec<_>>(), vec![Button::Cross]);
    }

    #[test]
    fn stick_directions() {
        let mut p = PadState::default();
        assert_eq!(p.stick_dir(Stick::Left, 0.5), None);
        p.ly = 0; // arriba
        assert_eq!(p.stick_dir(Stick::Left, 0.5), Some(Dir8::Up));
        p.lx = 255;
        assert_eq!(p.stick_dir(Stick::Left, 0.5), Some(Dir8::UpRight));
        p.ly = 128;
        assert_eq!(p.stick_dir(Stick::Left, 0.5), Some(Dir8::Right));
        p.rx = 0;
        p.ry = 255;
        assert_eq!(p.stick_dir(Stick::Right, 0.5), Some(Dir8::DownLeft));
    }
}
