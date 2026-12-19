//! Modelo de scripts y guardado en `Documentos\DualSense Macros\<Juego>\*.json`.

use crate::keys::Key;
use crate::output::MouseButton;
use crate::pad::{Button, Dir8, Stick, TouchGesture, Trigger};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const GAME_FILE: &str = "juego.json";
pub const CONFIG_FILE: &str = "config.json";

/// Cuando estan activos los scripts de un juego.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GameMode {
    /// Siempre activos.
    #[default]
    Always,
    /// Solo cuando el .exe del juego esta en primer plano.
    Foreground,
    /// Ninguno se ejecuta.
    Off,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// Usar un stick como raton mientras el juego esta activo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickMouse {
    pub enabled: bool,
    pub stick: Stick,
    /// Pixeles por segundo con el stick a fondo.
    pub speed: f32,
    /// Zona muerta (0..1) donde no se mueve.
    pub deadzone: f32,
    /// Exponente de la curva: 1 lineal, 2 suave, 3 muy suave.
    pub curve: f32,
}

impl Default for StickMouse {
    fn default() -> Self {
        StickMouse {
            enabled: false,
            stick: Stick::Right,
            speed: 1200.0,
            deadzone: 0.12,
            curve: 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GameConfig {
    /// Nombre del ejecutable, ej. "GTA5.exe".
    pub exe: String,
    pub mode: GameMode,
    pub stick_mouse: StickMouse,
    /// Color de la barra de luz mientras el juego esta activo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<[u8; 3]>,
}

/// Que hace que se dispare un script.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TriggerKind {
    /// Todos los botones presionados a la vez (al completarse la combinacion).
    Combo { buttons: Vec<Button> },
    /// Mantener un boton al menos `ms` milisegundos.
    Hold { button: Button, ms: u32 },
    /// Dos toques seguidos separados por menos de `max_gap_ms`.
    DoubleTap { button: Button, max_gap_ms: u32 },
    /// Al soltar un boton.
    Release { button: Button },
    /// Stick inclinado hacia una direccion (magnitud 0..1).
    Stick {
        stick: Stick,
        dir: Dir8,
        min_mag: f32,
    },
    /// Gatillo analogico pasando un umbral (0..255).
    Trigger { trigger: Trigger, threshold: u8 },
    /// Toque corto: soltar el boton antes de `max_ms`. Con un "Mantener" mas largo
    /// del mismo boton, toque y mantener hacen cosas distintas.
    Tap { button: Button, max_ms: u32 },
    /// Gesto en el touchpad.
    Touch { gesture: TouchGesture },
}

impl Default for TriggerKind {
    fn default() -> Self {
        TriggerKind::Combo {
            buttons: vec![Button::L1, Button::Cross],
        }
    }
}

impl TriggerKind {
    /// Descripcion corta para la lista.
    pub fn describe(&self) -> String {
        match self {
            TriggerKind::Combo { buttons } => {
                if buttons.is_empty() {
                    "(sin botones)".into()
                } else {
                    buttons
                        .iter()
                        .map(|b| b.label())
                        .collect::<Vec<_>>()
                        .join(" + ")
                }
            }
            TriggerKind::Hold { button, ms } => format!("Mantener {} {} ms", button.label(), ms),
            TriggerKind::DoubleTap { button, .. } => format!("Doble {}", button.label()),
            TriggerKind::Release { button } => format!("Soltar {}", button.label()),
            TriggerKind::Stick { stick, dir, .. } => format!("{} {}", stick.label(), dir.label()),
            TriggerKind::Trigger { trigger, threshold } => {
                format!("{:?} > {}", trigger, threshold)
            }
            TriggerKind::Tap { button, max_ms } => {
                format!("Toque {} < {} ms", button.label(), max_ms)
            }
            TriggerKind::Touch { gesture } => {
                format!("Touchpad: {}", gesture.label().to_lowercase())
            }
        }
    }
}

/// Como se ejecuta la secuencia una vez disparada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RunMode {
    /// Una vez por disparo.
    #[default]
    Once,
    /// Repite en bucle mientras se mantenga el disparador.
    RepeatWhileHeld,
    /// Primer disparo arranca el bucle, el siguiente lo detiene.
    Toggle,
}

/// Accion de un paso.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Presiona y suelta la tecla, manteniendola `hold_ms`.
    KeyTap {
        key: Key,
        hold_ms: u32,
    },
    KeyDown {
        key: Key,
    },
    KeyUp {
        key: Key,
    },
    MouseClick {
        button: MouseButton,
        hold_ms: u32,
    },
    MouseDown {
        button: MouseButton,
    },
    MouseUp {
        button: MouseButton,
    },
    MouseMove {
        dx: i32,
        dy: i32,
    },
    Wheel {
        delta: i32,
    },
    /// Solo espera (usa la espera del paso).
    Wait,
    /// Escribe un texto letra por letra (sirve para cualquier idioma y simbolo).
    Text {
        text: String,
        interval_ms: u32,
    },
    /// Repite los `steps` pasos anteriores hasta completar `times` vueltas en total.
    Repeat {
        steps: u32,
        times: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Espera antes de ejecutar la accion.
    #[serde(default)]
    pub delay_ms: u32,
    /// Variacion aleatoria de la espera (+/- ms) para que parezca mas humano.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub jitter_ms: u32,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Script {
    pub name: String,
    pub enabled: bool,
    pub trigger: TriggerKind,
    pub run_mode: RunMode,
    /// Corta la secuencia si se suelta el disparador antes de terminar.
    pub cancel_on_release: bool,
    pub steps: Vec<Step>,
    /// Nombre del archivo (sin .json) en el que esta guardado.
    #[serde(skip)]
    pub file: String,
}

impl Default for Script {
    fn default() -> Self {
        Script {
            name: "Nuevo script".into(),
            enabled: false,
            trigger: TriggerKind::default(),
            run_mode: RunMode::Once,
            cancel_on_release: false,
            steps: Vec::new(),
            file: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    /// Nombre de la carpeta.
    pub name: String,
    pub config: GameConfig,
    pub scripts: Vec<Script>,
}

/// Configuracion general de la app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub macros_enabled: bool,
    /// Tecla que detiene las grabaciones de teclado (no se graba).
    pub stop_record_key: Key,
    /// Mantener PS un segundo corta todas las macros.
    pub estop_enabled: bool,
    /// Modo simulacion: no manda teclas, solo las anota en el registro.
    pub simulate: bool,
    /// Cerrar la ventana la deja en la bandeja en vez de salir.
    pub close_to_tray: bool,
    /// Barra de luz con el color del juego activo.
    pub light_enabled: bool,
    /// Destello de la barra al disparar una macro.
    pub flash_on_fire: bool,
    /// Vibracion al encender/apagar un bucle y en la parada de emergencia.
    pub rumble_feedback: bool,
    /// LED de mute encendido con las macros en pausa.
    pub mute_led_paused: bool,
    /// Barra roja intermitente con poca bateria.
    pub battery_warning: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            macros_enabled: true,
            stop_record_key: Key(0x7B), // F12
            estop_enabled: true,
            simulate: false,
            close_to_tray: true,
            light_enabled: true,
            flash_on_fire: true,
            rumble_feedback: true,
            mute_led_paused: true,
            battery_warning: true,
        }
    }
}

/// Carpeta raiz por defecto: `Documentos\DualSense Macros`.
pub fn default_root() -> PathBuf {
    dirs::document_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("DualSense Macros")
}

/// Convierte un nombre en un nombre de archivo/carpeta valido en Windows.
pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() {
        "sin_nombre".into()
    } else {
        trimmed
    }
}

/// Biblioteca de juegos y scripts guardada en disco.
pub struct Library {
    pub root: PathBuf,
    pub games: Vec<Game>,
    pub config: AppConfig,
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let json = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> io::Result<T> {
    let text = std::fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

impl Library {
    /// Carga todo desde `root`. Si no existe, la crea con un juego de ejemplo.
    pub fn load(root: PathBuf) -> io::Result<Library> {
        let first_run = !root.exists();
        std::fs::create_dir_all(&root)?;
        let config = read_json(&root.join(CONFIG_FILE)).unwrap_or_default();
        let mut lib = Library {
            root,
            games: Vec::new(),
            config,
        };
        if first_run {
            lib.create_example()?;
        }
        lib.reload()?;
        Ok(lib)
    }

    pub fn reload(&mut self) -> io::Result<()> {
        let mut games = Vec::new();
        for entry in std::fs::read_dir(&self.root)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let dir = entry.path();
            let config = read_json(&dir.join(GAME_FILE)).unwrap_or_default();
            let mut scripts = Vec::new();
            for f in std::fs::read_dir(&dir)? {
                let path = f?.path();
                let is_json = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"));
                if !is_json || path.file_name().is_some_and(|n| n == GAME_FILE) {
                    continue;
                }
                match read_json::<Script>(&path) {
                    Ok(mut s) => {
                        s.file = path.file_stem().unwrap().to_string_lossy().to_string();
                        scripts.push(s);
                    }
                    Err(e) => eprintln!("No se pudo leer {}: {e}", path.display()),
                }
            }
            scripts.sort_by_key(|s| s.name.to_lowercase());
            games.push(Game {
                name,
                config,
                scripts,
            });
        }
        games.sort_by_key(|g| g.name.to_lowercase());
        self.games = games;
        Ok(())
    }

    pub fn game_dir(&self, game: &str) -> PathBuf {
        self.root.join(game)
    }

    pub fn save_config(&self) -> io::Result<()> {
        write_json(&self.root.join(CONFIG_FILE), &self.config)
    }

    /// Crea una carpeta de juego nueva y devuelve su indice.
    pub fn create_game(&mut self, name: &str) -> io::Result<usize> {
        let base = sanitize(name);
        let mut folder = base.clone();
        let mut n = 2;
        while self.game_dir(&folder).exists() {
            folder = format!("{base} ({n})");
            n += 1;
        }
        std::fs::create_dir_all(self.game_dir(&folder))?;
        let game = Game {
            name: folder.clone(),
            config: GameConfig::default(),
            scripts: Vec::new(),
        };
        write_json(&self.game_dir(&game.name).join(GAME_FILE), &game.config)?;
        self.games.push(game);
        self.games.sort_by_key(|g| g.name.to_lowercase());
        Ok(self
            .games
            .iter()
            .position(|g| g.name == folder)
            .unwrap_or(0))
    }

    pub fn rename_game(&mut self, gi: usize, new_name: &str) -> io::Result<()> {
        let target = sanitize(new_name);
        if target == self.games[gi].name {
            return Ok(());
        }
        if self.game_dir(&target).exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "ya existe un juego con ese nombre",
            ));
        }
        std::fs::rename(self.game_dir(&self.games[gi].name), self.game_dir(&target))?;
        self.games[gi].name = target;
        Ok(())
    }

    /// Borra la carpeta del juego con todos sus scripts.
    pub fn delete_game(&mut self, gi: usize) -> io::Result<()> {
        std::fs::remove_dir_all(self.game_dir(&self.games[gi].name))?;
        self.games.remove(gi);
        Ok(())
    }

    pub fn save_game_config(&self, gi: usize) -> io::Result<()> {
        let g = &self.games[gi];
        write_json(&self.game_dir(&g.name).join(GAME_FILE), &g.config)
    }

    /// Guarda el script; si cambio el nombre, renombra su archivo.
    pub fn save_script(&mut self, gi: usize, si: usize) -> io::Result<()> {
        let dir = self.game_dir(&self.games[gi].name);
        let base = sanitize(&self.games[gi].scripts[si].name);
        let current = self.games[gi].scripts[si].file.clone();
        let mut stem = base.clone();
        let mut n = 2;
        // Evita pisar el archivo de otro script.
        while stem.eq_ignore_ascii_case("juego")
            || (stem != current && dir.join(format!("{stem}.json")).exists())
        {
            stem = format!("{base} ({n})");
            n += 1;
        }
        let script = &mut self.games[gi].scripts[si];
        write_json(&dir.join(format!("{stem}.json")), script)?;
        if !current.is_empty() && current != stem {
            let _ = std::fs::remove_file(dir.join(format!("{current}.json")));
        }
        script.file = stem;
        Ok(())
    }

    /// Agrega un script al juego, lo guarda y devuelve su indice.
    pub fn add_script(&mut self, gi: usize, script: Script) -> io::Result<usize> {
        self.games[gi].scripts.push(script);
        let si = self.games[gi].scripts.len() - 1;
        self.save_script(gi, si)?;
        Ok(si)
    }

    pub fn delete_script(&mut self, gi: usize, si: usize) -> io::Result<()> {
        let dir = self.game_dir(&self.games[gi].name);
        let s = self.games[gi].scripts.remove(si);
        if !s.file.is_empty() {
            std::fs::remove_file(dir.join(format!("{}.json", s.file)))?;
        }
        Ok(())
    }

    fn create_example(&mut self) -> io::Result<()> {
        let dir = self.root.join("GTA V");
        std::fs::create_dir_all(&dir)?;
        write_json(
            &dir.join(GAME_FILE),
            &GameConfig {
                exe: "GTA5.exe".into(),
                mode: GameMode::Foreground,
                ..Default::default()
            },
        )?;
        let tap = |c: char, delay| Step {
            jitter_ms: 0,
            delay_ms: delay,
            action: Action::KeyTap {
                key: Key(c as u16),
                hold_ms: 30,
            },
        };
        let example = Script {
            name: "Ejemplo L1 + X".into(),
            enabled: false,
            trigger: TriggerKind::Combo {
                buttons: vec![Button::L1, Button::Cross],
            },
            steps: vec![tap('H', 0), tap('O', 100), tap('L', 100), tap('A', 100)],
            ..Script::default()
        };
        write_json(&dir.join("Ejemplo L1 + X.json"), &example)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "dsm_test_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize("GTA: V?"), "GTA_ V_");
        assert_eq!(sanitize("  ...  "), "sin_nombre");
        assert_eq!(sanitize("hola. "), "hola");
    }

    #[test]
    fn script_json_roundtrip() {
        let s = Script {
            name: "Prueba".into(),
            enabled: true,
            trigger: TriggerKind::Stick {
                stick: Stick::Left,
                dir: Dir8::UpLeft,
                min_mag: 0.7,
            },
            run_mode: RunMode::Toggle,
            cancel_on_release: true,
            steps: vec![
                Step {
                    jitter_ms: 0,
                    delay_ms: 0,
                    action: Action::KeyDown { key: Key(0x57) },
                },
                Step {
                    jitter_ms: 0,
                    delay_ms: 250,
                    action: Action::MouseClick {
                        button: MouseButton::Left,
                        hold_ms: 20,
                    },
                },
                Step {
                    jitter_ms: 0,
                    delay_ms: 5,
                    action: Action::Wait,
                },
            ],
            file: String::new(),
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: Script = serde_json::from_str(&json).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn library_create_save_rename_delete() {
        let root = temp_root("lib");
        let mut lib = Library::load(root.clone()).unwrap();
        // Primera vez: juego de ejemplo.
        assert_eq!(lib.games.len(), 1);
        assert_eq!(lib.games[0].name, "GTA V");
        assert_eq!(lib.games[0].config.exe, "GTA5.exe");
        assert_eq!(lib.games[0].scripts.len(), 1);

        let gi = lib.create_game("Elden Ring").unwrap();
        assert_eq!(lib.games[gi].name, "Elden Ring");
        let si = lib.add_script(gi, Script::default()).unwrap();
        assert!(root.join("Elden Ring").join("Nuevo script.json").exists());

        // Dos scripts con el mismo nombre no se pisan.
        let si2 = lib.add_script(gi, Script::default()).unwrap();
        assert_eq!(lib.games[gi].scripts[si2].file, "Nuevo script (2)");

        // Renombrar mueve el archivo.
        lib.games[gi].scripts[si].name = "Rodar".into();
        lib.save_script(gi, si).unwrap();
        assert!(root.join("Elden Ring").join("Rodar.json").exists());
        assert!(!root.join("Elden Ring").join("Nuevo script.json").exists());

        lib.games[gi].config.mode = GameMode::Off;
        lib.save_game_config(gi).unwrap();

        let mut again = Library::load(root.clone()).unwrap();
        let g = again
            .games
            .iter()
            .position(|g| g.name == "Elden Ring")
            .unwrap();
        assert_eq!(again.games[g].config.mode, GameMode::Off);
        let names: Vec<_> = again.games[g]
            .scripts
            .iter()
            .map(|s| s.name.clone())
            .collect();
        assert_eq!(names, vec!["Nuevo script", "Rodar"]);

        again.delete_script(g, 0).unwrap();
        assert_eq!(
            std::fs::read_dir(root.join("Elden Ring")).unwrap().count(),
            2
        );
        again.rename_game(g, "ER").unwrap();
        assert!(root.join("ER").exists());
        again.delete_game(g).unwrap();
        assert!(!root.join("ER").exists());

        std::fs::remove_dir_all(root).unwrap();
    }
}
