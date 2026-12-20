//! Luz y vibracion del mando como respuesta a lo que hace la app.
//!
//! El motor avisa eventos (macro disparada, bucle encendido/apagado, parada de emergencia)
//! y en cada vuelta pide el estado de salida que corresponde al momento actual.

use crate::hid::OutputState;
use crate::pad::{effect_off, effect_vibration, AdaptiveTriggers, LightMode};

/// Color de la barra cuando ningun juego activo tiene uno propio (el azul de la app).
pub const DEFAULT_LIGHT: [u8; 3] = [0x3D, 0x7E, 0xFF];
/// Por debajo de este porcentaje de bateria la barra parpadea en rojo.
pub const LOW_BATTERY: u8 = 15;

const FLASH_MS: u64 = 120;
const PULSE_MS: u64 = 90;
const PULSE_GAP_MS: u64 = 110;
const BLINK_MS: u64 = 500;
const KICK_MS: u64 = 120;

/// Que usos de la luz y la vibracion estan encendidos (desde Ajustes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackSettings {
    pub light: bool,
    pub flash: bool,
    pub rumble: bool,
    pub mute_led: bool,
    pub battery: bool,
    /// Golpe de vibracion en los gatillos al disparar una macro.
    pub trigger_kick: bool,
}

impl Default for FeedbackSettings {
    fn default() -> Self {
        FeedbackSettings {
            light: true,
            flash: true,
            rumble: true,
            mute_led: true,
            battery: true,
            trigger_kick: true,
        }
    }
}

#[derive(Debug, Default)]
pub struct Feedback {
    flash_until: u64,
    /// Tramos de vibracion pendientes (inicio, fin) en ms.
    pulses: Vec<(u64, u64)>,
    rumbling: bool,
    kick_until: u64,
    /// Se mando algun efecto a los gatillos que todavia no se apago.
    triggers_on: bool,
}

impl Feedback {
    /// Destello corto de la barra (al disparar una macro).
    pub fn flash(&mut self, now_ms: u64) {
        self.flash_until = now_ms + FLASH_MS;
        self.kick_until = now_ms + KICK_MS;
    }

    /// `count` vibraciones cortas seguidas.
    pub fn pulse(&mut self, now_ms: u64, count: u32) {
        self.pulses.clear();
        for i in 0..count as u64 {
            let start = now_ms + i * (PULSE_MS + PULSE_GAP_MS);
            self.pulses.push((start, start + PULSE_MS));
        }
    }

    /// Estado que hay que mostrar ahora.
    pub fn output(
        &mut self,
        now_ms: u64,
        base: [u8; 3],
        paused: bool,
        battery: Option<u8>,
        adaptive: Option<AdaptiveTriggers>,
        s: &FeedbackSettings,
    ) -> OutputState {
        let low_battery = s.battery && battery.is_some_and(|b| b < LOW_BATTERY);
        let flashing = s.flash && now_ms < self.flash_until;
        let light = if low_battery {
            Some(if (now_ms / BLINK_MS).is_multiple_of(2) {
                [255, 0, 0]
            } else {
                [40, 0, 0]
            })
        } else if flashing {
            Some(brighten(base))
        } else if s.light {
            Some(base)
        } else {
            None
        };

        self.pulses.retain(|(_, end)| *end > now_ms);
        let on = s.rumble && self.pulses.iter().any(|(a, b)| (*a..*b).contains(&now_ms));
        let rumble = if on {
            self.rumbling = true;
            Some((220, 90))
        } else if self.rumbling {
            // Una vez apagado se deja de mandar, para no pisar la vibracion del juego.
            self.rumbling = false;
            Some((0, 0))
        } else {
            None
        };

        let kick = s.trigger_kick && now_ms < self.kick_until;
        let triggers = if kick {
            self.triggers_on = true;
            let v = effect_vibration(0, 8, 160);
            Some([v, v])
        } else if let Some(a) = adaptive.filter(|a| !a.is_off()) {
            self.triggers_on = true;
            Some(a.effects())
        } else if self.triggers_on {
            // Se apaga una vez y despues se deja de mandar.
            self.triggers_on = false;
            Some([effect_off(), effect_off()])
        } else {
            None
        };

        OutputState {
            light,
            mute_led: s.mute_led.then_some(paused as u8),
            rumble,
            triggers,
        }
    }
}

/// Cada cuanto cambia un color animado (unas 30 veces por segundo), para no mandarle
/// al mando un reporte en cada vuelta del motor.
const ANIM_STEP_MS: u64 = 33;
const BREATH_MS: u64 = 3000;
const RAINBOW_MS: u64 = 6000;

/// Color de la barra para el modo del juego. `l2`/`r2` son los gatillos (0..255).
pub fn light_color(
    mode: LightMode,
    base: [u8; 3],
    now_ms: u64,
    battery: Option<u8>,
    l2: u8,
    r2: u8,
) -> [u8; 3] {
    let t = now_ms - now_ms % ANIM_STEP_MS;
    match mode {
        LightMode::Static => base,
        LightMode::Breathing => {
            let phase = (t % BREATH_MS) as f32 / BREATH_MS as f32;
            let k = 0.12 + 0.88 * (0.5 - 0.5 * (phase * std::f32::consts::TAU).cos());
            scale(base, k)
        }
        LightMode::Rainbow => hue((t % RAINBOW_MS) as f32 / RAINBOW_MS as f32 * 360.0),
        // Sin dato de bateria (mando por Bluetooth basico) queda el color del juego.
        LightMode::Battery => battery.map_or(base, |b| hue(b.min(100) as f32 * 1.2)),
        LightMode::Trigger => {
            // De a 8 pasos de gatillo, por el mismo motivo que ANIM_STEP_MS.
            let pull = (l2.max(r2) / 8 * 8) as f32 / 255.0;
            scale(base, 0.08 + 0.92 * pull)
        }
    }
}

fn scale([r, g, b]: [u8; 3], k: f32) -> [u8; 3] {
    let f = |c: u8| (c as f32 * k).round().clamp(0.0, 255.0) as u8;
    [f(r), f(g), f(b)]
}

/// Color puro (saturacion y brillo al maximo) para un tono de 0 a 360 grados.
fn hue(h: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    let c = |v: f32| (v * 255.0).round() as u8;
    [c(r), c(g), c(b)]
}

/// Mezcla el color con blanco para el destello.
fn brighten([r, g, b]: [u8; 3]) -> [u8; 3] {
    let mix = |c: u8| ((c as u16 + 255 * 2) / 3) as u8;
    [mix(r), mix(g), mix(b)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_modes() {
        let blue = [0, 0, 200];
        assert_eq!(light_color(LightMode::Static, blue, 1234, None, 0, 0), blue);
        // Respiracion: casi apagada al empezar el ciclo y a pleno en la mitad.
        assert_eq!(
            light_color(LightMode::Breathing, blue, 0, None, 0, 0),
            [0, 0, 24]
        );
        assert_eq!(
            light_color(LightMode::Breathing, blue, 1500, None, 0, 0),
            [0, 0, 200]
        );
        // Arcoiris: rojo, verde y azul a un tercio de vuelta cada uno.
        assert_eq!(
            light_color(LightMode::Rainbow, blue, 0, None, 0, 0),
            [255, 0, 0]
        );
        // (el tiempo avanza de a 33 ms, asi que a los 2 y 4 s queda casi puro)
        let [r, g, b] = light_color(LightMode::Rainbow, blue, 2000, None, 0, 0);
        assert!(g == 255 && r < 10 && b == 0, "{r} {g} {b}");
        let [r, g, b] = light_color(LightMode::Rainbow, blue, 4000, None, 0, 0);
        assert!(b == 255 && g < 10 && r == 0, "{r} {g} {b}");
        // Bateria: rojo vacia, verde llena, y el color del juego si no hay dato.
        assert_eq!(
            light_color(LightMode::Battery, blue, 0, Some(0), 0, 0),
            [255, 0, 0]
        );
        assert_eq!(
            light_color(LightMode::Battery, blue, 0, Some(100), 0, 0),
            [0, 255, 0]
        );
        assert_eq!(light_color(LightMode::Battery, blue, 0, None, 0, 0), blue);
        // Gatillo: tenue suelto, a pleno apretado (gana el mas apretado).
        assert_eq!(
            light_color(LightMode::Trigger, blue, 0, None, 0, 0),
            [0, 0, 16]
        );
        assert_eq!(
            light_color(LightMode::Trigger, blue, 0, None, 10, 255),
            [0, 0, 195]
        );
        // Dentro del mismo paso de animacion el color no cambia.
        assert_eq!(
            light_color(LightMode::Breathing, blue, 693, None, 0, 0),
            light_color(LightMode::Breathing, blue, 725, None, 0, 0)
        );
    }

    #[test]
    fn flash_then_base_color() {
        let mut f = Feedback::default();
        let s = FeedbackSettings::default();
        f.flash(1000);
        let o = f.output(1050, [0, 0, 255], false, None, None, &s);
        assert_eq!(o.light, Some([170, 170, 255]));
        let o = f.output(1200, [0, 0, 255], false, None, None, &s);
        assert_eq!(o.light, Some([0, 0, 255]));
        assert_eq!(o.mute_led, Some(0));
        assert_eq!(o.rumble, None);
    }

    #[test]
    fn double_pulse_and_stop() {
        let mut f = Feedback::default();
        let s = FeedbackSettings::default();
        f.pulse(0, 2);
        let at = |f: &mut Feedback, t| f.output(t, DEFAULT_LIGHT, false, None, None, &s).rumble;
        assert_eq!(at(&mut f, 10), Some((220, 90)));
        assert_eq!(at(&mut f, 120), Some((0, 0))); // hueco entre las dos
        assert_eq!(at(&mut f, 150), None);
        assert_eq!(at(&mut f, 210), Some((220, 90))); // segunda
        assert_eq!(at(&mut f, 400), Some((0, 0)));
        assert_eq!(at(&mut f, 420), None);
    }

    #[test]
    fn adaptive_triggers_then_off_once() {
        use crate::pad::TriggerPreset;
        let mut f = Feedback::default();
        let s = FeedbackSettings::default();
        let a = AdaptiveTriggers {
            l2: TriggerPreset::Off,
            r2: TriggerPreset::Weapon,
            ..Default::default()
        };
        let o = f.output(0, DEFAULT_LIGHT, false, None, Some(a), &s);
        assert_eq!(
            o.triggers,
            Some([effect_off(), TriggerPreset::Weapon.effect()])
        );
        // El juego deja de estar activo: se apaga una sola vez.
        let o = f.output(10, DEFAULT_LIGHT, false, None, None, &s);
        assert_eq!(o.triggers, Some([effect_off(), effect_off()]));
        assert_eq!(
            f.output(20, DEFAULT_LIGHT, false, None, None, &s).triggers,
            None
        );
        // Golpe al disparar, aunque no haya preajuste.
        f.flash(100);
        assert!(f
            .output(150, DEFAULT_LIGHT, false, None, None, &s)
            .triggers
            .is_some());
        assert_eq!(
            f.output(300, DEFAULT_LIGHT, false, None, None, &s).triggers,
            Some([effect_off(), effect_off()])
        );
    }

    #[test]
    fn low_battery_blinks_red_and_settings_off() {
        let mut f = Feedback::default();
        let s = FeedbackSettings::default();
        assert_eq!(
            f.output(0, DEFAULT_LIGHT, true, Some(10), None, &s).light,
            Some([255, 0, 0])
        );
        assert_eq!(
            f.output(600, DEFAULT_LIGHT, true, Some(10), None, &s).light,
            Some([40, 0, 0])
        );
        assert_eq!(
            f.output(0, DEFAULT_LIGHT, true, Some(10), None, &s)
                .mute_led,
            Some(1)
        );
        let off = FeedbackSettings {
            light: false,
            flash: false,
            rumble: false,
            mute_led: false,
            battery: false,
            trigger_kick: false,
        };
        f.pulse(0, 1);
        f.flash(0);
        assert!(f
            .output(10, DEFAULT_LIGHT, true, Some(10), None, &off)
            .is_empty());
    }
}
