//! Dark theme and small shared widgets for the DelSpcZip window.
#![allow(dead_code)]

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Painter, Pos2, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};

pub const BG: Color32 = Color32::from_rgb(9, 11, 16);
pub const SIDEBAR: Color32 = Color32::from_rgb(13, 15, 20);
pub const CARD: Color32 = Color32::from_rgb(18, 22, 31);
pub const CARD_HOVER: Color32 = Color32::from_rgb(24, 29, 40);
pub const FIELD: Color32 = Color32::from_rgb(14, 18, 26);
pub const BORDER: Color32 = Color32::from_rgb(36, 45, 60);
pub const BORDER_SOFT: Color32 = Color32::from_rgb(26, 33, 45);
pub const TEXT: Color32 = Color32::from_rgb(238, 240, 246);
pub const MUTED: Color32 = Color32::from_rgb(148, 158, 176);
pub const FAINT: Color32 = Color32::from_rgb(110, 120, 138);
pub const ACCENT: Color32 = Color32::from_rgb(124, 156, 255);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(150, 184, 255);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(40, 52, 76);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(186, 205, 255);
pub const GREEN: Color32 = Color32::from_rgb(64, 224, 148);
pub const GREEN_DIM: Color32 = Color32::from_rgb(20, 62, 46);
pub const AMBER: Color32 = Color32::from_rgb(255, 190, 80);
pub const RED: Color32 = Color32::from_rgb(255, 98, 114);
pub const RED_DIM: Color32 = Color32::from_rgb(60, 28, 34);

/// Where donations go. The repo is https://github.com/Produde13213/DelSpcZip
/// so the GitHub Sponsors / repo home is the canonical address.
pub const DONATE_URL: &str = "https://github.com/Produde13213/DelSpcZip";

pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = visuals();
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(14.0, 8.0);
    style.spacing.interact_size = Vec2::new(0.0, 36.0);
    style.spacing.window_margin = Margin::same(0);
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(23.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        ),
    ]
    .into();
    ctx.set_style(style);
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.dark_mode = true;
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_corner_radius = CornerRadius::same(12);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 16],
        blur: 34,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    v.popup_shadow = v.window_shadow;
    v.menu_corner_radius = CornerRadius::same(9);
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = CARD;
    v.code_bg_color = FIELD;
    v.hyperlink_color = ACCENT_TEXT;
    v.warn_fg_color = AMBER;
    v.error_fg_color = RED;
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.weak_bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SOFT);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, MUTED);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(8);
    v.widgets.inactive.bg_fill = CARD;
    v.widgets.inactive.weak_bg_fill = CARD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);
    v.widgets.hovered.bg_fill = CARD_HOVER;
    v.widgets.hovered.weak_bg_fill = CARD_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(52, 62, 82));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);
    v.widgets.active.bg_fill = ACCENT_DIM;
    v.widgets.active.weak_bg_fill = ACCENT_DIM;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(8);
    v.widgets.open.bg_fill = CARD_HOVER;
    v.widgets.open.weak_bg_fill = CARD_HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.open.corner_radius = CornerRadius::same(8);
    v
}

/// Full-width card. Scroll areas shrink to their content, so the fill is
/// given the panel width explicitly instead of whatever the child reports.
pub fn wide_card() -> Frame {
    Frame::NONE
        .outer_margin(Margin::same(0))
        .inner_margin(Margin::same(18))
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(14))
}

pub fn card() -> Frame {
    Frame::NONE
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
}

pub fn flat_card() -> Frame {
    Frame::NONE
        .fill(FIELD)
        .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(14, 12))
}

pub fn h1(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(25.0).strong().color(TEXT));
}

pub fn h2(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(17.0).strong().color(TEXT));
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(13.0).color(MUTED));
}

pub fn tiny(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(11.5).color(FAINT));
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(11.5).strong().color(FAINT));
}

/// Full-width settings row: title and hint on the left, a switch on the
/// right. The whole row is the hit target, like a settings app.
pub fn switch_row(ui: &mut Ui, on: &mut bool, title: &str, hint: &str) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter().clone();
    if response.hovered() {
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left() - 8.0, rect.top()),
                Pos2::new(rect.right() + 8.0, rect.bottom()),
            ),
            CornerRadius::same(8),
            Color32::from_rgb(19, 24, 35),
        );
    }
    let track = Rect::from_center_size(
        Pos2::new(rect.right() - 21.0, rect.center().y),
        Vec2::new(38.0, 22.0),
    );
    painter.rect_filled(
        track,
        CornerRadius::same(11),
        if *on {
            ACCENT
        } else {
            Color32::from_rgb(39, 46, 66)
        },
    );
    let knob_x = if *on {
        track.right() - 11.0
    } else {
        track.left() + 11.0
    };
    painter.circle_filled(
        Pos2::new(knob_x, track.center().y),
        8.0,
        if *on {
            Color32::WHITE
        } else {
            Color32::from_rgb(148, 158, 180)
        },
    );
    painter.text(
        Pos2::new(rect.left() + 2.0, rect.center().y - 11.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.0),
        TEXT,
    );
    painter.text(
        Pos2::new(rect.left() + 2.0, rect.center().y + 11.0),
        Align2::LEFT_CENTER,
        hint,
        FontId::proportional(11.0),
        FAINT,
    );
    if response.clicked() {
        *on = !*on;
        return true;
    }
    false
}

/// Compact themed checkbox for inline use.
/// A small key-cap chip, for keyboard hints and shortcut lists.
pub fn kbd(ui: &mut Ui, keys: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 21.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), FIELD);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, BORDER),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        keys,
        FontId::proportional(10.5),
        MUTED,
    );
}

pub fn check(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::proportional(12.0),
        if *on { TEXT } else { MUTED },
    );
    let size = Vec2::new(galley.size().x + 32.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    let mark = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - 8.0),
        Vec2::splat(16.0),
    );
    if *on {
        painter.rect_filled(mark, CornerRadius::same(5), ACCENT);
        painter.add(egui::Shape::line(
            vec![
                Pos2::new(mark.left() + 4.0, mark.center().y),
                Pos2::new(mark.left() + 7.0, mark.center().y + 3.0),
                Pos2::new(mark.left() + 12.0, mark.center().y - 3.5),
            ],
            Stroke::new(1.8_f32, Color32::from_rgb(12, 16, 28)),
        ));
    } else {
        painter.rect_stroke(
            mark,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, BORDER),
            StrokeKind::Inside,
        );
    }
    painter.galley(
        Pos2::new(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0),
        galley,
        TEXT,
    );
    if response.clicked() {
        *on = !*on;
        return true;
    }
    false
}

pub fn primary_button(ui: &mut Ui, label: &str, width: f32) -> Response {
    let enabled = ui.is_enabled();
    let button = egui::Button::new(RichText::new(label).size(15.0).strong().color(if enabled {
        Color32::from_rgb(12, 16, 28)
    } else {
        Color32::from_rgb(124, 134, 158)
    }))
    .fill(if enabled {
        ACCENT
    } else {
        Color32::from_rgb(38, 45, 66)
    })
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(11))
    .min_size(Vec2::new(width, 44.0));
    let response = ui.add(button);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

pub fn ghost_button(ui: &mut Ui, label: &str) -> Response {
    let button = egui::Button::new(RichText::new(label).size(13.5).color(TEXT))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(0.0, 36.0));
    let response = ui.add(button);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

pub fn danger_button(ui: &mut Ui, label: &str) -> Response {
    let button = egui::Button::new(RichText::new(label).size(13.5).color(RED))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(74, 38, 46)))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(0.0, 36.0));
    ui.add(button)
}

/// Subtle "Donate" button; clicking opens the donate URL.
pub fn donate_button(ui: &mut Ui) -> Response {
    let button = egui::Button::new(
        RichText::new("Donate")
            .size(13.0)
            .strong()
            .color(ACCENT_TEXT),
    )
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::new(1.0_f32, BORDER))
    .corner_radius(CornerRadius::same(10))
    .min_size(Vec2::new(0.0, 32.0));
    let response = ui.add(button);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

pub fn stat_card(ui: &mut Ui, width: f32, label: &str, value: &str, hint: &str, tint: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 86.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, CornerRadius::same(12), CARD);
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, BORDER_SOFT),
        StrokeKind::Inside,
    );
    let left = rect.left() + 14.0;
    let avail = rect.width() - 28.0;
    painter.text(
        egui::Pos2::new(left, rect.top() + 12.0),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(10.5),
        FAINT,
    );
    let fit = |text: &str, font: FontId| -> String {
        let galley = painter.layout_no_wrap(text.to_string(), font, MUTED);
        if galley.size().x <= avail {
            text.to_string()
        } else {
            let keep = ((avail / galley.size().x) * text.chars().count() as f32) as usize;
            end_truncate(text, keep.max(6))
        }
    };
    painter.text(
        egui::Pos2::new(left, rect.top() + 40.0),
        Align2::LEFT_CENTER,
        fit(value, FontId::proportional(19.0)),
        FontId::proportional(19.0),
        tint,
    );
    if !hint.is_empty() {
        painter.text(
            egui::Pos2::new(left, rect.top() + 66.0),
            Align2::LEFT_CENTER,
            fit(hint, FontId::proportional(11.0)),
            FontId::proportional(11.0),
            MUTED,
        );
    }
}

pub fn badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::NONE
        .fill(bg)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(fg));
        });
}

pub fn chip(ui: &mut Ui, selected: bool, text: &str) -> Response {
    let (fill, stroke, fg) = if selected {
        (ACCENT_DIM, ACCENT, ACCENT_TEXT)
    } else {
        (Color32::TRANSPARENT, BORDER, MUTED)
    };
    let response = ui.add(
        egui::Button::new(RichText::new(text).size(12.5).color(fg))
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, stroke))
            .corner_radius(CornerRadius::same(9))
            .min_size(Vec2::new(0.0, 32.0)),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// Rounded progress track with a filled portion; 0.0..=1.0.
pub fn progress_bar(ui: &mut Ui, fraction: f32, height: f32) -> Rect {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let radius = CornerRadius::same((height / 2.0) as u8);
    let painter = ui.painter();
    painter.rect_filled(rect, radius, Color32::from_rgb(24, 29, 40));
    let filled = rect.width() * fraction.clamp(0.0, 1.0);
    if filled > 2.0 {
        let bar = Rect::from_min_size(rect.min, Vec2::new(filled, rect.height()));
        painter.rect_filled(bar, radius, ACCENT);
        if filled > height {
            let cap = Rect::from_min_size(
                Pos2::new(rect.min.x + filled - height, rect.min.y),
                Vec2::new(height, height),
            );
            painter.rect_filled(cap, radius, ACCENT_HOVER);
        }
    }
    rect
}

pub fn dashed_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    color: Color32,
    dash: f32,
    gap: f32,
) {
    let stroke = Stroke::new(1.2_f32, color);
    let step = dash + gap;
    let mut x = rect.left() + radius;
    while x < rect.right() - radius {
        painter.line_segment(
            [
                Pos2::new(x, rect.top()),
                Pos2::new((x + dash).min(rect.right() - radius), rect.top()),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(x, rect.bottom()),
                Pos2::new((x + dash).min(rect.right() - radius), rect.bottom()),
            ],
            stroke,
        );
        x += step;
    }
    let mut y = rect.top() + radius;
    while y < rect.bottom() - radius {
        painter.line_segment(
            [
                Pos2::new(rect.left(), y),
                Pos2::new(rect.left(), (y + dash).min(rect.bottom() - radius)),
            ],
            stroke,
        );
        painter.line_segment(
            [
                Pos2::new(rect.right(), y),
                Pos2::new(rect.right(), (y + dash).min(rect.bottom() - radius)),
            ],
            stroke,
        );
        y += step;
    }
    let arcs = [
        (rect.left_top() + Vec2::splat(radius), 180.0),
        (rect.right_top() + Vec2::new(-radius, radius), 270.0),
        (rect.right_bottom() - Vec2::splat(radius), 0.0),
        (rect.left_bottom() + Vec2::new(radius, -radius), 90.0),
    ];
    let per_degree = radius * std::f32::consts::PI / 180.0;
    for (center, start) in arcs {
        let dash_deg = dash / per_degree;
        let gap_deg = gap / per_degree;
        let mut angle = start;
        while angle < start + 90.0 {
            let end = (angle + dash_deg).min(start + 90.0);
            let points: Vec<Pos2> = (0..=4)
                .map(|i| {
                    let a = (angle + (end - angle) * i as f32 / 4.0).to_radians();
                    Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(points, stroke));
            angle = end + gap_deg;
        }
    }
}

pub fn icon(painter: &Painter, rect: Rect, kind: Icon, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    let r = Rect::from_center_size(rect.center(), Vec2::splat(19.0));
    match kind {
        Icon::Extract => {
            let tray = Rect::from_min_max(
                Pos2::new(r.left() + 1.5, r.center().y + 0.5),
                Pos2::new(r.right() - 1.5, r.bottom() - 1.5),
            );
            painter.rect_stroke(tray, CornerRadius::same(3), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(r.center().x, r.top() + 1.0),
                    Pos2::new(r.center().x, r.center().y - 1.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(r.center().x - 3.5, r.center().y - 4.0),
                    Pos2::new(r.center().x, r.center().y - 0.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(r.center().x + 3.5, r.center().y - 4.0),
                    Pos2::new(r.center().x, r.center().y - 0.5),
                ],
                stroke,
            );
        }
        Icon::Create => {
            painter.circle_stroke(r.center(), 8.0, stroke);
            painter.line_segment(
                [
                    Pos2::new(r.center().x - 4.0, r.center().y),
                    Pos2::new(r.center().x + 4.0, r.center().y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(r.center().x, r.center().y - 4.0),
                    Pos2::new(r.center().x, r.center().y + 4.0),
                ],
                stroke,
            );
        }
        Icon::About => {
            painter.circle_stroke(r.center(), 8.0, stroke);
            painter.circle_filled(Pos2::new(r.center().x, r.center().y - 3.6), 1.2, color);
            painter.line_segment(
                [
                    Pos2::new(r.center().x, r.center().y - 0.5),
                    Pos2::new(r.center().x, r.center().y + 4.0),
                ],
                stroke,
            );
        }
        Icon::Browse => {
            // Folder with magnifying glass - browse/search
            let center = r.center();
            let folder = Rect::from_min_max(
                Pos2::new(center.x - 7.0, center.y - 2.0),
                Pos2::new(center.x + 7.0, center.y + 6.0),
            );
            painter.rect_stroke(folder, CornerRadius::same(2), stroke, StrokeKind::Inside);
            // Folder tab
            painter.line_segment(
                [
                    Pos2::new(folder.left(), folder.top() + 2.0),
                    Pos2::new(folder.left() + 5.0, folder.top() + 2.0),
                ],
                stroke,
            );
            // Magnifying glass
            let glass_center = Pos2::new(center.x + 5.0, center.y + 5.0);
            painter.circle_stroke(glass_center, 3.0, stroke);
            painter.line_segment(
                [
                    Pos2::new(glass_center.x + 2.1, glass_center.y + 2.1),
                    Pos2::new(glass_center.x + 4.0, glass_center.y + 4.0),
                ],
                stroke,
            );
        }
        Icon::Settings => {
            // Gear/cog icon
            let center = r.center();
            let outer_r = 8.5;
            let inner_r = 4.0;
            let teeth = 8;
            for i in 0..teeth {
                let angle = (i as f32 / teeth as f32) * 2.0 * std::f32::consts::PI;
                let outer = Pos2::new(
                    center.x + outer_r * angle.cos(),
                    center.y + outer_r * angle.sin(),
                );
                let inner = Pos2::new(
                    center.x + inner_r * angle.cos(),
                    center.y + inner_r * angle.sin(),
                );
                painter.line_segment([outer, inner], stroke);
            }
            painter.circle_stroke(center, inner_r, stroke);
            painter.circle_filled(center, 2.0, color);
        }
        Icon::Lock => {
            let body = Rect::from_min_max(
                Pos2::new(r.center().x - 5.0, r.center().y - 1.0),
                Pos2::new(r.center().x + 5.0, r.center().y + 6.0),
            );
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(r.center().x - 3.0, r.center().y - 1.5),
                    Pos2::new(r.center().x - 3.0, r.center().y - 4.0),
                    Pos2::new(r.center().x, r.center().y - 6.0),
                    Pos2::new(r.center().x + 3.0, r.center().y - 4.0),
                    Pos2::new(r.center().x + 3.0, r.center().y - 1.5),
                ],
                stroke,
            ));
        }
        Icon::Archive => {
            let box_rect = Rect::from_center_size(r.center(), Vec2::new(16.0, 13.0));
            painter.rect_stroke(box_rect, CornerRadius::same(3), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(box_rect.left(), box_rect.top() + 4.0),
                    Pos2::new(box_rect.right(), box_rect.top() + 4.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(box_rect.center().x, box_rect.top() + 0.5),
                    Pos2::new(box_rect.center().x, box_rect.top() + 7.5),
                ],
                stroke,
            );
        }
        Icon::Check => {
            painter.add(egui::Shape::line(
                vec![
                    Pos2::new(r.left() + 2.0, r.center().y + 1.0),
                    Pos2::new(r.center().x - 1.0, r.bottom() - 3.0),
                    Pos2::new(r.right() - 1.5, r.top() + 4.0),
                ],
                Stroke::new(2.2_f32, color),
            ));
        }
        Icon::Alert => {
            painter.add(egui::Shape::closed_line(
                vec![
                    Pos2::new(r.center().x, r.top() + 2.0),
                    Pos2::new(r.right() - 1.5, r.bottom() - 2.5),
                    Pos2::new(r.left() + 1.5, r.bottom() - 2.5),
                ],
                stroke,
            ));
            painter.line_segment(
                [
                    Pos2::new(r.center().x, r.center().y - 3.0),
                    Pos2::new(r.center().x, r.center().y + 2.5),
                ],
                stroke,
            );
            painter.circle_filled(Pos2::new(r.center().x, r.bottom() - 6.0), 1.3, color);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Extract,
    Create,
    Browse,
    Settings,
    About,
    Lock,
    Archive,
    Check,
    Alert,
}

pub fn middle_truncate(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(1);
    let head = keep * 2 / 3;
    let tail = keep - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('\u{2026}');
    out.extend(&chars[chars.len() - tail..]);
    out
}

pub fn end_truncate(text: &str, max: usize) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    chars.truncate(max.saturating_sub(1));
    let mut out: String = chars.into_iter().collect();
    out.push('\u{2026}');
    out
}
