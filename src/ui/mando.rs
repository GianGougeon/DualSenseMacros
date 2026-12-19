//! Dibujo vectorial del DualSense con zonas clicables.

use eframe::egui;
use crate::pad::{Button, Dir8, PadState, Stick};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2,
};

/// Tamano del espacio de diseno (se escala al ancho disponible).
const W: f32 = 1000.0;
const H: f32 = 640.0;

const BODY: Color32 = Color32::from_rgb(176, 180, 188);
const BODY_DARK: Color32 = Color32::from_rgb(104, 108, 116);
const TOUCHPAD: Color32 = Color32::from_rgb(196, 200, 207);
const KEY: Color32 = Color32::from_rgb(58, 60, 66);
const KEY_HOVER: Color32 = Color32::from_rgb(88, 92, 100);
const SELECTED: Color32 = Color32::from_rgb(0, 122, 255);
const PRESSED: Color32 = Color32::from_rgb(255, 190, 0);
const OUTLINE: Color32 = Color32::from_rgb(40, 42, 46);

struct View {
    origin: Pos2,
    scale: f32,
}

impl View {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }
    fn s(&self, v: f32) -> f32 {
        v * self.scale
    }
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.p(x0, y0), self.p(x1, y1))
    }
}

/// Forma de cada zona clicable.
enum Zone {
    Rect(f32, f32, f32, f32, f32), // x0, y0, x1, y1, radio de esquina
    Circle(f32, f32, f32),         // x, y, radio
}

fn zones() -> Vec<(Button, Zone)> {
    use Button::*;
    vec![
        (L2, Zone::Rect(175.0, 8.0, 305.0, 46.0, 14.0)),
        (R2, Zone::Rect(695.0, 8.0, 825.0, 46.0, 14.0)),
        (L1, Zone::Rect(165.0, 50.0, 315.0, 76.0, 10.0)),
        (R1, Zone::Rect(685.0, 50.0, 835.0, 76.0, 10.0)),
        (Touchpad, Zone::Rect(335.0, 70.0, 665.0, 255.0, 22.0)),
        (Create, Zone::Rect(296.0, 92.0, 318.0, 138.0, 10.0)),
        (Options, Zone::Rect(682.0, 92.0, 704.0, 138.0, 10.0)),
        (Up, Zone::Rect(208.0, 142.0, 252.0, 190.0, 8.0)),
        (Down, Zone::Rect(208.0, 234.0, 252.0, 282.0, 8.0)),
        (Left, Zone::Rect(158.0, 190.0, 208.0, 234.0, 8.0)),
        (Right, Zone::Rect(252.0, 190.0, 302.0, 234.0, 8.0)),
        (Triangle, Zone::Circle(770.0, 152.0, 28.0)),
        (Circle, Zone::Circle(828.0, 212.0, 28.0)),
        (Cross, Zone::Circle(770.0, 272.0, 28.0)),
        (Square, Zone::Circle(712.0, 212.0, 28.0)),
        (L3, Zone::Circle(380.0, 372.0, 58.0)),
        (R3, Zone::Circle(620.0, 372.0, 58.0)),
        (Ps, Zone::Circle(500.0, 360.0, 22.0)),
        (Mute, Zone::Rect(478.0, 400.0, 522.0, 416.0, 8.0)),
    ]
}

fn zone_rect(v: &View, z: &Zone) -> Rect {
    match *z {
        Zone::Rect(x0, y0, x1, y1, _) => v.rect(x0, y0, x1, y1),
        Zone::Circle(x, y, r) => Rect::from_center_size(v.p(x, y), Vec2::splat(v.s(r * 2.0))),
    }
}

fn zone_contains(v: &View, z: &Zone, pos: Pos2) -> bool {
    match *z {
        Zone::Rect(..) => zone_rect(v, z).contains(pos),
        Zone::Circle(x, y, r) => v.p(x, y).distance(pos) <= v.s(r),
    }
}

/// Capsula (para las empunaduras): dos circulos unidos.
fn capsule(painter: &Painter, a: Pos2, b: Pos2, r: f32, color: Color32) {
    painter.circle_filled(a, r, color);
    painter.circle_filled(b, r, color);
    let d = (b - a).normalized();
    let n = vec2(-d.y, d.x) * r;
    painter.add(Shape::convex_polygon(
        vec![a + n, b + n, b - n, a - n],
        color,
        Stroke::NONE,
    ));
}

fn draw_body(painter: &Painter, v: &View) {
    // Empunaduras.
    capsule(painter, v.p(250.0, 260.0), v.p(185.0, 535.0), v.s(105.0), BODY);
    capsule(painter, v.p(750.0, 260.0), v.p(815.0, 535.0), v.s(105.0), BODY);
    // Cuerpo central.
    painter.rect_filled(v.rect(130.0, 60.0, 870.0, 420.0), CornerRadius::same(v.s(90.0) as u8), BODY);
    // Zona oscura inferior entre las empunaduras.
    painter.rect_filled(v.rect(300.0, 290.0, 700.0, 470.0), CornerRadius::same(v.s(80.0) as u8), BODY_DARK);
    // Rejilla del parlante.
    for i in 0..5 {
        for j in 0..2 {
            painter.circle_filled(v.p(476.0 + i as f32 * 12.0, 300.0 + j as f32 * 12.0), v.s(3.5), OUTLINE);
        }
    }
}

fn symbol(painter: &Painter, v: &View, b: Button, center: Pos2) {
    let r = v.s(12.0);
    let w = v.s(3.5);
    match b {
        Button::Triangle => {
            let c = Color32::from_rgb(64, 214, 160);
            let pts = [
                center + vec2(0.0, -r),
                center + vec2(r * 0.95, r * 0.7),
                center + vec2(-r * 0.95, r * 0.7),
            ];
            painter.add(Shape::closed_line(pts.to_vec(), Stroke::new(w, c)));
        }
        Button::Circle => {
            painter.circle_stroke(center, r, Stroke::new(w, Color32::from_rgb(255, 102, 102)));
        }
        Button::Cross => {
            let c = Color32::from_rgb(124, 178, 232);
            painter.line_segment([center + vec2(-r, -r), center + vec2(r, r)], Stroke::new(w, c));
            painter.line_segment([center + vec2(-r, r), center + vec2(r, -r)], Stroke::new(w, c));
        }
        Button::Square => {
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::splat(r * 1.7)),
                CornerRadius::ZERO,
                Stroke::new(w, Color32::from_rgb(232, 128, 192)),
                StrokeKind::Middle,
            );
        }
        _ => {}
    }
}

fn label_for(b: Button) -> &'static str {
    match b {
        Button::L1 => "L1",
        Button::R1 => "R1",
        Button::L2 => "L2",
        Button::R2 => "R2",
        Button::Ps => "PS",
        _ => "",
    }
}

/// Dibuja el mando. Botones en `selected` se pintan en azul y los presionados
/// en vivo en amarillo. Devuelve el boton clicado, si hubo.
pub fn draw_pad(ui: &mut Ui, pad: &PadState, selected: &[Button], max_width: f32) -> Option<Button> {
    let width = max_width.clamp(260.0, 620.0);
    let size = vec2(width, width * H / W);
    let (resp, painter) = ui.allocate_painter(size, Sense::click());
    let v = View {
        origin: resp.rect.min,
        scale: width / W,
    };
    draw_body(&painter, &v);

    let hover_pos = resp.hover_pos();
    let mut hovered: Option<Button> = None;
    let zones = zones();
    for (b, z) in &zones {
        let is_hover = hover_pos.is_some_and(|p| zone_contains(&v, z, p));
        if is_hover {
            hovered = Some(*b);
        }
        let is_sel = selected.contains(b);
        let is_down = pad.buttons.has(*b);
        let base = match b {
            Button::Touchpad => TOUCHPAD,
            _ => KEY,
        };
        let fill = if is_down {
            PRESSED
        } else if is_sel {
            SELECTED
        } else if is_hover {
            if *b == Button::Touchpad {
                Color32::from_rgb(214, 218, 224)
            } else {
                KEY_HOVER
            }
        } else {
            base
        };
        let stroke = if is_sel {
            Stroke::new(v.s(5.0).max(2.0), SELECTED)
        } else {
            Stroke::new(1.0, OUTLINE)
        };
        match *z {
            Zone::Rect(_, _, _, _, cr) => {
                let r = zone_rect(&v, z);
                painter.rect(r, CornerRadius::same(v.s(cr) as u8), fill, stroke, StrokeKind::Outside);
            }
            Zone::Circle(x, y, r) => {
                let c = v.p(x, y);
                if matches!(b, Button::L3 | Button::R3) {
                    // Aro del stick y capuchon desplazado segun la posicion real.
                    painter.circle(c, v.s(r), BODY_DARK, stroke);
                    let stick = if *b == Button::L3 { Stick::Left } else { Stick::Right };
                    let (sx, sy) = pad.stick(stick);
                    let cap = c + vec2(sx, -sy) * v.s(16.0);
                    painter.circle(cap, v.s(r * 0.72), fill, Stroke::new(1.0, OUTLINE));
                    painter.circle_stroke(cap, v.s(r * 0.5), Stroke::new(1.0, Color32::from_gray(90)));
                } else {
                    painter.circle(c, v.s(r), fill, stroke);
                    symbol(&painter, &v, *b, c);
                }
            }
        }
        if let Some(dir) = match b {
            Button::Up => Some(vec2(0.0, -1.0)),
            Button::Down => Some(vec2(0.0, 1.0)),
            Button::Left => Some(vec2(-1.0, 0.0)),
            Button::Right => Some(vec2(1.0, 0.0)),
            _ => None,
        } {
            // Flecha de la cruceta.
            let c = zone_rect(&v, z).center();
            let r = v.s(11.0);
            let side = vec2(-dir.y, dir.x);
            painter.add(Shape::convex_polygon(
                vec![c + dir * r, c - dir * r * 0.6 + side * r, c - dir * r * 0.6 - side * r],
                Color32::from_gray(235),
                Stroke::NONE,
            ));
        }
        let text = label_for(*b);
        if !text.is_empty() {
            let color = if *b == Button::Ps { Color32::from_gray(220) } else { Color32::from_gray(235) };
            painter.text(
                zone_rect(&v, z).center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(v.s(26.0).max(9.0)),
                color,
            );
        }
    }

    // Barras de gatillo analogico sobre L2/R2.
    for (val, x0) in [(pad.l2, 175.0), (pad.r2, 695.0)] {
        if val > 0 {
            let w = 130.0 * val as f32 / 255.0;
            painter.rect_filled(v.rect(x0, 2.0, x0 + w, 7.0), CornerRadius::ZERO, PRESSED);
        }
    }

    let resp = match hovered {
        Some(b) => resp.on_hover_text(b.label()),
        None => resp,
    };
    if resp.clicked() {
        hovered
    } else {
        None
    }
}

/// Selector de direccion de stick: 8 puntos alrededor de un circulo con la posicion actual.
pub fn dir_picker(ui: &mut Ui, pad: &PadState, stick: Stick, selected: Dir8, min_mag: f32) -> Option<Dir8> {
    let size = 150.0;
    let (resp, painter) = ui.allocate_painter(Vec2::splat(size), Sense::click());
    let c = resp.rect.center();
    let radius = size * 0.38;
    painter.circle(c, radius, Color32::from_gray(50), Stroke::new(1.0, OUTLINE));
    painter.circle_stroke(c, radius * min_mag, Stroke::new(1.0, Color32::from_gray(110)));
    let mut clicked = None;
    for d in Dir8::ALL {
        let a = d.angle();
        let p = c + vec2(a.cos(), -a.sin()) * radius;
        let hover = resp.hover_pos().is_some_and(|h| h.distance(p) < 14.0);
        let fill = if d == selected {
            SELECTED
        } else if hover {
            KEY_HOVER
        } else {
            KEY
        };
        painter.circle(p, 10.0, fill, Stroke::new(1.0, OUTLINE));
        if hover && resp.clicked() {
            clicked = Some(d);
        }
    }
    let (sx, sy) = pad.stick(stick);
    let live = c + vec2(sx, -sy) * radius;
    let col = if pad.stick_dir(stick, min_mag) == Some(selected) { PRESSED } else { Color32::WHITE };
    painter.circle_filled(live, 6.0, col);
    clicked
}

/// Barra de gatillo con el umbral marcado.
pub fn trigger_bar(ui: &mut Ui, value: u8, threshold: u8) {
    let (resp, painter) = ui.allocate_painter(vec2(220.0, 16.0), Sense::hover());
    let r = resp.rect;
    painter.rect_filled(r, CornerRadius::same(3), Color32::from_gray(50));
    let fill = Rect::from_min_size(r.min, vec2(r.width() * value as f32 / 255.0, r.height()));
    let color = if value >= threshold { PRESSED } else { Color32::from_gray(150) };
    painter.rect_filled(fill, CornerRadius::same(3), color);
    let x = r.left() + r.width() * threshold as f32 / 255.0;
    painter.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(2.0, SELECTED));
}
