//! Lectura continua del DualSense por HID (USB y Bluetooth).

use crate::pad::{Button, Buttons, PadState, TriggerEffect};

pub const SONY_VID: u16 = 0x054C;
pub const DUALSENSE_PID: u16 = 0x0CE6;
pub const DUALSENSE_EDGE_PID: u16 = 0x0DF2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Disconnected,
    Usb,
    Bluetooth,
}

impl Connection {
    pub fn label(self) -> &'static str {
        match self {
            Connection::Disconnected => "Desconectado",
            Connection::Usb => "USB",
            Connection::Bluetooth => "Bluetooth",
        }
    }
}

// ---------------------------------------------------------------------------
// Salida al mando: barra de luz, LED de mute y vibracion.
// Formato tomado del driver hid-playstation de Linux.
// ---------------------------------------------------------------------------

/// Lo que se quiere mostrar en el mando. `None` = no tocar ese elemento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OutputState {
    pub light: Option<[u8; 3]>,
    /// 0 apagado, 1 encendido, 2 parpadeo.
    pub mute_led: Option<u8>,
    /// (motor derecho/agudo, motor izquierdo/grave).
    pub rumble: Option<(u8, u8)>,
    /// Efectos de los gatillos adaptativos (L2, R2).
    pub triggers: Option<[TriggerEffect; 2]>,
}

impl OutputState {
    pub fn is_empty(&self) -> bool {
        self.light.is_none()
            && self.mute_led.is_none()
            && self.rumble.is_none()
            && self.triggers.is_none()
    }
}

const USB_OUTPUT_LEN: usize = 48;
const BT_OUTPUT_LEN: usize = 78;

/// CRC32 (el mismo de zlib), que el mando exige en los reportes por Bluetooth.
pub fn crc32(seed: u32, data: &[u8]) -> u32 {
    let mut crc = !seed;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Llena el bloque comun de 47 bytes del reporte de salida.
fn fill_common(c: &mut [u8], s: &OutputState) {
    if let Some((right, left)) = s.rumble {
        // Vibracion compatible (y la v2 de los firmwares nuevos).
        c[0] |= 0x01 | 0x02;
        c[38] |= 0x04;
        c[2] = right;
        c[3] = left;
    }
    if let Some(m) = s.mute_led {
        c[1] |= 0x01;
        c[8] = m;
    }
    if let Some([r, g, b]) = s.light {
        c[1] |= 0x04;
        c[44] = r;
        c[45] = g;
        c[46] = b;
    }
    if let Some([l2, r2]) = s.triggers {
        c[0] |= 0x04 | 0x08;
        c[10..21].copy_from_slice(&r2);
        c[21..32].copy_from_slice(&l2);
    }
}

/// Arma el reporte de salida para la conexion dada. `len` es el largo que pide Windows.
pub fn build_output(conn: Connection, seq: u8, s: &OutputState, len: usize) -> Vec<u8> {
    match conn {
        Connection::Bluetooth => {
            let mut r = vec![0u8; len.max(BT_OUTPUT_LEN)];
            r[0] = 0x31;
            r[1] = (seq & 0x0F) << 4;
            r[2] = 0x10;
            fill_common(&mut r[3..50], s);
            let crc = crc32(crc32(0, &[0xA2]), &r[..BT_OUTPUT_LEN - 4]);
            r[BT_OUTPUT_LEN - 4..BT_OUTPUT_LEN].copy_from_slice(&crc.to_le_bytes());
            r
        }
        _ => {
            let mut r = vec![0u8; len.max(USB_OUTPUT_LEN)];
            r[0] = 0x02;
            fill_common(&mut r[1..48], s);
            r
        }
    }
}

/// Decodifica los tres bytes de botones del reporte completo/basico.
fn decode_buttons(b0: u8, b1: u8, b2: u8) -> Buttons {
    let mut b = Buttons::default();
    let hat = b0 & 0x0F;
    b.set(Button::Up, matches!(hat, 0 | 1 | 7));
    b.set(Button::Right, matches!(hat, 1..=3));
    b.set(Button::Down, matches!(hat, 3..=5));
    b.set(Button::Left, matches!(hat, 5..=7));
    b.set(Button::Square, b0 & 0x10 != 0);
    b.set(Button::Cross, b0 & 0x20 != 0);
    b.set(Button::Circle, b0 & 0x40 != 0);
    b.set(Button::Triangle, b0 & 0x80 != 0);
    b.set(Button::L1, b1 & 0x01 != 0);
    b.set(Button::R1, b1 & 0x02 != 0);
    b.set(Button::L2, b1 & 0x04 != 0);
    b.set(Button::R2, b1 & 0x08 != 0);
    b.set(Button::Create, b1 & 0x10 != 0);
    b.set(Button::Options, b1 & 0x20 != 0);
    b.set(Button::L3, b1 & 0x40 != 0);
    b.set(Button::R3, b1 & 0x80 != 0);
    b.set(Button::Ps, b2 & 0x01 != 0);
    b.set(Button::Touchpad, b2 & 0x02 != 0);
    b.set(Button::Mute, b2 & 0x04 != 0);
    b
}

/// Reporte completo: el bloque comun empieza en `o` (1 por USB, 2 por BT 0x31).
fn parse_full(buf: &[u8], o: usize) -> Option<PadState> {
    if buf.len() < o + 10 {
        return None;
    }
    let battery = buf.get(o + 52).map(|st| ((st & 0x0F).min(10)) * 10);
    let touch_at = |p: usize| -> Option<(u16, u16)> {
        let t = buf.get(p..p + 4)?;
        if t[0] & 0x80 != 0 {
            return None; // sin dedo
        }
        let x = t[1] as u16 | ((t[2] as u16 & 0x0F) << 8);
        let y = (t[2] as u16 >> 4) | ((t[3] as u16) << 4);
        Some((x, y))
    };
    Some(PadState {
        lx: buf[o],
        ly: buf[o + 1],
        rx: buf[o + 2],
        ry: buf[o + 3],
        l2: buf[o + 4],
        r2: buf[o + 5],
        buttons: decode_buttons(buf[o + 7], buf[o + 8], buf[o + 9]),
        battery,
        touch: [touch_at(o + 32), touch_at(o + 36)],
        gyro: read_i16x3(buf, o + 15),
        accel: read_i16x3(buf, o + 21),
    })
}

/// Reporte basico 0x01 por Bluetooth (antes de pasar a modo completo).
fn parse_bt_basic(buf: &[u8]) -> Option<PadState> {
    if buf.len() < 10 {
        return None;
    }
    Some(PadState {
        lx: buf[1],
        ly: buf[2],
        rx: buf[3],
        ry: buf[4],
        buttons: decode_buttons(buf[5], buf[6], buf[7]),
        l2: buf[8],
        r2: buf[9],
        battery: None,
        touch: [None; 2],
        gyro: [0; 3],
        accel: [0; 3],
    })
}

/// Tres enteros de 16 bits little endian seguidos (0 si el reporte es corto).
fn read_i16x3(buf: &[u8], p: usize) -> [i16; 3] {
    let at = |i: usize| {
        buf.get(p + i * 2..p + i * 2 + 2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .unwrap_or(0)
    };
    [at(0), at(1), at(2)]
}

/// Calibracion de fabrica del giroscopio y el acelerometro (reporte de caracteristica 0x05).
/// Por eje guarda (centro, escala); sin calibracion deja los valores como vienen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuCalib {
    pub gyro: [(f32, f32); 3],
    pub accel: [(f32, f32); 3],
}

impl Default for ImuCalib {
    fn default() -> Self {
        Self {
            gyro: [(0.0, 1.0); 3],
            accel: [(0.0, 1.0); 3],
        }
    }
}

impl ImuCalib {
    /// Lee el reporte 0x05 (41 bytes, con el ID). Los ejes con datos raros quedan sin corregir.
    /// El resultado queda en las mismas unidades que el resto de la app
    /// (`GYRO_PER_DPS` por grado/s y `ACCEL_PER_G` por g).
    pub fn parse(buf: &[u8]) -> Option<Self> {
        if buf.len() < 35 || buf[0] != 0x05 {
            return None;
        }
        let v = |o: usize| i16::from_le_bytes([buf[o], buf[o + 1]]) as f32;
        // Escalas fuera de este rango son datos rotos: mejor no tocar ese eje.
        let sane = |s: f32| (0.5..=2.0).contains(&s);
        let speed_2x = v(19) + v(21);
        let mut c = Self::default();
        // Cabeceo, guinada y giro: centro, giro positivo y giro negativo de referencia.
        for (i, (bias, plus, minus)) in [(1, 7, 9), (3, 11, 13), (5, 15, 17)]
            .into_iter()
            .enumerate()
        {
            let span = (v(plus) - v(bias)).abs() + (v(minus) - v(bias)).abs();
            if span > 0.0 {
                // Como el driver de Linux: sin restar el centro de fabrica (lo corrige el motor
                // cuando el mando esta quieto), solo se ajusta la sensibilidad.
                let scale = speed_2x * crate::pad::GYRO_PER_DPS / span;
                if sane(scale) {
                    c.gyro[i] = (0.0, scale);
                }
            }
        }
        for (i, (plus, minus)) in [(23, 25), (27, 29), (31, 33)].into_iter().enumerate() {
            let range_2g = v(plus) - v(minus);
            if range_2g > 0.0 {
                let scale = 2.0 * crate::pad::ACCEL_PER_G / range_2g;
                if sane(scale) {
                    c.accel[i] = (v(plus) - range_2g / 2.0, scale);
                }
            }
        }
        Some(c)
    }

    /// Corrige el giroscopio y el acelerometro del estado.
    pub fn apply(&self, s: &mut PadState) {
        let fix = |raw: i16, (bias, scale): (f32, f32)| {
            ((raw as f32 - bias) * scale)
                .round()
                .clamp(i16::MIN as f32, i16::MAX as f32) as i16
        };
        for i in 0..3 {
            s.gyro[i] = fix(s.gyro[i], self.gyro[i]);
            s.accel[i] = fix(s.accel[i], self.accel[i]);
        }
    }
}

/// Interpreta un reporte de entrada crudo (incluye el byte de ID).
pub fn parse_report(buf: &[u8], conn: Connection) -> Option<PadState> {
    match (buf.first()?, conn) {
        (0x01, Connection::Usb) => parse_full(buf, 1),
        (0x01, Connection::Bluetooth) => parse_bt_basic(buf),
        (0x31, Connection::Bluetooth) => parse_full(buf, 2),
        _ => None,
    }
}

/// Lanza el hilo lector. `on_update` recibe cada estado nuevo (o `None` al desconectarse).
/// Lo que llega por `output` se escribe al mando entre lectura y lectura.
pub fn spawn<F>(mut on_update: F, output: std::sync::mpsc::Receiver<OutputState>)
where
    F: FnMut(Connection, Option<PadState>) + Send + 'static,
{
    std::thread::Builder::new()
        .name("hid".into())
        .spawn(move || {
            // Lo ultimo pedido sigue valiendo al reconectar el mando.
            let mut wanted = OutputState::default();
            loop {
                match win::open_dualsense() {
                    Some(dev) => {
                        let conn = dev.conn;
                        let mut buf = vec![0u8; dev.input_len.max(64)];
                        let mut written: Option<OutputState> = None;
                        let mut seq = 0u8;
                        while let Some(n) = dev.read(&mut buf) {
                            if let Some(mut state) = parse_report(&buf[..n], conn) {
                                dev.calib.apply(&mut state);
                                on_update(conn, Some(state));
                            }
                            while let Ok(o) = output.try_recv() {
                                wanted = o;
                            }
                            if written != Some(wanted) && !(written.is_none() && wanted.is_empty())
                            {
                                let report = build_output(conn, seq, &wanted, dev.output_len);
                                seq = seq.wrapping_add(1);
                                dev.write(&report, conn);
                                written = Some(wanted);
                            }
                        }
                        on_update(Connection::Disconnected, None);
                    }
                    None => {
                        on_update(Connection::Disconnected, None);
                        std::thread::sleep(std::time::Duration::from_millis(1000));
                        while let Ok(o) = output.try_recv() {
                            wanted = o;
                        }
                    }
                }
            }
        })
        .expect("no se pudo crear el hilo HID");
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Storage::FileSystem::*;

    pub struct Device {
        handle: HANDLE,
        pub conn: Connection,
        pub input_len: usize,
        pub output_len: usize,
        /// Calibracion de fabrica del giroscopio (la de identidad si no se pudo leer).
        pub calib: ImuCalib,
    }

    impl Device {
        /// Escribe un reporte de salida. Si WriteFile no lo acepta, prueba con HidD_SetOutputReport.
        pub fn write(&self, report: &[u8], conn: Connection) -> bool {
            let mut written = 0u32;
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    report.as_ptr(),
                    report.len() as u32,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 {
                return true;
            }
            let exact = match conn {
                Connection::Bluetooth => BT_OUTPUT_LEN,
                _ => USB_OUTPUT_LEN,
            }
            .min(report.len());
            unsafe { HidD_SetOutputReport(self.handle, report.as_ptr() as *const _, exact as u32) }
        }

        pub fn read(&self, buf: &mut [u8]) -> Option<usize> {
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut read,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || read == 0 {
                None
            } else {
                Some(read as usize)
            }
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.handle) };
        }
    }

    fn device_paths() -> Vec<Vec<u16>> {
        let mut out = Vec::new();
        unsafe {
            let mut guid: GUID = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let set = SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if set == -1 {
                return out;
            }
            let mut idx = 0;
            loop {
                let mut data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
                data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
                if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, idx, &mut data) == 0 {
                    break;
                }
                idx += 1;
                let mut size = 0u32;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &data,
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                    std::ptr::null_mut(),
                );
                if size == 0 {
                    continue;
                }
                // Buffer alineado a 4 bytes para la estructura de detalle.
                let mut raw = vec![0u32; (size as usize).div_ceil(4)];
                let detail = raw.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &data,
                    detail,
                    size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0
                {
                    continue;
                }
                let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
                let mut len = 0;
                while *path_ptr.add(len) != 0 {
                    len += 1;
                }
                let mut path = std::slice::from_raw_parts(path_ptr, len).to_vec();
                path.push(0);
                out.push(path);
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        out
    }

    unsafe fn open_path(path: &[u16]) -> HANDLE {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            share,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if h != INVALID_HANDLE_VALUE {
            return h;
        }
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            share,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    }

    pub fn open_dualsense() -> Option<Device> {
        for path in device_paths() {
            unsafe {
                let h = open_path(&path);
                if h == INVALID_HANDLE_VALUE {
                    continue;
                }
                let mut attr: HIDD_ATTRIBUTES = std::mem::zeroed();
                attr.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
                let is_ds = HidD_GetAttributes(h, &mut attr)
                    && attr.VendorID == SONY_VID
                    && (attr.ProductID == DUALSENSE_PID || attr.ProductID == DUALSENSE_EDGE_PID);
                if !is_ds {
                    CloseHandle(h);
                    continue;
                }
                let mut pre: PHIDP_PREPARSED_DATA = 0;
                let mut caps = HIDP_CAPS::default();
                if !HidD_GetPreparsedData(h, &mut pre) {
                    CloseHandle(h);
                    continue;
                }
                let ok = HidP_GetCaps(pre, &mut caps) == HIDP_STATUS_SUCCESS;
                HidD_FreePreparsedData(pre);
                // Solo la coleccion de gamepad (pagina 0x01, uso 0x05).
                if !ok || caps.UsagePage != 0x01 || caps.Usage != 0x05 {
                    CloseHandle(h);
                    continue;
                }
                let input_len = caps.InputReportByteLength as usize;
                let output_len = caps.OutputReportByteLength as usize;
                let conn = if input_len > 64 {
                    Connection::Bluetooth
                } else {
                    Connection::Usb
                };
                // Calibracion de fabrica (feature 0x05). Por Bluetooth, leerla ademas pasa el
                // mando al reporte completo 0x31.
                let mut feat = [0u8; 41];
                feat[0] = 0x05;
                let got = HidD_GetFeature(h, feat.as_mut_ptr() as *mut _, feat.len() as u32);
                let calib = if got { ImuCalib::parse(&feat) } else { None };
                return Some(Device {
                    handle: h,
                    conn,
                    input_len,
                    output_len,
                    calib: calib.unwrap_or_default(),
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calib_report() -> [u8; 41] {
        let mut r = [0u8; 41];
        r[0] = 0x05;
        let mut put = |o: usize, v: i16| r[o..o + 2].copy_from_slice(&v.to_le_bytes());
        // Los tres ejes del giroscopio: +-8192 de referencia a 540 grados/s.
        for (bias, plus, minus) in [(1, 7, 9), (3, 11, 13), (5, 15, 17)] {
            put(bias, 0);
            put(plus, 8192);
            put(minus, -8192);
        }
        put(19, 540);
        put(21, 540);
        // Acelerometro X corrido 100 unidades; Y y Z sin datos.
        put(23, 8292);
        put(25, -8092);
        r
    }

    #[test]
    fn factory_calibration_scales_gyro_and_centers_accel() {
        let c = ImuCalib::parse(&calib_report()).unwrap();
        let mut s = PadState {
            gyro: [1000, -1000, 0],
            accel: [100, 50, -8192],
            ..Default::default()
        };
        c.apply(&mut s);
        // 1080 grados/s de recorrido sobre 16384 unidades: escala 1,08.
        assert_eq!(s.gyro, [1080, -1080, 0]);
        // X se centra; Y y Z (sin datos) quedan igual.
        assert_eq!(s.accel, [0, 50, -8192]);
    }

    #[test]
    fn bad_calibration_leaves_values_alone() {
        assert_eq!(ImuCalib::parse(&[0x01; 41]), None);
        assert_eq!(ImuCalib::parse(&[0x05; 10]), None);
        // Todo en cero: ningun eje tiene datos utiles.
        let mut zeros = [0u8; 41];
        zeros[0] = 0x05;
        assert_eq!(ImuCalib::parse(&zeros), Some(ImuCalib::default()));
        // Escala absurda (x10): se descarta ese eje.
        let mut r = calib_report();
        r[19..21].copy_from_slice(&5400i16.to_le_bytes());
        r[21..23].copy_from_slice(&5400i16.to_le_bytes());
        assert_eq!(ImuCalib::parse(&r).unwrap().gyro, [(0.0, 1.0); 3]);
        let mut s = PadState {
            gyro: [123, -45, 6],
            ..Default::default()
        };
        ImuCalib::default().apply(&mut s);
        assert_eq!(s.gyro, [123, -45, 6]);
    }

    fn usb_report() -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1] = 128;
        r[2] = 0; // LY arriba
        r[3] = 255;
        r[4] = 128;
        r[5] = 10; // L2
        r[6] = 200; // R2
        r[8] = 0x08 | 0x20; // cruceta sin pulsar + Cruz
        r[9] = 0x01 | 0x08; // L1 + R2
        r[10] = 0x01; // PS
        r[53] = 0x07; // bateria 70%
        r[33] = 0x80; // dedo 1: sin toque
                      // Dedo 2 en x=1500 (0x5DC), y=600 (0x258)
        r[37] = 0x01;
        r[38] = 0xDC;
        r[39] = 0x85;
        r[40] = 0x25;
        // Giroscopio (1, -2, 300) y acelerometro (0, 8192, -5) en el bloque comun.
        r[16..22].copy_from_slice(&[0x01, 0x00, 0xFE, 0xFF, 0x2C, 0x01]);
        r[22..28].copy_from_slice(&[0x00, 0x00, 0x00, 0x20, 0xFB, 0xFF]);
        r
    }

    #[test]
    fn parses_usb_full_report() {
        let s = parse_report(&usb_report(), Connection::Usb).unwrap();
        assert_eq!(
            (s.lx, s.ly, s.rx, s.ry, s.l2, s.r2),
            (128, 0, 255, 128, 10, 200)
        );
        let pressed: Vec<_> = s.buttons.iter().collect();
        assert_eq!(
            pressed,
            vec![Button::Cross, Button::L1, Button::R2, Button::Ps]
        );
        assert_eq!(s.battery, Some(70));
        assert_eq!(s.touch, [None, Some((1500, 600))]);
        assert_eq!(s.gyro, [1, -2, 300]);
        assert_eq!(s.accel, [0, 8192, -5]);
    }

    #[test]
    fn parses_bt_full_report_with_offset() {
        let usb = usb_report();
        let mut bt = vec![0u8; 78];
        bt[0] = 0x31;
        bt[1] = 0x10;
        bt[2..65].copy_from_slice(&usb[1..64]);
        let s = parse_report(&bt, Connection::Bluetooth).unwrap();
        assert_eq!(s, parse_report(&usb, Connection::Usb).unwrap());
    }

    #[test]
    fn parses_bt_basic_report_and_dpad() {
        let mut r = vec![0u8; 78];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&[128, 128, 128, 128]);
        r[5] = 0x03 | 0x80; // abajo-derecha + Triangulo
        r[6] = 0x40; // L3
        r[8] = 255;
        let s = parse_report(&r, Connection::Bluetooth).unwrap();
        let pressed: Vec<_> = s.buttons.iter().collect();
        assert_eq!(
            pressed,
            vec![Button::Triangle, Button::L3, Button::Down, Button::Right]
        );
        assert_eq!(s.l2, 255);
    }

    #[test]
    fn crc32_matches_zlib() {
        assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
        // Encadenar es lo mismo que calcular todo junto.
        assert_eq!(crc32(crc32(0, b"1234"), b"56789"), 0xCBF4_3926);
    }

    #[test]
    fn builds_usb_output() {
        let s = OutputState {
            light: Some([10, 20, 30]),
            mute_led: Some(1),
            rumble: Some((200, 100)),
            triggers: None,
        };
        let r = build_output(Connection::Usb, 0, &s, 48);
        assert_eq!(r.len(), 48);
        assert_eq!(r[0], 0x02);
        assert_eq!(r[1], 0x03); // vibracion
        assert_eq!(r[2], 0x05); // mute + barra de luz
        assert_eq!((r[3], r[4]), (200, 100));
        assert_eq!(r[9], 1);
        assert_eq!(r[39], 0x04);
        assert_eq!(&r[45..48], &[10, 20, 30]);
        // Sin nada pedido no se marca ningun elemento.
        let empty = build_output(Connection::Usb, 0, &OutputState::default(), 48);
        assert!(empty[1..].iter().all(|b| *b == 0));
    }

    #[test]
    fn builds_bt_output_with_crc() {
        let s = OutputState {
            light: Some([255, 0, 0]),
            ..Default::default()
        };
        let r = build_output(Connection::Bluetooth, 3, &s, 78);
        assert_eq!(r.len(), 78);
        assert_eq!((r[0], r[1], r[2]), (0x31, 0x30, 0x10));
        assert_eq!(r[4], 0x04);
        assert_eq!(&r[47..50], &[255, 0, 0]);
        let mut with_seed = vec![0xA2];
        with_seed.extend_from_slice(&r[..74]);
        assert_eq!(
            u32::from_le_bytes([r[74], r[75], r[76], r[77]]),
            crc32(0, &with_seed)
        );
    }

    #[test]
    fn writes_trigger_effects() {
        let l2 = crate::pad::effect_weapon(4, 7, 8);
        let r2 = crate::pad::effect_feedback(1, 8);
        let s = OutputState {
            triggers: Some([l2, r2]),
            ..Default::default()
        };
        let u = build_output(Connection::Usb, 0, &s, 48);
        assert_eq!(u[1], 0x0C);
        assert_eq!(&u[11..22], &r2);
        assert_eq!(&u[22..33], &l2);
        let b = build_output(Connection::Bluetooth, 0, &s, 78);
        assert_eq!(b[3], 0x0C);
        assert_eq!(&b[13..24], &r2);
        assert_eq!(&b[24..35], &l2);
        let mut with_seed = vec![0xA2];
        with_seed.extend_from_slice(&b[..74]);
        assert_eq!(
            u32::from_le_bytes([b[74], b[75], b[76], b[77]]),
            crc32(0, &with_seed)
        );
    }

    #[test]
    fn rejects_unknown_reports() {
        assert!(parse_report(&[0x31, 0, 0], Connection::Usb).is_none());
        assert!(parse_report(&[], Connection::Usb).is_none());
    }
}
