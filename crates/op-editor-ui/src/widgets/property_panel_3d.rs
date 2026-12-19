//! The same cell list drives painting and hit testing. Avoid adding parallel
//! y-offset tables for the two hosts or editable-input layout walkers.
use super::property_panel_inputs::{paint_section_divider, PAD_X};
use super::{text_metrics, PaintCx, PropertyPanelAction};
use crate::{Color, Point2D, Rect, TextLayout, Theme};
use op_editor_core::{
    model3d::{Control3d as C, Model3d, Solid, SWATCHES},
    Locale,
};

pub const HEIGHT: f32 = 438.;
const H: f32 = 27.;
const KINDS: [(&str, &str, &str); 6] = [
    (
        "Box",
        "方块",
        "M12 2l9 5v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10",
    ),
    (
        "Ball",
        "球体",
        "M12 2a10 10 0 1 1 0 20 10 10 0 1 1 0-20M6 10q1-4 5-4",
    ),
    (
        "Cylinder",
        "圆柱",
        "M4 6a8 4 0 1 1 16 0 8 4 0 1 1-16 0M4 6v12a8 4 0 0 0 16 0V6",
    ),
    (
        "Cone",
        "圆锥",
        "M3 18L12 2l9 16M3 18a9 4 0 1 1 18 0 9 4 0 1 1-18 0",
    ),
    (
        "Ring",
        "圆环",
        "M12 4a10 8 0 1 1 0 16 10 8 0 1 1 0-16M12 9a4 3 0 1 1 0 6 4 3 0 1 1 0-6",
    ),
    (
        "Pill",
        "胶囊",
        "M4 12l8-8a5.66 5.66 0 0 1 8 8l-8 8a5.66 5.66 0 0 1-8-8zM8 8l8 8",
    ),
];

#[derive(Clone, Copy)]
enum Cell {
    Button(C),
    Name,
    OpenStage,
    Export,
    Heading(usize),
    Step(C, C),
}

fn walk(x: f32, y: f32, width: f32, mut visit: impl FnMut(Cell, Rect)) {
    let x = x + PAD_X;
    let w = width - 2. * PAD_X;
    let rect = |left, top, width, height| Rect::xywh(x + left, y + top, width, height);
    visit(Cell::OpenStage, rect(0., 365., (w - 4.) * 0.5, 29.));
    visit(
        Cell::Export,
        rect((w - 4.) * 0.5 + 4., 365., (w - 4.) * 0.5, 29.),
    );
    visit(Cell::Heading(0), rect(0., 0., w, 24.));
    visit(Cell::Button(C::Previous), rect(0., 25., 24., H));
    visit(Cell::Name, rect(25., 25., w - 138., H));
    for (i, control) in [C::Next, C::Add, C::Duplicate, C::Remove]
        .into_iter()
        .enumerate()
    {
        visit(
            Cell::Button(control),
            rect(w - 110. + 28. * i as f32, 25., 26., H),
        );
    }
    let third = (w - 8.) / 3.;
    for (i, kind) in Solid::ALL.into_iter().enumerate() {
        visit(
            Cell::Button(C::Kind(kind)),
            rect(
                (third + 4.) * (i % 3) as f32,
                60. + 31. * (i / 3) as f32,
                third,
                H,
            ),
        );
    }
    let sw = w / SWATCHES.len() as f32;
    for c in 0..SWATCHES.len() {
        visit(
            Cell::Button(C::Color(c)),
            rect(sw * c as f32, 122., sw, 27.),
        );
    }
    for row in 0..3 {
        let top = 150. + 51. * row as f32;
        visit(Cell::Heading(row + 1), rect(0., top, w, 21.));
        for axis in 0..3 {
            let step = |d| match row {
                0 => C::Move(axis, d),
                1 => C::Size(axis, d),
                _ => C::Rotate(axis, d),
            };
            visit(
                Cell::Step(step(-1), step(1)),
                rect((third + 4.) * axis as f32, top + 21., third, H),
            );
        }
    }
    let half = (w - 4.) / 2.;
    for (i, c) in [C::Orbit as fn(i8) -> C, C::Tilt, C::Zoom, C::Light]
        .into_iter()
        .enumerate()
    {
        visit(
            Cell::Step(c(-1), c(1)),
            rect(
                (half + 4.) * (i % 2) as f32,
                306. + 31. * (i / 2) as f32,
                half,
                H,
            ),
        );
    }
    visit(Cell::Button(C::Spin), rect(w - 123., 0., 63., 22.));
    visit(Cell::Button(C::Reset), rect(w - 56., 0., 56., 22.));
}

fn subdivide(r: Rect) -> [Rect; 3] {
    let b = (r.size.x * 0.26).clamp(14., 23.);
    let rect = |dx, w| Rect::xywh(r.origin.x + dx, r.origin.y, w, r.size.y);
    [
        rect(0., b),
        rect(b, r.size.x - 2. * b),
        rect(r.size.x - b, b),
    ]
}
pub fn push_actions(out: &mut Vec<(PropertyPanelAction, Rect)>, x: f32, y: f32, w: f32) -> f32 {
    walk(x, y, w, |cell, r| match cell {
        Cell::Export => out.push((PropertyPanelAction::ExportGlb, r)),
        Cell::OpenStage => out.push((PropertyPanelAction::OpenStage, r)),
        Cell::Button(c) => out.push((PropertyPanelAction::Model3d(c), r)),
        Cell::Step(minus, plus) => {
            let [a, _, b] = subdivide(r);
            out.push((PropertyPanelAction::Model3d(minus), a));
            out.push((PropertyPanelAction::Model3d(plus), b));
        }
        _ => {}
    });
    HEIGHT
}

fn text(cx: &mut PaintCx<'_>, r: Rect, s: &str, fg: Color, left: bool) {
    let size = 11.;
    let label = text_metrics::fit_chrome(cx.backend, s, (r.size.x - 1.).max(0.), size);
    let dx = if left {
        0.
    } else {
        (r.size.x - text_metrics::measure_chrome(cx.backend, &label, size)) * 0.5
    };
    let layout = TextLayout::single_run(&label, "system-ui", size, fg.to_jian(), Point2D::ZERO);
    cx.backend
        .draw_text(&layout, r.origin + Point2D::new(dx, r.size.y * 0.5 + 4.));
}

pub fn paint(
    cx: &mut PaintCx<'_>,
    theme: &Theme,
    m: &Model3d,
    locale: Locale,
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    let zh = matches!(locale, Locale::ZhCn | Locale::ZhTw);
    let p = &m.parts[m.active];
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let label = |en: &'static str, cn: &'static str| if zh { cn } else { en };
    let headings = [
        label("3D stage", "3D 舞台"),
        label("Position     X / Y / Z", "位置    X / Y / Z"),
        label("Size     W / H / D", "尺寸    宽 / 高 / 深"),
        label("Rotation     X / Y / Z", "旋转    X / Y / Z"),
    ];
    walk(x, y, w, |cell, r| match cell {
        Cell::OpenStage | Cell::Export => {
            let export = matches!(cell, Cell::Export);
            cx.backend
                .fill_round_rect(r, 6., if export { theme.primary } else { theme.muted });
            text(
                cx,
                r,
                if export {
                    label("Export GLB", "导出 GLB")
                } else {
                    label("3D stage", "进入舞台")
                },
                if export { theme.primary_foreground } else { fg },
                false,
            );
        }
        Cell::Heading(i) => text(cx, r, headings[i], if i == 0 { fg } else { muted }, true),
        Cell::Name => text(
            cx,
            r,
            &format!("{} / {}   {}", m.active + 1, m.parts.len(), p.id),
            fg,
            false,
        ),
        Cell::Step(c, _) => {
            cx.backend.fill_round_rect(r, 6., theme.muted);
            let [minus, value, plus] = subdivide(r);
            let s = match c {
                C::Move(i, _) => format!("{:.0}", p.at[i]),
                C::Size(i, _) => format!("{:.0}", p.size[i]),
                C::Rotate(i, _) => format!("{:.0}°", p.rotate[i]),
                C::Orbit(_) => format!("{} {:.0}°", label("View", "环绕"), m.yaw),
                C::Tilt(_) => format!("{} {:.0}°", label("Tilt", "俯仰"), m.pitch),
                C::Light(_) => format!("{} {:.0}°", label("Sun", "光照"), m.light),
                C::Zoom(_) => format!("{:.0}%", m.zoom * 100.),
                _ => unreachable!(),
            };
            text(cx, minus, "−", fg, false);
            text(cx, value, &s, fg, false);
            text(cx, plus, "+", fg, false);
        }
        Cell::Button(C::Color(i)) => {
            let radius = (r.size.x * 0.5 - 3.).clamp(4., 10.);
            let center = r.origin + r.size * 0.5;
            let circle = |a: f32| Rect {
                origin: center - Point2D::splat(a),
                size: Point2D::splat(2. * a),
            };
            if let Some(color) = super::property_panel_snapshot::color_from_hex(SWATCHES[i]) {
                cx.backend.fill_round_rect(circle(radius), radius, color);
                if p.color.eq_ignore_ascii_case(SWATCHES[i]) {
                    cx.backend
                        .stroke_round_rect(circle(radius + 2.), radius + 2., fg, 1.5);
                }
            }
        }
        Cell::Button(c) => {
            let active = matches!(c, C::Kind(k) if p.surface.is_none() && k == p.kind)
                || c == C::Spin && m.spin;
            let disabled = match c {
                C::Remove | C::Previous | C::Next => m.parts.len() == 1,
                C::Add | C::Duplicate => m.parts.len() == op_editor_core::model3d::MAX_PARTS,
                _ => false,
            };
            let color = if active {
                theme.primary_foreground
            } else if disabled {
                muted
            } else {
                fg
            };
            cx.backend
                .fill_round_rect(r, 6., if active { theme.primary } else { theme.muted });
            if let C::Kind(k) = c {
                let (en, cn, path) = KINDS[k as usize];
                cx.backend
                    .stroke_svg_path(path, r.origin + Point2D::new(5., 6.5), 14., color, 1.3);
                text(
                    cx,
                    Rect::xywh(r.origin.x + 22., r.origin.y, r.size.x - 24., r.size.y),
                    label(en, cn),
                    color,
                    false,
                );
            } else if c == C::Duplicate {
                cx.backend.stroke_svg_path(
                    "M8 8h12v12H8zM4 15V4h11",
                    r.origin + Point2D::new(5., 5.),
                    16.,
                    color,
                    1.4,
                );
            } else {
                let s = match c {
                    C::Previous => "‹",
                    C::Next => "›",
                    C::Add => "+",
                    C::Remove => "−",
                    C::Spin if m.spin => label("Stop", "停止"),
                    C::Spin => label("Spin", "自转"),
                    C::Reset => label("Reset", "复位"),
                    _ => unreachable!(),
                };
                text(cx, r, s, color, false);
            }
        }
    });
    text(
        cx,
        Rect::xywh(x + PAD_X, y + 399., w - 2. * PAD_X, 24.),
        label(
            "Drag handles · drag background to orbit",
            "拖动轴柄编辑，拖动舞台空白处可环绕",
        ),
        muted,
        true,
    );
    paint_section_divider(cx, theme, x, y + HEIGHT - 11., w);
    HEIGHT
}
