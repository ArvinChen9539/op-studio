//! The same cell list drives painting and hit testing. Avoid adding parallel
//! y-offset tables for the two hosts or editable-input layout walkers.
use super::property_panel_inputs::{paint_section_divider, PAD_X};
use super::{text_metrics, PaintCx, PropertyPanelAction};
use crate::{Color, Point2D, Rect, TextLayout, Theme};
use op_editor_core::{
    model3d::{Control3d as C, Model3d, Solid, SWATCHES},
    Locale,
};

use super::{
    icons::{draw_icon, Icon},
    property_panel_sections::EditContext,
    PropertyPanel,
};
use op_editor_core::{
    model3d::{Field3d as Field, MAX_PARTS},
    EditorState, PropertyFocus,
};
pub const SUMMARY_HEIGHT: f32 = 54.;
const GAP: f32 = 6.;
const SHAPES_H: f32 = 72.;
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

// One geometry walk drives text focus, action targets and pixels for both hosts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StageLayout {
    locked: bool,
    single: bool,
    full: bool,
    mesh: bool,
    shapes: bool,
    readonly: bool,
}
impl StageLayout {
    pub fn new(state: &EditorState, model: Option<&Model3d>) -> Option<Self> {
        let m = model?;
        if !state.stage_active() {
            return None;
        }
        let part = &m.parts[m.active];
        let mesh = part.surface.is_some();
        let readonly = !state.model_editable(&state.selection.anchor);
        Some(Self {
            locked: part.locked || readonly,
            single: m.parts.len() == 1,
            full: m.parts.len() >= MAX_PARTS,
            mesh,
            shapes: !mesh || state.editor_ui.stage.expanded_shapes,
            readonly,
        })
    }
    fn extra(self) -> f32 {
        if self.shapes {
            SHAPES_H
        } else {
            0.
        }
    }
    pub fn height(self) -> f32 {
        670. + self.extra()
    }
    fn disabled(self, cell: Cell) -> bool {
        match cell {
            Cell::Tool(c) => {
                self.readonly
                    || match c {
                        C::Remove => self.locked || self.single,
                        C::Previous | C::Next => self.single,
                        C::Duplicate | C::Add => self.full,
                        C::Kind(_) | C::Color(_) => self.locked,
                        _ => false,
                    }
            }
            Cell::Value(f) => self.readonly || self.locked && !f.is_view(),
            _ => false,
        }
    }
}
#[derive(Clone, Copy)]
enum Cell {
    Title(usize),
    Divider,
    Counter,
    Group,
    Axis(usize),
    Row(usize),
    Value(Field),
    Tool(C),
    Geometry,
    Open,
    Export,
}
fn walk(x: f32, y: f32, width: f32, stage: Option<StageLayout>, mut visit: impl FnMut(Cell, Rect)) {
    let w = (width - 2. * PAD_X).max(1.);
    let r = |dx, dy, rw, rh| Rect::xywh(x + PAD_X + dx, y + dy, rw, rh);
    let half = (w - GAP) / 2.;
    let Some(stage) = stage else {
        visit(Cell::Open, r(0., 3., half, 32.));
        visit(Cell::Export, r(half + GAP, 3., half, 32.));
        visit(Cell::Divider, Rect::xywh(x, y + 45., width, 1.));
        return;
    };
    let div = |dy| Rect::xywh(x, y + dy, width, 1.);
    visit(Cell::Title(0), r(0., 11., w - 113., 25.));
    visit(Cell::Tool(C::Previous), r(w - 111., 10., 26., 27.));
    visit(Cell::Counter, r(w - 85., 10., 59., 27.));
    visit(Cell::Tool(C::Next), r(w - 26., 10., 26., 27.));
    visit(Cell::Value(Field::Name), r(0., 44., w - 59., 32.));
    visit(Cell::Tool(C::Visibility), r(w - 54., 46., 26., 28.));
    visit(Cell::Tool(C::Lock), r(w - 26., 46., 26., 28.));
    visit(Cell::Group, r(1., 79., w - 2., 22.));
    let third = (w - GAP * 2.) / 3.;
    for (i, c) in [C::Add, C::Duplicate, C::Remove].into_iter().enumerate() {
        visit(Cell::Tool(c), r(i as f32 * (third + GAP), 108., third, 29.));
    }
    visit(Cell::Divider, div(151.));
    let lead = (w * 0.18).clamp(32., 49.);
    let column = (w - lead - GAP * 2.) / 3.;
    visit(Cell::Title(1), r(0., 162., lead, 24.));
    for axis in 0..3 {
        let dx = lead + axis as f32 * (column + GAP);
        visit(Cell::Axis(axis), r(dx, 162., column, 24.));
    }
    for (i, field) in [
        Field::Position as fn(usize) -> Field,
        Field::Size,
        Field::Rotation,
    ]
    .into_iter()
    .enumerate()
    {
        let dy = 193. + i as f32 * 37.;
        visit(Cell::Row(i), r(0., dy, lead, 30.));
        for a in 0..3 {
            visit(
                Cell::Value(field(a)),
                r(lead + a as f32 * (column + GAP), dy, column, 30.),
            );
        }
    }
    visit(Cell::Divider, div(312.));
    visit(Cell::Title(2), r(0., 326., w - 110., 30.));
    visit(Cell::Value(Field::Color), r(w - 109., 326., 109., 30.));
    let sw = w / SWATCHES.len() as f32;
    for i in 0..SWATCHES.len() {
        visit(Cell::Tool(C::Color(i)), r(sw * i as f32, 361., sw, 28.));
    }
    visit(Cell::Geometry, r(0., 397., w, 30.));
    if stage.shapes {
        for (i, kind) in Solid::ALL.into_iter().enumerate() {
            visit(
                Cell::Tool(C::Kind(kind)),
                r(
                    (i % 3) as f32 * (third + GAP),
                    434. + (i / 3) as f32 * 34.,
                    third,
                    29.,
                ),
            );
        }
    }
    let dy = stage.extra();
    visit(Cell::Divider, div(dy + 442.));
    visit(Cell::Title(3), r(0., dy + 453., w - 72., 26.));
    visit(Cell::Tool(C::Reset), r(w - 66., dy + 453., 66., 26.));
    for (i, f) in [Field::Orbit, Field::Tilt, Field::Zoom, Field::Light]
        .into_iter()
        .enumerate()
    {
        visit(
            Cell::Value(f),
            r(
                (half + GAP) * (i % 2) as f32,
                dy + 486. + (i / 2) as f32 * 36.,
                half,
                30.,
            ),
        );
    }
    visit(Cell::Tool(C::Spin), r(0., dy + 561., half, 28.));
    visit(Cell::Tool(C::Shadows), r(half + GAP, dy + 561., half, 28.));
    visit(Cell::Divider, div(dy + 602.));
    visit(Cell::Export, r(0., dy + 620., w, 34.));
}

pub(super) fn actions(
    out: &mut Vec<(PropertyPanelAction, Rect)>,
    x: f32,
    y: f32,
    w: f32,
    stage: Option<StageLayout>,
) {
    walk(x, y, w, stage, |cell, rect| {
        if stage.is_some_and(|s| s.disabled(cell)) {
            return;
        }
        let action = match cell {
            Cell::Tool(c) => PropertyPanelAction::Model3d(c),
            Cell::Geometry if stage.is_some_and(|s| s.mesh) => {
                PropertyPanelAction::ToggleStageShapes
            }
            Cell::Open => PropertyPanelAction::OpenStage,
            Cell::Export => PropertyPanelAction::ExportGlb,
            _ => return,
        };
        out.push((action, rect));
    });
}
pub(super) fn fields(x: f32, y: f32, w: f32, stage: StageLayout) -> Vec<(PropertyFocus, Rect)> {
    let mut out = Vec::new();
    walk(x, y, w, Some(stage), |cell, rect| {
        if let Cell::Value(f) = cell {
            if !stage.disabled(cell) {
                out.push((PropertyFocus::Stage(f), rect));
            }
        }
    });
    out
}

fn slot(r: Rect, dx: f32, width: f32) -> Rect {
    Rect::xywh(r.origin.x + dx, r.origin.y, width.max(0.), r.size.y)
}
fn center(r: Rect) -> Point2D {
    r.origin + r.size * 0.5
}
fn icon(cx: &mut PaintCx<'_>, r: Rect, i: Icon, size: f32, color: Color) {
    draw_icon(
        cx.backend,
        i,
        center(r) - Point2D::splat(size * 0.5),
        size,
        color,
        1.5,
    );
}
fn text(cx: &mut PaintCx<'_>, r: Rect, s: &str, fg: Color, size: f32, align: f32, bold: bool) {
    let weight = if bold { 600 } else { 400 };
    let label = crate::util::ellipsize_to_width(s, (r.size.x - 1.).max(0.), |v| {
        text_metrics::measure_chrome_weighted(cx.backend, v, size, weight)
    });
    let w = text_metrics::measure_chrome_weighted(cx.backend, &label, size, weight);
    let layout = TextLayout::single_run(&label, "system-ui", size, fg.to_jian(), Point2D::ZERO)
        .with_font_weight(weight);
    cx.backend.draw_text(
        &layout,
        r.origin + Point2D::new((r.size.x - w) * align, r.size.y / 2. + size * 0.34),
    );
}
fn dual(zh: bool, en: &'static str, cn: &'static str) -> &'static str {
    if zh {
        cn
    } else {
        en
    }
}
fn glyph_label(cx: &mut PaintCx<'_>, r: Rect, glyph: Icon, label: &str, fg: Color) {
    let w = text_metrics::measure_chrome(cx.backend, label, 12.);
    if w + 24. > r.size.x {
        icon(cx, r, glyph, 15., fg);
        return;
    }
    let left = (r.size.x - w - 20.) * 0.5;
    icon(cx, slot(r, left, 15.), glyph, 15., fg);
    text(cx, slot(r, left + 20., w + 2.), label, fg, 12., 0., false);
}

pub(super) fn header(cx: &mut PaintCx<'_>, panel: &PropertyPanel, rect: Rect) -> f32 {
    let zh = matches!(panel.locale, Locale::ZhCn | Locale::ZhTw);
    let t = &panel.theme;
    let h = super::property_panel_inputs::TAB_HEIGHT;
    let r = Rect::xywh(
        rect.origin.x + PAD_X,
        rect.origin.y,
        rect.size.x - 2. * PAD_X,
        h,
    );
    icon(cx, slot(r, 0., 17.), Icon::Package, 17., t.primary);
    text(
        cx,
        slot(r, 25., r.size.x - 94.),
        &panel.snapshot.name,
        t.foreground,
        13.,
        0.,
        true,
    );
    text(
        cx,
        slot(r, r.size.x - 66., 66.),
        dual(zh, "3D Stage", "3D 舞台"),
        t.muted_foreground,
        11.,
        1.,
        false,
    );
    paint_section_divider(cx, t, rect.origin.x, rect.origin.y + h - 1., rect.size.x);
    rect.origin.y + h
}
fn compact(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}
#[allow(clippy::too_many_arguments)]
fn input(
    cx: &mut PaintCx<'_>,
    t: &Theme,
    edit: &EditContext<'_>,
    m: &Model3d,
    r: Rect,
    field: Field,
    zh: bool,
    fg: Color,
) {
    let focus = PropertyFocus::Stage(field);
    let p = &m.parts[m.active];
    let focused = edit.input_at(focus);
    cx.backend.fill_round_rect(r, 7., t.muted);
    if focused.is_some() {
        cx.backend.stroke_round_rect(r, 7., t.primary, 1.5);
    }
    let mut value = slot(r, 5., r.size.x - 10.);
    let mut align = 0.5;
    let label = match field {
        Field::Name => {
            align = 0.;
            value = slot(r, 10., r.size.x - 19.);
            p.id.clone()
        }
        Field::Color => {
            let color = super::property_panel_snapshot::color_from_hex(&p.color).unwrap_or(fg);
            let swatch = Rect::xywh(r.origin.x + 7., center(r).y - 8., 16., 16.);
            cx.backend.fill_round_rect(swatch, 4., color);
            cx.backend.stroke_round_rect(swatch, 4., t.border, 1.);
            value = slot(r, 28., r.size.x - 32.);
            p.color.to_uppercase()
        }
        Field::Position(i) => compact(p.at[i]),
        Field::Size(i) => compact(p.size[i]),
        Field::Rotation(i) => format!("{}°", compact(p.rotate[i])),
        _ => {
            let (name, n, unit) = match field {
                Field::Orbit => (dual(zh, "Yaw", "环绕"), m.yaw, "°"),
                Field::Tilt => (dual(zh, "Tilt", "俯仰"), m.pitch, "°"),
                Field::Zoom => (dual(zh, "Zoom", "缩放"), m.zoom * 100., "%"),
                _ => (dual(zh, "Light", "光照"), m.light, "°"),
            };
            let lead = if zh { 35. } else { 42. };
            text(
                cx,
                slot(r, 9., lead - 7.),
                name,
                t.muted_foreground,
                11.,
                0.,
                false,
            );
            value = slot(r, lead, r.size.x - lead - 9.);
            align = 1.;
            format!("{}{unit}", compact(n))
        }
    };
    if let Some(input) = focused {
        super::property_panel_inputs::paint_text_input_view_value(
            cx,
            t,
            input,
            value,
            12.,
            2.,
            center(r).y + 4.,
            edit.now_ms,
        );
    } else {
        let size = if text_metrics::measure_chrome(cx.backend, &label, 12.) > value.size.x
            && !matches!(field, Field::Name)
        {
            10.5
        } else {
            12.
        };
        text(
            cx,
            value,
            &label,
            fg,
            size,
            align,
            matches!(field, Field::Name),
        );
    }
}

fn button(cx: &mut PaintCx<'_>, t: &Theme, m: &Model3d, r: Rect, c: C, zh: bool, disabled: bool) {
    let part = &m.parts[m.active];
    let fg = if disabled {
        t.muted_foreground
    } else {
        t.foreground
    };
    let word = |en, cn| dual(zh, en, cn);
    match c {
        C::Previous | C::Next | C::Visibility | C::Lock => {
            let (glyph, marked) = match c {
                C::Previous => (Icon::ChevronLeft, false),
                C::Next => (Icon::ChevronRight, false),
                C::Visibility if part.hidden => (Icon::EyeOff, true),
                C::Visibility => (Icon::Eye, false),
                _ if part.locked => (Icon::Lock, true),
                _ => (Icon::LockOpen, false),
            };
            if marked {
                cx.backend.fill_round_rect(r, 6., t.row_selected_primary);
            }
            icon(cx, r, glyph, 16., if marked { t.primary } else { fg });
        }
        C::Add | C::Duplicate | C::Remove => {
            let (i, s) = match c {
                C::Add => (Icon::Plus, word("Add", "添加")),
                C::Duplicate => (Icon::Copy, word("Copy", "复制")),
                _ => (Icon::Trash, word("Delete", "删除")),
            };
            cx.backend.stroke_round_rect(r, 7., t.border, 1.);
            glyph_label(cx, r, i, s, fg);
        }
        C::Reset => glyph_label(
            cx,
            r,
            Icon::RotateCw,
            word("Reset", "复位"),
            t.muted_foreground,
        ),
        C::Spin | C::Shadows => {
            let (s, on) = if c == C::Spin {
                (word("Spin", "自转"), m.spin)
            } else {
                (word("Shadows", "阴影"), m.shadows)
            };
            text(cx, slot(r, 2., r.size.x - 37.), s, fg, 12., 0., false);
            let track = Rect::xywh(r.origin.x + r.size.x - 33., center(r).y - 8., 30., 16.);
            cx.backend
                .fill_round_rect(track, 8., if on { t.primary } else { t.input });
            cx.backend.fill_round_rect(
                Rect::xywh(
                    track.origin.x + if on { 16. } else { 2. },
                    track.origin.y + 2.,
                    12.,
                    12.,
                ),
                6.,
                Color::rgb_u8(255, 255, 255),
            );
        }
        C::Color(i) => {
            let d = (r.size.x - 6.).clamp(8., 19.);
            let swatch = |s| Rect {
                origin: center(r) - Point2D::splat(s * 0.5),
                size: Point2D::splat(s),
            };
            let col = super::property_panel_snapshot::color_from_hex(SWATCHES[i]).unwrap_or(fg);
            cx.backend.fill_round_rect(swatch(d), d / 2., col);
            if part.color.eq_ignore_ascii_case(SWATCHES[i]) {
                cx.backend.stroke_round_rect(swatch(d + 3.), d, fg, 1.4);
            }
        }
        C::Kind(kind) => {
            let current = part.surface.is_none() && part.kind == kind;
            let ink = if current { t.primary } else { fg };
            cx.backend.fill_round_rect(
                r,
                6.,
                if current {
                    t.row_selected_primary
                } else {
                    t.muted
                },
            );
            let (en, cn, path) = KINDS[kind as usize];
            let label = word(en, cn);
            let label_w = text_metrics::measure_chrome(cx.backend, label, 11.);
            let dx = ((r.size.x - label_w - 20.) * 0.5).max(4.);
            cx.backend
                .stroke_svg_path(path, r.origin + Point2D::new(dx, 7.), 15., ink, 1.35);
            text(
                cx,
                slot(r, dx + 20., r.size.x - dx - 22.),
                label,
                ink,
                11.,
                0.,
                false,
            );
        }
        _ => {}
    }
}

pub(super) fn paint(
    panel: &PropertyPanel,
    cx: &mut PaintCx<'_>,
    m: &Model3d,
    edit: &EditContext<'_>,
    rect: Rect,
    stage: Option<StageLayout>,
) {
    let zh = matches!(panel.locale, Locale::ZhCn | Locale::ZhTw);
    let t = &panel.theme;
    let p = &m.parts[m.active];
    let word = |en, cn| dual(zh, en, cn);
    let titles = [
        word("Part", "部件"),
        word("Axes", "变换"),
        word("Appearance", "外观"),
        word("View", "视图"),
    ];
    let labels = [
        word("Pos", "位置"),
        word("Size", "尺寸"),
        word("Rot", "旋转"),
    ];
    walk(
        rect.origin.x,
        rect.origin.y,
        rect.size.x,
        stage,
        |cell, r| {
            let disabled = stage.is_some_and(|s| s.disabled(cell));
            let fg = if disabled {
                t.muted_foreground
            } else {
                t.foreground
            };
            let w = r.size.x;
            match cell {
                Cell::Title(i) => text(cx, r, titles[i], fg, 13., 0., true),
                Cell::Divider => cx.backend.fill_rect(r, t.border),
                Cell::Row(i) => text(cx, r, labels[i], t.muted_foreground, 12., 0., false),
                Cell::Axis(i) => {
                    let [r8, g, b] = if t.card.r > 0.5 {
                        [[192, 49, 69], [16, 134, 78], [33, 98, 211]][i]
                    } else {
                        [[255, 132, 137], [83, 211, 142], [104, 166, 255]][i]
                    };
                    text(
                        cx,
                        r,
                        ["X", "Y", "Z"][i],
                        Color::rgb_u8(r8, g, b),
                        12.,
                        0.5,
                        true,
                    );
                }
                Cell::Counter => text(
                    cx,
                    r,
                    &format!("{} / {}", m.active + 1, m.parts.len()),
                    t.muted_foreground,
                    11.,
                    0.5,
                    false,
                ),
                Cell::Group => {
                    let group = if p.group.is_empty() {
                        word("Ungrouped", "未分组")
                    } else {
                        &p.group
                    };
                    icon(
                        cx,
                        slot(r, 0., 14.),
                        Icon::FolderOpen,
                        13.,
                        t.muted_foreground,
                    );
                    text(
                        cx,
                        slot(r, 20., w - 20.),
                        group,
                        t.muted_foreground,
                        11.,
                        0.,
                        false,
                    );
                }
                Cell::Value(f) => input(cx, t, edit, m, r, f, zh, fg),
                Cell::Tool(c) => button(cx, t, m, r, c, zh, disabled),
                Cell::Open | Cell::Export => {
                    let export = matches!(cell, Cell::Export);
                    let (surface, ink, i, s) = if export {
                        (
                            t.primary,
                            t.primary_foreground,
                            Icon::Download,
                            word("Export GLB", "导出 GLB"),
                        )
                    } else {
                        (t.muted, fg, Icon::Package, word("3D stage", "进入舞台"))
                    };
                    cx.backend.fill_round_rect(r, 8., surface);
                    glyph_label(cx, r, i, s, ink);
                }
                Cell::Geometry => {
                    if let Some(mesh) = &p.surface {
                        let open = stage.is_some_and(|s| s.shapes);
                        cx.backend.fill_round_rect(r, 7., t.muted);
                        icon(cx, slot(r, 7., 16.), Icon::Package, 15., t.muted_foreground);
                        let count = mesh.mesh.indices().len() / 3;
                        let s = if open {
                            word("Replace mesh with shape", "用基础形体替换网格").to_owned()
                        } else if zh {
                            format!("自定义网格 · {count} 面")
                        } else {
                            format!("Mesh · {count} triangles")
                        };
                        text(cx, slot(r, 30., w - 58.), &s, fg, 11., 0., false);
                        icon(
                            cx,
                            slot(r, w - 22., 16.),
                            if open {
                                Icon::ChevronUp
                            } else {
                                Icon::ChevronDown
                            },
                            14.,
                            t.muted_foreground,
                        );
                    } else {
                        text(
                            cx,
                            r,
                            word("Shape", "基础形体"),
                            t.muted_foreground,
                            12.,
                            0.,
                            false,
                        );
                    }
                }
            }
        },
    );
}
