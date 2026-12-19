//! Tabla de teclas: nombre <-> codigo virtual (VK) de Windows.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Tecla del teclado identificada por su codigo virtual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(pub u16);

const NAMED: &[(&str, u16)] = &[
    ("Esc", 0x1B),
    ("Enter", 0x0D),
    ("Espacio", 0x20),
    ("Tab", 0x09),
    ("Retroceso", 0x08),
    ("BloqMayus", 0x14),
    ("ShiftIzq", 0xA0),
    ("ShiftDer", 0xA1),
    ("CtrlIzq", 0xA2),
    ("CtrlDer", 0xA3),
    ("AltIzq", 0xA4),
    ("AltDer", 0xA5),
    ("WinIzq", 0x5B),
    ("WinDer", 0x5C),
    ("Menu", 0x5D),
    ("Izquierda", 0x25),
    ("Arriba", 0x26),
    ("Derecha", 0x27),
    ("Abajo", 0x28),
    ("Insert", 0x2D),
    ("Suprimir", 0x2E),
    ("Inicio", 0x24),
    ("Fin", 0x23),
    ("RePag", 0x21),
    ("AvPag", 0x22),
    ("ImprPant", 0x2C),
    ("BloqDespl", 0x91),
    ("Pausa", 0x13),
    ("BloqNum", 0x90),
    ("Num*", 0x6A),
    ("Num+", 0x6B),
    ("Num-", 0x6D),
    ("Num.", 0x6E),
    ("Num/", 0x6F),
    (";", 0xBA),
    ("=", 0xBB),
    (",", 0xBC),
    ("-", 0xBD),
    (".", 0xBE),
    ("/", 0xBF),
    ("`", 0xC0),
    ("[", 0xDB),
    ("\\", 0xDC),
    ("]", 0xDD),
    ("'", 0xDE),
    ("<>", 0xE2),
    ("Silencio", 0xAD),
    ("VolumenAbajo", 0xAE),
    ("VolumenArriba", 0xAF),
    ("Siguiente", 0xB0),
    ("Anterior", 0xB1),
    ("DetenerMedia", 0xB2),
    ("PlayPausa", 0xB3),
    // Genericos (los hooks suelen dar las versiones izq/der).
    ("Shift", 0x10),
    ("Ctrl", 0x11),
    ("Alt", 0x12),
];

/// Teclas que llevan el flag "extendido" al enviarse por scancode.
const EXTENDED: &[u16] = &[
    0xA3, 0xA5, 0x5B, 0x5C, 0x5D, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E, 0x24, 0x23, 0x21, 0x22, 0x90,
    0x6F, 0x2C, 0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3,
];

impl Key {
    pub fn name(self) -> String {
        let vk = self.0;
        match vk {
            0x41..=0x5A | 0x30..=0x39 => (vk as u8 as char).to_string(),
            0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
            0x60..=0x69 => format!("Num{}", vk - 0x60),
            _ => NAMED
                .iter()
                .find(|(_, v)| *v == vk)
                .map(|(n, _)| n.to_string())
                .unwrap_or_else(|| format!("VK{vk}")),
        }
    }

    pub fn from_name(name: &str) -> Option<Key> {
        let n = name.trim();
        if n.chars().count() == 1 {
            let c = n.chars().next()?.to_ascii_uppercase();
            if c.is_ascii_uppercase() || c.is_ascii_digit() {
                return Some(Key(c as u16));
            }
        }
        if let Some(rest) = n.strip_prefix('F').or_else(|| n.strip_prefix('f')) {
            if let Ok(f) = rest.parse::<u16>() {
                if (1..=24).contains(&f) {
                    return Some(Key(0x70 + f - 1));
                }
            }
        }
        if let Some(rest) = n.strip_prefix("Num") {
            if let Ok(d) = rest.parse::<u16>() {
                if d <= 9 {
                    return Some(Key(0x60 + d));
                }
            }
        }
        if let Some(rest) = n.strip_prefix("VK") {
            if let Ok(v) = rest.parse::<u16>() {
                return Some(Key(v));
            }
        }
        NAMED
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| Key(*v))
    }

    pub fn is_extended(self) -> bool {
        EXTENDED.contains(&self.0)
    }

    /// Todas las teclas con nombre, para los selectores de la interfaz.
    pub fn all() -> Vec<Key> {
        let mut v: Vec<Key> = (0x41..=0x5A).map(Key).collect();
        v.extend((0x30..=0x39).map(Key));
        v.extend((0x70..=0x7B).map(Key)); // F1-F12
        v.extend(NAMED.iter().map(|(_, vk)| Key(*vk)));
        v.extend((0x60..=0x69).map(Key));
        v.extend((0x7C..=0x87).map(Key)); // F13-F24
        v
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Key::from_name(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("tecla desconocida: {s}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_roundtrip() {
        for k in Key::all() {
            assert_eq!(Key::from_name(&k.name()), Some(k), "fallo con {}", k.name());
        }
        assert_eq!(Key::from_name("w"), Some(Key(0x57)));
        assert_eq!(Key::from_name("F12"), Some(Key(0x7B)));
        assert_eq!(Key(0xFF).name(), "VK255");
        assert_eq!(Key::from_name("VK255"), Some(Key(0xFF)));
        assert_eq!(Key::from_name("NoExiste"), None);
        assert_eq!(Key::from_name("PlayPausa"), Some(Key(0xB3)));
        assert!(Key(0xAF).is_extended());
    }

    #[test]
    fn serde_as_string() {
        let json = serde_json::to_string(&Key(0x20)).unwrap();
        assert_eq!(json, "\"Espacio\"");
        let k: Key = serde_json::from_str("\"ShiftIzq\"").unwrap();
        assert_eq!(k, Key(0xA0));
    }
}
