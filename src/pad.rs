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

/// Gesto de movimiento del mando (acelerometro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotionGesture {
    Shake,
    TiltLeft,
    TiltRight,
    TiltForward,
    TiltBack,
}

impl MotionGesture {
    pub const ALL: [MotionGesture; 5] = [
        MotionGesture::Shake,
        MotionGesture::TiltLeft,
        MotionGesture::TiltRight,
        MotionGesture::TiltForward,
        MotionGesture::TiltBack,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MotionGesture::Shake => "Sacudir",
            MotionGesture::TiltLeft => "Inclinar a la izquierda",
            MotionGesture::TiltRight => "Inclinar a la derecha",
            MotionGesture::TiltForward => "Inclinar hacia adelante",
            MotionGesture::TiltBack => "Inclinar hacia atras",
        }
    }
}

/// Unidades crudas del giroscopio por grado/segundo (rango de +-2000 grados/s).
pub const GYRO_PER_DPS: f32 = 16.384;
/// Unidades crudas del acelerometro por g.
pub const ACCEL_PER_G: f32 = 8192.0;

/// Efecto de gatillo adaptativo ya armado: los 11 bytes que espera el mando.
pub type TriggerEffect = [u8; 11];

/// Preajuste de resistencia para un gatillo adaptativo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TriggerPreset {
    #[default]
    Off,
    Soft,
    Hard,
    Weapon,
    Bow,
    Vibration,
    /// Resistencia que crece a medida que se aprieta.
    Slope,
    /// Golpeteo ritmico de dos tiempos, como un caballo al galope.
    Galloping,
    /// Vibracion entrecortada de arma automatica.
    Machine,
    /// Resistencia con posicion y fuerza elegidas por el usuario (`CustomTrigger`).
    Custom,
}

impl TriggerPreset {
    pub const ALL: [TriggerPreset; 10] = [
        TriggerPreset::Off,
        TriggerPreset::Soft,
        TriggerPreset::Hard,
        TriggerPreset::Weapon,
        TriggerPreset::Bow,
        TriggerPreset::Vibration,
        TriggerPreset::Slope,
        TriggerPreset::Galloping,
        TriggerPreset::Machine,
        TriggerPreset::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TriggerPreset::Off => "Normal",
            TriggerPreset::Soft => "Suave",
            TriggerPreset::Hard => "Fuerte",
            TriggerPreset::Weapon => "Arma",
            TriggerPreset::Bow => "Arco",
            TriggerPreset::Vibration => "Vibracion",
            TriggerPreset::Slope => "Pendiente",
            TriggerPreset::Galloping => "Galope",
            TriggerPreset::Machine => "Ametralladora",
            TriggerPreset::Custom => "Personalizado",
        }
    }

    /// Bytes del efecto (formato de los modos oficiales del DualSense).
    /// `Custom` usa los valores por defecto; con los del juego, ver `AdaptiveTriggers::effects`.
    #[cfg(test)]
    pub fn effect(self) -> TriggerEffect {
        self.effect_with(CustomTrigger::default())
    }

    /// Bytes del efecto, usando `custom` si el preajuste es `Custom`.
    pub fn effect_with(self, custom: CustomTrigger) -> TriggerEffect {
        match self {
            TriggerPreset::Off => effect_off(),
            TriggerPreset::Soft => effect_feedback(3, 3),
            TriggerPreset::Hard => effect_feedback(1, 8),
            TriggerPreset::Weapon => effect_weapon(4, 7, 8),
            TriggerPreset::Bow => effect_bow(1, 6, 6, 8),
            TriggerPreset::Vibration => effect_vibration(3, 8, 40),
            TriggerPreset::Slope => effect_slope(0, 9, 1, 8),
            TriggerPreset::Galloping => effect_galloping(0, 9, 4, 7, 3),
            TriggerPreset::Machine => effect_machine(1, 9, 7, 3, 9, 1),
            TriggerPreset::Custom => effect_feedback(custom.start, custom.strength),
        }
    }
}

/// Gatillo personalizado: resistencia pareja desde `start` (0 suelto .. 9 a fondo)
/// con fuerza `strength` (1..8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomTrigger {
    pub start: u8,
    pub strength: u8,
}

impl Default for CustomTrigger {
    fn default() -> Self {
        CustomTrigger {
            start: 2,
            strength: 5,
        }
    }
}

impl CustomTrigger {
    pub fn is_default(&self) -> bool {
        *self == CustomTrigger::default()
    }
}

/// Sin efecto: el gatillo vuelve a su recorrido normal.
pub fn effect_off() -> TriggerEffect {
    let mut e = [0u8; 11];
    e[0] = 0x05;
    e
}

/// Resistencia pareja desde `position` (0..9) con fuerza `strength` (1..8).
pub fn effect_feedback(position: u8, strength: u8) -> TriggerEffect {
    let force = (strength.clamp(1, 8) - 1) as u32;
    let mut zones: u16 = 0;
    let mut forces: u32 = 0;
    for i in position.min(9)..10 {
        zones |= 1 << i;
        forces |= force << (3 * i as u32);
    }
    let f = forces.to_le_bytes();
    let z = zones.to_le_bytes();
    [0x21, z[0], z[1], f[0], f[1], f[2], f[3], 0, 0, 0, 0]
}

/// Clic de arma: resistencia entre `start` (2..7) y `end` (start+1..8) que se suelta de golpe.
pub fn effect_weapon(start: u8, end: u8, strength: u8) -> TriggerEffect {
    let start = start.clamp(2, 7);
    let end = end.clamp(start + 1, 8);
    let z = ((1u16 << start) | (1u16 << end)).to_le_bytes();
    [
        0x25,
        z[0],
        z[1],
        strength.clamp(1, 8) - 1,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ]
}

/// Arco: tension creciente entre `start` y `end` y un empujon al soltar.
pub fn effect_bow(start: u8, end: u8, strength: u8, snap: u8) -> TriggerEffect {
    let start = start.min(8);
    let end = end.clamp(start + 1, 8);
    let z = ((1u16 << start) | (1u16 << end)).to_le_bytes();
    let pair =
        ((strength.clamp(1, 8) - 1) as u16 | (((snap.clamp(1, 8) - 1) as u16) << 3)).to_le_bytes();
    [0x22, z[0], z[1], pair[0], pair[1], 0, 0, 0, 0, 0, 0]
}

/// Bits de dos zonas (inicio y fin) en el orden que espera el mando.
fn two_zones(start: u8, end: u8) -> [u8; 2] {
    ((1u16 << start) | (1u16 << end)).to_le_bytes()
}

/// Resistencia que pasa de `from` a `to` (fuerzas 1..8) entre las zonas `start` y `end`.
pub fn effect_slope(start: u8, end: u8, from: u8, to: u8) -> TriggerEffect {
    let start = start.min(8);
    let end = end.clamp(start + 1, 9);
    let (a, b) = ((from.clamp(1, 8) - 1) as f32, (to.clamp(1, 8) - 1) as f32);
    let mut zones: u16 = 0;
    let mut forces: u32 = 0;
    for i in start..=end {
        let t = (i - start) as f32 / (end - start) as f32;
        let f = (a + (b - a) * t).round() as u32;
        zones |= 1 << i;
        forces |= f << (3 * i as u32);
    }
    let f = forces.to_le_bytes();
    let z = zones.to_le_bytes();
    [0x21, z[0], z[1], f[0], f[1], f[2], f[3], 0, 0, 0, 0]
}

/// Galope: dos golpes por ciclo (`first` 0..6 y `second` first+1..7) a `frequency` Hz.
pub fn effect_galloping(start: u8, end: u8, first: u8, second: u8, frequency: u8) -> TriggerEffect {
    let start = start.min(8);
    let end = end.clamp(start + 1, 9);
    let first = first.min(6);
    let second = second.clamp(first + 1, 7);
    let z = two_zones(start, end);
    [
        0x23,
        z[0],
        z[1],
        (second << 3) | first,
        frequency.max(1),
        0,
        0,
        0,
        0,
        0,
        0,
    ]
}

/// Ametralladora: alterna fuerzas `a` y `b` (0..7) a `frequency` Hz, con pausas de
/// `period` decimas de segundo.
pub fn effect_machine(
    start: u8,
    end: u8,
    a: u8,
    b: u8,
    frequency: u8,
    period: u8,
) -> TriggerEffect {
    let start = start.clamp(1, 8);
    let end = end.clamp(start + 1, 9);
    let z = two_zones(start, end);
    [
        0x27,
        z[0],
        z[1],
        a.min(7) | (b.min(7) << 3),
        frequency.max(1),
        period,
        0,
        0,
        0,
        0,
        0,
    ]
}

/// Vibracion del gatillo desde `position` (0..9), amplitud 1..8 y frecuencia en Hz.
pub fn effect_vibration(position: u8, amplitude: u8, frequency: u8) -> TriggerEffect {
    let amp = (amplitude.clamp(1, 8) - 1) as u32;
    let mut zones: u16 = 0;
    let mut amps: u32 = 0;
    for i in position.min(9)..10 {
        zones |= 1 << i;
        amps |= amp << (3 * i as u32);
    }
    let a = amps.to_le_bytes();
    let z = zones.to_le_bytes();
    [
        0x26,
        z[0],
        z[1],
        a[0],
        a[1],
        a[2],
        a[3],
        0,
        0,
        frequency.max(1),
        0,
    ]
}

/// Gatillos adaptativos de un juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AdaptiveTriggers {
    pub l2: TriggerPreset,
    pub r2: TriggerPreset,
    /// Valores de L2 y R2 cuando su preajuste es `Custom`.
    #[serde(skip_serializing_if = "CustomTrigger::is_default")]
    pub l2_custom: CustomTrigger,
    #[serde(skip_serializing_if = "CustomTrigger::is_default")]
    pub r2_custom: CustomTrigger,
}

impl AdaptiveTriggers {
    pub fn is_off(&self) -> bool {
        self.l2 == TriggerPreset::Off && self.r2 == TriggerPreset::Off
    }

    /// Bytes de L2 y R2 con los valores personalizados de este juego.
    pub fn effects(&self) -> [TriggerEffect; 2] {
        [
            self.l2.effect_with(self.l2_custom),
            self.r2.effect_with(self.r2_custom),
        ]
    }
}

/// Como se anima la barra de luz mientras el juego esta activo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum LightMode {
    /// El color elegido, fijo.
    #[default]
    Static,
    /// El color elegido sube y baja de brillo despacio.
    Breathing,
    /// Recorre todos los colores.
    Rainbow,
    /// De rojo (vacia) a verde (llena) segun la bateria.
    Battery,
    /// El brillo sigue cuanto se aprieta L2 o R2.
    Trigger,
}

impl LightMode {
    pub const ALL: [LightMode; 5] = [
        LightMode::Static,
        LightMode::Breathing,
        LightMode::Rainbow,
        LightMode::Battery,
        LightMode::Trigger,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LightMode::Static => "Fija",
            LightMode::Breathing => "Respiracion",
            LightMode::Rainbow => "Arcoiris",
            LightMode::Battery => "Segun bateria",
            LightMode::Trigger => "Sigue los gatillos",
        }
    }

    pub fn is_static(&self) -> bool {
        *self == LightMode::Static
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

/// Zonas muertas globales, en porcentaje del recorrido (0 = sin zona muerta).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Deadzones {
    pub stick_l: u8,
    pub stick_r: u8,
    pub l2: u8,
    pub r2: u8,
}

/// Tope de cada zona muerta (%).
pub const DEADZONE_MAX: u8 = 60;

/// Zona muerta circular: dentro queda en el centro; fuera se reescala para llegar igual al borde.
fn radial(x: u8, y: u8, pct: u8) -> (u8, u8) {
    let dz = pct.min(DEADZONE_MAX) as f32 / 100.0;
    if dz <= 0.0 {
        return (x, y);
    }
    let nx = (x as f32 - 128.0) / 127.0;
    let ny = (y as f32 - 128.0) / 127.0;
    let m = (nx * nx + ny * ny).sqrt();
    if m <= dz {
        return (128, 128);
    }
    let k = ((m - dz) / (1.0 - dz)).min(1.0) / m;
    let conv = |v: f32| (128.0 + v * k * 127.0).round().clamp(0.0, 255.0) as u8;
    (conv(nx), conv(ny))
}

/// Zona muerta de un gatillo: lo que no la supera cuenta como suelto.
fn linear(v: u8, pct: u8) -> u8 {
    let dz = pct.min(DEADZONE_MAX) as f32 / 100.0;
    if dz <= 0.0 {
        return v;
    }
    let t = v as f32 / 255.0;
    if t <= dz {
        0
    } else {
        ((t - dz) / (1.0 - dz) * 255.0).round().clamp(0.0, 255.0) as u8
    }
}

impl Deadzones {
    /// Copia del estado del mando con las zonas muertas aplicadas.
    pub fn apply(&self, p: &PadState) -> PadState {
        let mut out = *p;
        (out.lx, out.ly) = radial(p.lx, p.ly, self.stick_l);
        (out.rx, out.ry) = radial(p.rx, p.ry, self.stick_r);
        out.l2 = linear(p.l2, self.l2);
        out.r2 = linear(p.r2, self.r2);
        out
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
    fn new_trigger_effects() {
        // Pendiente de fuerza 1 a 8 en las 10 zonas: empieza en 0 y termina en 7.
        let e = effect_slope(0, 9, 1, 8);
        assert_eq!(e[0], 0x21);
        assert_eq!(u16::from_le_bytes([e[1], e[2]]), 0x3FF);
        let forces = u32::from_le_bytes([e[3], e[4], e[5], e[6]]);
        assert_eq!(forces & 7, 0);
        assert_eq!((forces >> 27) & 7, 7);
        // Galope y ametralladora: zonas de inicio y fin, y sus parametros.
        let g = effect_galloping(0, 9, 4, 7, 3);
        assert_eq!(g[..5], [0x23, 0x01, 0x02, (7 << 3) | 4, 3]);
        let m = effect_machine(1, 9, 7, 3, 9, 1);
        assert_eq!(m[..6], [0x27, 0x02, 0x02, 7 | (3 << 3), 9, 1]);
        // Fuera de rango se acomoda en vez de mandar bytes invalidos.
        assert_eq!(
            effect_galloping(0, 0, 9, 0, 0)[..5],
            [0x23, 0x03, 0x00, (7 << 3) | 6, 1]
        );
    }

    #[test]
    fn custom_trigger_uses_game_values() {
        let a = AdaptiveTriggers {
            l2: TriggerPreset::Custom,
            r2: TriggerPreset::Hard,
            l2_custom: CustomTrigger {
                start: 6,
                strength: 2,
            },
            ..Default::default()
        };
        assert_eq!(a.effects(), [effect_feedback(6, 2), effect_feedback(1, 8)]);
        // Un juego guardado antes de esto (sin los campos nuevos) sigue cargando.
        let old: AdaptiveTriggers = serde_json::from_str(r#"{"l2":"Weapon","r2":"Off"}"#).unwrap();
        assert_eq!(old.l2_custom, CustomTrigger::default());
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            r#"{"l2":"Weapon","r2":"Off"}"#
        );
    }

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
    fn trigger_effect_bytes() {
        assert_eq!(effect_off()[0], 0x05);
        // Fuerza 8 desde la zona 1: zonas 1..9 activas y 7 en cada una.
        let f = effect_feedback(1, 8);
        assert_eq!(&f[..3], &[0x21, 0xFE, 0x03]);
        assert_eq!(u32::from_le_bytes([f[3], f[4], f[5], f[6]]), 0x3FFF_FFF8);
        assert_eq!(&effect_weapon(4, 7, 8)[..4], &[0x25, 0x90, 0x00, 7]);
        let v = effect_vibration(3, 8, 40);
        assert_eq!((v[0], v[9]), (0x26, 40));
        assert_eq!(
            &effect_bow(1, 6, 6, 8)[..5],
            &[0x22, 0x42, 0x00, 0x3D, 0x00]
        );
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

    #[test]
    fn deadzones_center_and_rescale() {
        let dz = Deadzones {
            stick_l: 20,
            stick_r: 0,
            l2: 10,
            r2: 0,
        };
        let mut p = PadState {
            lx: 128 + 20, // 0.16: dentro de la zona
            ly: 128,
            rx: 140,
            l2: 20, // 0.08: dentro
            r2: 20,
            ..Default::default()
        };
        let o = dz.apply(&p);
        assert_eq!((o.lx, o.ly), (128, 128));
        assert_eq!(o.rx, 140); // sin zona muerta no cambia
        assert_eq!((o.l2, o.r2), (0, 20));
        // El borde sigue llegando al maximo.
        p.lx = 255;
        p.l2 = 255;
        let o = dz.apply(&p);
        assert_eq!((o.lx, o.l2), (255, 255));
        // Justo afuera de la zona arranca cerca del centro (sin salto).
        p.lx = 128 + 30; // 0.236
        let o = dz.apply(&p);
        assert!(o.lx > 128 && o.lx < 140, "{}", o.lx);
    }
}
