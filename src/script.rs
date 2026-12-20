//! Modelo de scripts y guardado en `Documentos\DualSense Macros\<Juego>\*.json`.

use crate::keys::Key;
use crate::output::MouseButton;
use crate::pad::{
    AdaptiveTriggers, Button, Dir8, LightMode, MotionGesture, Stick, TouchGesture, Trigger,
};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const GAME_FILE: &str = "juego.json";
pub const CONFIG_FILE: &str = "config.json";
/// Carpeta oculta donde van los juegos y scripts borrados (se pueden recuperar).
pub const TRASH_DIR: &str = ".papelera";
/// Lo que esta en la papelera hace mas de esto se borra del todo al abrir la app.
const TRASH_KEEP_SECS: u64 = 7 * 24 * 60 * 60;

/// Archivo dentro de un borrado de script que dice de que juego era.
const TRASH_ORIGIN: &str = ".origen";

/// Un borrado que sigue en la papelera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashEntry {
    /// Cuando se borro (ms desde 1970).
    pub stamp: u128,
    pub item: Trashed,
    /// Scripts que tenia el juego (0 para un script suelto).
    pub scripts: usize,
}

/// Algo que se mando a la papelera y se puede devolver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trashed {
    Game {
        name: String,
        /// Carpeta del juego dentro de la papelera.
        path: PathBuf,
    },
    Script {
        game: String,
        name: String,
        /// Archivo del script dentro de la papelera.
        path: PathBuf,
    },
}

impl Trashed {
    pub fn describe(&self) -> String {
        match self {
            Trashed::Game { name, .. } => format!("Juego \"{name}\" borrado"),
            Trashed::Script { name, .. } => format!("Script \"{name}\" borrado"),
        }
    }
}

fn unix_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Primer nombre libre: `base`, `base (2)`, `base (3)`...
fn free_path(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{base}{ext}")
        } else {
            format!("{base} ({n}){ext}")
        };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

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

/// Cuando mueve el raton el giroscopio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GyroActivation {
    #[default]
    Always,
    /// Con un dedo sobre el touchpad.
    Touching,
    /// Mientras se mantiene un boton.
    Hold(Button),
}

/// Mover el raton girando el mando.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GyroMouse {
    pub enabled: bool,
    /// Pixeles por grado girado.
    pub speed: f32,
    pub activation: GyroActivation,
    pub invert_y: bool,
}

impl Default for GyroMouse {
    fn default() -> Self {
        GyroMouse {
            enabled: false,
            speed: 8.0,
            activation: GyroActivation::Touching,
            invert_y: false,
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
    pub gyro_mouse: GyroMouse,
    /// Color de la barra de luz mientras el juego esta activo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<[u8; 3]>,
    /// Animacion de la barra de luz mientras el juego esta activo.
    #[serde(skip_serializing_if = "LightMode::is_static")]
    pub light_mode: LightMode,
    /// Resistencia de L2 y R2 mientras el juego esta activo.
    #[serde(skip_serializing_if = "AdaptiveTriggers::is_off")]
    pub adaptive: AdaptiveTriggers,
    /// Perfiles del juego (ej. "A pie", "En auto"). Vacio = sin perfiles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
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
    /// Sacudir o inclinar el mando.
    Motion { gesture: MotionGesture },
    /// Botones apretados en orden, con menos de `max_gap_ms` entre uno y otro.
    Sequence {
        buttons: Vec<Button>,
        max_gap_ms: u32,
    },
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
            TriggerKind::Motion { gesture } => format!("Mando: {}", gesture.label().to_lowercase()),
            TriggerKind::Sequence { buttons, .. } => {
                if buttons.is_empty() {
                    "Secuencia (sin botones)".into()
                } else {
                    buttons
                        .iter()
                        .map(|b| b.label())
                        .collect::<Vec<_>>()
                        .join(" > ")
                }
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
    /// Cada disparo ejecuta la opcion siguiente (separadas por pasos "Opcion").
    Cycle,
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
    /// Espera hasta que se cumpla una condicion (o hasta `timeout_ms`; 0 = sin limite).
    WaitUntil {
        cond: WaitCond,
        timeout_ms: u32,
        /// Si se vence el tiempo, corta el script en vez de seguir.
        #[serde(default)]
        stop_on_timeout: bool,
    },
    /// Separador del modo Ciclo: lo que sigue es la opcion siguiente.
    CycleOption,
    /// Cambia el perfil activo del juego.
    Profile {
        target: ProfileTarget,
    },
}

/// A que perfil cambia el paso "Cambiar perfil".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileTarget {
    Next,
    Prev,
    Named(String),
}

impl ProfileTarget {
    /// Indice del perfil al que se cambia desde `current` (None si no existe).
    pub fn resolve(&self, profiles: &[String], current: usize) -> Option<usize> {
        let n = profiles.len();
        if n == 0 {
            return None;
        }
        match self {
            ProfileTarget::Next => Some((current + 1) % n),
            ProfileTarget::Prev => Some((current + n - 1) % n),
            ProfileTarget::Named(name) => profiles.iter().position(|p| p == name),
        }
    }
}

/// Condicion de "Esperar condicion".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitCond {
    /// Hasta que el boton del mando este suelto.
    ButtonUp(Button),
    /// Hasta que el boton del mando este apretado.
    ButtonDown(Button),
    /// Hasta que el pixel (x, y) tenga (`appear`) o deje de tener ese color.
    Pixel {
        x: i32,
        y: i32,
        rgb: [u8; 3],
        tolerance: u8,
        appear: bool,
    },
}

impl WaitCond {
    /// Si el color `c` se parece a `rgb` (diferencia de cada canal <= tolerancia).
    pub fn color_close(c: [u8; 3], rgb: [u8; 3], tolerance: u8) -> bool {
        c.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= tolerance)
    }
}

/// Divide los pasos de un script en Ciclo en sus opciones (separadas por `CycleOption`).
/// Las opciones vacias no cuentan.
pub fn cycle_options(steps: &[Step]) -> Vec<Vec<Step>> {
    steps
        .split(|s| s.action == Action::CycleOption)
        .filter(|o| !o.is_empty())
        .map(|o| o.to_vec())
        .collect()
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
    /// Capa: solo se dispara mientras se mantiene este boton (que no hace falta incluir en el combo).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<Button>,
    /// Perfil en el que funciona (ninguno = en todos).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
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
            layer: None,
            profile: None,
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
    /// Golpe de vibracion en los gatillos al disparar una macro.
    pub trigger_kick: bool,
    /// Aviso en pantalla sobre el juego.
    pub overlay: OverlayConfig,
    /// Zonas muertas de sticks y gatillos (para mandos con juego o desgaste).
    pub deadzones: crate::pad::Deadzones,
}

/// Aviso en pantalla: si esta encendido, donde aparece y para que eventos.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayConfig {
    pub enabled: bool,
    pub corner: crate::overlay::Corner,
    /// Cada vez que se dispara un script (puede ser mucho en juegos rapidos).
    pub on_fire: bool,
    /// Al encender o apagar un bucle, y en la parada de emergencia.
    pub on_loop: bool,
    /// Al cambiar de perfil.
    pub on_profile: bool,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        OverlayConfig {
            enabled: true,
            corner: crate::overlay::Corner::TopRight,
            on_fire: false,
            on_loop: true,
            on_profile: true,
        }
    }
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
            trigger_kick: true,
            overlay: OverlayConfig::default(),
            deadzones: crate::pad::Deadzones::default(),
        }
    }
}

/// Carpeta raiz por defecto: `Documentos\DualSense Macros`.
pub fn default_root() -> PathBuf {
    // Permite usar otra carpeta (para pruebas o una copia portable).
    if let Some(dir) = std::env::var_os("DUALSENSE_MACROS_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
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
        lib.purge_trash();
        lib.reload()?;
        Ok(lib)
    }

    fn trash_root(&self) -> PathBuf {
        self.root.join(TRASH_DIR)
    }

    /// Carpeta nueva y unica dentro de la papelera para un borrado.
    fn new_trash_slot(&self) -> io::Result<PathBuf> {
        let base = self.trash_root();
        let mut stamp = unix_millis();
        loop {
            let p = base.join(stamp.to_string());
            if !p.exists() {
                std::fs::create_dir_all(&p)?;
                return Ok(p);
            }
            stamp += 1;
        }
    }

    /// Lo que hay en la papelera, lo mas nuevo primero.
    pub fn list_trash(&self) -> Vec<TrashEntry> {
        let Ok(slots) = std::fs::read_dir(self.trash_root()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for slot in slots.flatten() {
            let Some(stamp) = slot
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u128>().ok())
            else {
                continue;
            };
            let dir = slot.path();
            let origin = std::fs::read_to_string(dir.join(TRASH_ORIGIN))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let Ok(items) = std::fs::read_dir(&dir) else {
                continue;
            };
            for it in items.flatten() {
                let path = it.path();
                let fname = it.file_name().to_string_lossy().to_string();
                if path.is_dir() {
                    let scripts = std::fs::read_dir(&path)
                        .map(|r| {
                            r.flatten()
                                .filter(|f| {
                                    let n = f.file_name().to_string_lossy().to_string();
                                    n.ends_with(".json") && n != GAME_FILE
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    out.push(TrashEntry {
                        stamp,
                        item: Trashed::Game { name: fname, path },
                        scripts,
                    });
                } else if fname.ends_with(".json") {
                    let stem = fname.trim_end_matches(".json").to_string();
                    let name = read_json::<Script>(&path).map(|s| s.name).unwrap_or(stem);
                    out.push(TrashEntry {
                        stamp,
                        item: Trashed::Script {
                            // Los borrados viejos no guardaban el juego.
                            game: origin.clone().unwrap_or_else(|| "Recuperados".into()),
                            name,
                            path,
                        },
                        scripts: 0,
                    });
                }
            }
        }
        out.sort_by(|a, b| b.stamp.cmp(&a.stamp));
        out
    }

    /// Borra del todo lo que lleva mucho tiempo en la papelera.
    fn purge_trash(&self) {
        let Ok(entries) = std::fs::read_dir(self.trash_root()) else {
            return;
        };
        let now = unix_millis();
        for e in entries.flatten() {
            let stamp = e.file_name().to_string_lossy().parse::<u128>().ok();
            if stamp.is_some_and(|s| now.saturating_sub(s) > TRASH_KEEP_SECS as u128 * 1000) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    /// Devuelve a su lugar algo de la papelera y vuelve a leer todo.
    /// Devuelve el nombre del juego y (si era un script) el archivo restaurado.
    pub fn restore(&mut self, t: &Trashed) -> io::Result<(String, Option<String>)> {
        let out = match t {
            Trashed::Game { name, path } => {
                let target = free_path(&self.root, name, "");
                std::fs::rename(path, &target)?;
                let restored = target.file_name().unwrap().to_string_lossy().to_string();
                (restored, None)
            }
            Trashed::Script { game, path, .. } => {
                let dir = self.game_dir(game);
                std::fs::create_dir_all(&dir)?;
                let stem = path.file_stem().unwrap().to_string_lossy().to_string();
                let target = free_path(&dir, &stem, ".json");
                std::fs::rename(path, &target)?;
                let file = target.file_stem().unwrap().to_string_lossy().to_string();
                (game.clone(), Some(file))
            }
        };
        // Borra la carpeta del borrado, que ya quedo vacia.
        let (Trashed::Game { path, .. } | Trashed::Script { path, .. }) = t;
        if let Some(slot) = path
            .ancestors()
            .find(|a| a.parent() == Some(self.trash_root().as_path()))
        {
            let _ = std::fs::remove_dir_all(slot);
        }
        self.reload()?;
        Ok(out)
    }

    pub fn reload(&mut self) -> io::Result<()> {
        let mut games = Vec::new();
        for entry in std::fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            // Las carpetas ocultas (como la papelera) no son juegos.
            if !entry.file_type()?.is_dir() || name.starts_with('.') {
                continue;
            }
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

    /// Manda la carpeta del juego (con todos sus scripts) a la papelera.
    pub fn delete_game(&mut self, gi: usize) -> io::Result<Trashed> {
        let name = self.games[gi].name.clone();
        let slot = self.new_trash_slot()?;
        let path = slot.join(&name);
        std::fs::rename(self.game_dir(&name), &path)?;
        self.games.remove(gi);
        Ok(Trashed::Game { name, path })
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

    /// Manda el script a la papelera.
    pub fn delete_script(&mut self, gi: usize, si: usize) -> io::Result<Trashed> {
        let game = self.games[gi].name.clone();
        let dir = self.game_dir(&game);
        let s = &self.games[gi].scripts[si];
        let file = if s.file.is_empty() {
            sanitize(&s.name)
        } else {
            s.file.clone()
        };
        let src = dir.join(format!("{file}.json"));
        let slot = self.new_trash_slot()?;
        // Recuerda de que juego era, para poder restaurarlo desde la Papelera.
        let _ = std::fs::write(slot.join(TRASH_ORIGIN), &game);
        let path = slot.join(format!("{file}.json"));
        if src.exists() {
            std::fs::rename(&src, &path)?;
        } else {
            // Nunca se guardo: se guarda directo en la papelera para poder recuperarlo.
            write_json(&path, s)?;
        }
        let s = self.games[gi].scripts.remove(si);
        Ok(Trashed::Script {
            game,
            name: s.name,
            path,
        })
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

// ---------------------------------------------------------------------------
// Exportar e importar (.dsmacros)
// ---------------------------------------------------------------------------

/// Extension de los archivos para compartir scripts.
pub const EXPORT_EXT: &str = "dsmacros";

/// Contenido de un archivo .dsmacros: un juego entero o solo scripts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportFile {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<ExportGame>,
    #[serde(default)]
    pub scripts: Vec<Script>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportGame {
    pub name: String,
    #[serde(default)]
    pub config: GameConfig,
}

/// Devuelve `base` o "base (2)", "base (3)"... el primero que no este en `taken`.
pub fn unique_name(base: &str, taken: &[&str]) -> String {
    if !taken.contains(&base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} ({n})"))
        .find(|c| !taken.contains(&c.as_str()))
        .unwrap_or_else(|| base.to_string())
}

impl Library {
    pub fn export_game(&self, gi: usize) -> ExportFile {
        let g = &self.games[gi];
        ExportFile {
            version: 1,
            game: Some(ExportGame {
                name: g.name.clone(),
                config: g.config.clone(),
            }),
            scripts: g.scripts.clone(),
        }
    }

    pub fn export_script(&self, gi: usize, si: usize) -> ExportFile {
        ExportFile {
            version: 1,
            game: None,
            scripts: vec![self.games[gi].scripts[si].clone()],
        }
    }

    /// Agrega scripts a un juego sin pisar nada: los nombres repetidos pasan a "Nombre (2)".
    /// Devuelve cuantos se agregaron.
    pub fn import_scripts(&mut self, gi: usize, scripts: Vec<Script>) -> io::Result<usize> {
        let mut n = 0;
        for mut s in scripts {
            let taken: Vec<String> = self.games[gi]
                .scripts
                .iter()
                .map(|x| x.name.clone())
                .collect();
            let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
            s.name = unique_name(&s.name, &taken);
            s.file.clear();
            // Un perfil que el juego no tiene se agrega, para que el script siga funcionando.
            if let Some(p) = &s.profile {
                if !self.games[gi].config.profiles.contains(p) {
                    self.games[gi].config.profiles.push(p.clone());
                    self.save_game_config(gi)?;
                }
            }
            self.add_script(gi, s)?;
            n += 1;
        }
        Ok(n)
    }

    /// Crea un juego nuevo con la configuracion y los scripts del archivo
    /// (si el nombre ya existe queda "Nombre (2)"). Devuelve su indice.
    pub fn import_game(&mut self, file: ExportFile) -> io::Result<usize> {
        let eg = file.game.unwrap_or(ExportGame {
            name: "Importado".into(),
            config: GameConfig::default(),
        });
        let gi = self.create_game(&eg.name)?;
        self.games[gi].config = eg.config;
        self.save_game_config(gi)?;
        self.import_scripts(gi, file.scripts)?;
        Ok(gi)
    }
}

/// Guarda un archivo .dsmacros.
pub fn write_export(path: &Path, file: &ExportFile) -> io::Result<()> {
    let text = serde_json::to_string_pretty(file).map_err(io::Error::other)?;
    std::fs::write(path, text)
}

/// Lee un archivo .dsmacros.
pub fn read_export(path: &Path) -> io::Result<ExportFile> {
    let text = std::fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("archivo no valido: {e}"),
        )
    })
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
            layer: Some(Button::Mute),
            profile: Some("A pie".into()),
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

    #[test]
    fn delete_goes_to_trash_and_restores() {
        let root = temp_root("trash");
        let mut lib = Library::load(root.clone()).unwrap();
        let gi = lib.create_game("Juego").unwrap();
        let mut s = Script::default();
        s.name = "Uno".into();
        lib.add_script(gi, s).unwrap();

        // Script: va a la papelera y vuelve.
        let t = lib.delete_script(gi, 0).unwrap();
        assert!(!root.join("Juego").join("Uno.json").exists());
        assert!(lib.games[gi].scripts.is_empty());
        let (game, file) = lib.restore(&t).unwrap();
        assert_eq!((game.as_str(), file.as_deref()), ("Juego", Some("Uno")));
        assert!(root.join("Juego").join("Uno.json").exists());

        // Juego entero: la papelera no aparece como juego.
        let gi = lib.games.iter().position(|g| g.name == "Juego").unwrap();
        let t = lib.delete_game(gi).unwrap();
        lib.reload().unwrap();
        assert!(lib
            .games
            .iter()
            .all(|g| g.name != "Juego" && !g.name.starts_with('.')));
        // Si mientras tanto se creo otro con el mismo nombre, vuelve como "Juego (2)".
        lib.create_game("Juego").unwrap();
        let (game, _) = lib.restore(&t).unwrap();
        assert_eq!(game, "Juego (2)");
        let g = lib.games.iter().find(|g| g.name == "Juego (2)").unwrap();
        assert_eq!(g.scripts.len(), 1);
        // La papelera queda vacia.
        assert_eq!(std::fs::read_dir(root.join(TRASH_DIR)).unwrap().count(), 0);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_trash_is_purged() {
        let root = temp_root("purge");
        std::fs::create_dir_all(root.join(TRASH_DIR).join("1000")).unwrap();
        let fresh = unix_millis().to_string();
        std::fs::create_dir_all(root.join(TRASH_DIR).join(&fresh)).unwrap();
        Library::load(root.clone()).unwrap();
        assert!(!root.join(TRASH_DIR).join("1000").exists());
        assert!(root.join(TRASH_DIR).join(&fresh).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_import_never_overwrites() {
        let root = temp_root("export");
        let mut lib = Library::load(root.clone()).unwrap();
        let gi = lib.create_game("GTA 6").unwrap();
        lib.games[gi].config.exe = "GTA6.exe".into();
        lib.games[gi].config.profiles = vec!["A pie".into()];
        lib.save_game_config(gi).unwrap();
        let mut s = Script {
            name: "Correr".into(),
            ..Default::default()
        };
        s.profile = Some("A pie".into());
        lib.add_script(gi, s).unwrap();

        let path = root.join(format!("gta.{EXPORT_EXT}"));
        write_export(&path, &lib.export_game(gi)).unwrap();
        let file = read_export(&path).unwrap();
        assert_eq!(file.game.as_ref().unwrap().name, "GTA 6");

        // Como juego nuevo: "GTA 6 (2)" con su configuracion; el original queda igual.
        let g2 = lib.import_game(file.clone()).unwrap();
        assert_eq!(lib.games[g2].name, "GTA 6 (2)");
        assert_eq!(lib.games[g2].config.exe, "GTA6.exe");
        assert_eq!(lib.games[g2].scripts.len(), 1);
        let orig = lib.games.iter().position(|g| g.name == "GTA 6").unwrap();
        assert_eq!(lib.games[orig].scripts.len(), 1);

        // Dentro del mismo juego: el script repetido pasa a "Correr (2)".
        lib.import_scripts(orig, file.scripts.clone()).unwrap();
        let names: Vec<&str> = lib.games[orig]
            .scripts
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert!(names.contains(&"Correr") && names.contains(&"Correr (2)"));

        // Todo quedo guardado en disco.
        let again = Library::load(root.clone()).unwrap();
        let o = again.games.iter().find(|g| g.name == "GTA 6").unwrap();
        assert_eq!(o.scripts.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unique_names() {
        assert_eq!(unique_name("A", &[]), "A");
        assert_eq!(unique_name("A", &["A"]), "A (2)");
        assert_eq!(unique_name("A", &["A", "A (2)"]), "A (3)");
    }

    #[test]
    fn trash_lists_and_restores_old_deletes() {
        let root = temp_root("trashlist");
        let mut lib = Library::load(root.clone()).unwrap();
        let gi = lib.create_game("GTA 6").unwrap();
        for n in ["Uno", "Dos"] {
            let s = Script {
                name: n.into(),
                ..Default::default()
            };
            lib.add_script(gi, s).unwrap();
        }
        let other = lib.create_game("Otro").unwrap();
        let s = Script {
            name: "Suelto".into(),
            ..Default::default()
        };
        lib.add_script(other, s).unwrap();
        let other = lib.games.iter().position(|g| g.name == "Otro").unwrap();
        lib.delete_script(other, 0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let gi = lib.games.iter().position(|g| g.name == "GTA 6").unwrap();
        lib.delete_game(gi).unwrap();

        // Mucho despues (sin el Deshacer de un minuto) siguen en la lista.
        let trash = lib.list_trash();
        assert_eq!(trash.len(), 2);
        assert!(matches!(&trash[0].item, Trashed::Game { name, .. } if name == "GTA 6"));
        assert_eq!(trash[0].scripts, 2);
        assert!(
            matches!(&trash[1].item, Trashed::Script { game, name, .. } if game == "Otro" && name == "Suelto")
        );

        lib.restore(&trash[0].item).unwrap();
        lib.restore(&trash[1].item).unwrap();
        assert!(lib.list_trash().is_empty());
        let g = lib.games.iter().find(|g| g.name == "GTA 6").unwrap();
        assert_eq!(g.scripts.len(), 2);
        let o = lib.games.iter().find(|g| g.name == "Otro").unwrap();
        assert_eq!(o.scripts[0].name, "Suelto");
        let _ = std::fs::remove_dir_all(&root);
    }
}
