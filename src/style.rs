// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Flat studio look: white surfaces, graphite ink and a single signal orange.
//!
//! The shell uses three greys (canvas, surface, field), 1 px hairlines, pill
//! controls and small tracked uppercase labels. Every custom widget here paints
//! itself so the visual language stays consistent across panels.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Margin,
    Painter, Pos2, Rect, Response, RichText, Sense, Shadow, Stroke, StrokeKind, TextFormat,
    TextStyle, Theme, Ui, Vec2,
};

// ---------------------------------------------------------------------------
// Palette

static DARK_MODE: AtomicBool = AtomicBool::new(false);
static FONTS_READY: AtomicBool = AtomicBool::new(false);

pub fn is_dark() -> bool {
    DARK_MODE.load(Ordering::Relaxed)
}

fn pick(light: Color32, dark: Color32) -> Color32 {
    if is_dark() {
        dark
    } else {
        light
    }
}

const L_CANVAS: Color32 = Color32::from_rgb(245, 245, 246);
const D_CANVAS: Color32 = Color32::from_rgb(13, 14, 16);
const L_SURFACE: Color32 = Color32::WHITE;
const D_SURFACE: Color32 = Color32::from_rgb(21, 22, 25);
const L_FIELD: Color32 = Color32::from_rgb(247, 247, 248);
const D_FIELD: Color32 = Color32::from_rgb(29, 30, 34);
const L_FIELD_HOVER: Color32 = Color32::from_rgb(241, 241, 243);
const D_FIELD_HOVER: Color32 = Color32::from_rgb(37, 38, 43);
const L_TRACK: Color32 = Color32::from_rgb(241, 241, 243);
const D_TRACK: Color32 = Color32::from_rgb(32, 33, 38);
const L_LINE: Color32 = Color32::from_rgb(233, 233, 235);
const D_LINE: Color32 = Color32::from_rgb(43, 45, 51);
const L_LINE_STRONG: Color32 = Color32::from_rgb(214, 214, 218);
const D_LINE_STRONG: Color32 = Color32::from_rgb(62, 65, 72);

const L_INK: Color32 = Color32::from_rgb(27, 27, 30);
const D_INK: Color32 = Color32::from_rgb(242, 243, 245);
const L_INK_SOFT: Color32 = Color32::from_rgb(85, 88, 94);
const D_INK_SOFT: Color32 = Color32::from_rgb(185, 187, 194);
const L_INK_FAINT: Color32 = Color32::from_rgb(110, 113, 120);
const D_INK_FAINT: Color32 = Color32::from_rgb(142, 145, 153);

const L_ACCENT: Color32 = Color32::from_rgb(255, 106, 0);
const D_ACCENT: Color32 = Color32::from_rgb(255, 122, 26);
const L_ACCENT_HOVER: Color32 = Color32::from_rgb(232, 92, 0);
const D_ACCENT_HOVER: Color32 = Color32::from_rgb(255, 148, 71);
const L_ACCENT_PRESSED: Color32 = Color32::from_rgb(216, 88, 0);
const D_ACCENT_PRESSED: Color32 = Color32::from_rgb(232, 106, 0);
const L_ACCENT_WASH: Color32 = Color32::from_rgb(255, 240, 230);
const D_ACCENT_WASH: Color32 = Color32::from_rgb(43, 27, 14);
/// Accent tuned for small text and icons, where 4.5:1 matters.
const L_ACCENT_TEXT: Color32 = Color32::from_rgb(179, 74, 0);
const D_ACCENT_TEXT: Color32 = Color32::from_rgb(255, 154, 77);
/// Near-black label on orange: 6.45:1 in light, 7.11:1 in dark.
const ON_ACCENT: Color32 = Color32::from_rgb(26, 18, 6);

const L_SELECTED: Color32 = Color32::from_rgb(44, 44, 48);
const D_SELECTED: Color32 = Color32::from_rgb(233, 234, 238);
const L_SELECTED_HOVER: Color32 = Color32::from_rgb(61, 61, 66);
const D_SELECTED_HOVER: Color32 = Color32::from_rgb(247, 247, 249);
const L_SELECTED_PRESSED: Color32 = Color32::from_rgb(26, 26, 28);
const D_SELECTED_PRESSED: Color32 = Color32::from_rgb(216, 217, 222);
const L_SELECTED_TEXT: Color32 = Color32::WHITE;
const D_SELECTED_TEXT: Color32 = Color32::from_rgb(22, 23, 26);

const L_GREEN: Color32 = Color32::from_rgb(76, 122, 40);
const D_GREEN: Color32 = Color32::from_rgb(143, 209, 108);
const L_GREEN_WASH: Color32 = Color32::from_rgb(242, 249, 234);
const D_GREEN_WASH: Color32 = Color32::from_rgb(23, 35, 21);
const L_RED: Color32 = Color32::from_rgb(188, 63, 48);
const D_RED: Color32 = Color32::from_rgb(255, 154, 140);
const L_RED_WASH: Color32 = Color32::from_rgb(253, 240, 238);
const D_RED_WASH: Color32 = Color32::from_rgb(42, 23, 21);

pub fn canvas() -> Color32 {
    pick(L_CANVAS, D_CANVAS)
}

pub fn surface() -> Color32 {
    pick(L_SURFACE, D_SURFACE)
}

pub fn field_bg() -> Color32 {
    pick(L_FIELD, D_FIELD)
}

pub fn field_hover() -> Color32 {
    pick(L_FIELD_HOVER, D_FIELD_HOVER)
}

pub fn track() -> Color32 {
    pick(L_TRACK, D_TRACK)
}

pub fn line() -> Color32 {
    pick(L_LINE, D_LINE)
}

pub fn line_strong() -> Color32 {
    pick(L_LINE_STRONG, D_LINE_STRONG)
}

pub fn line_hover() -> Color32 {
    pick(
        Color32::from_rgb(185, 189, 197),
        Color32::from_rgb(90, 94, 102),
    )
}

pub fn ink() -> Color32 {
    pick(L_INK, D_INK)
}

pub fn ink_soft() -> Color32 {
    pick(L_INK_SOFT, D_INK_SOFT)
}

pub fn ink_faint() -> Color32 {
    pick(L_INK_FAINT, D_INK_FAINT)
}

pub fn accent() -> Color32 {
    pick(L_ACCENT, D_ACCENT)
}

pub fn accent_hover() -> Color32 {
    pick(L_ACCENT_HOVER, D_ACCENT_HOVER)
}

pub fn accent_pressed() -> Color32 {
    pick(L_ACCENT_PRESSED, D_ACCENT_PRESSED)
}

pub fn accent_wash() -> Color32 {
    pick(L_ACCENT_WASH, D_ACCENT_WASH)
}

pub fn accent_text() -> Color32 {
    pick(L_ACCENT_TEXT, D_ACCENT_TEXT)
}

pub fn on_accent() -> Color32 {
    ON_ACCENT
}

pub fn selected_fill() -> Color32 {
    pick(L_SELECTED, D_SELECTED)
}

pub fn selected_hover() -> Color32 {
    pick(L_SELECTED_HOVER, D_SELECTED_HOVER)
}

pub fn selected_pressed() -> Color32 {
    pick(L_SELECTED_PRESSED, D_SELECTED_PRESSED)
}

pub fn selected_text() -> Color32 {
    pick(L_SELECTED_TEXT, D_SELECTED_TEXT)
}

pub fn green() -> Color32 {
    pick(L_GREEN, D_GREEN)
}

pub fn green_wash() -> Color32 {
    pick(L_GREEN_WASH, D_GREEN_WASH)
}

pub fn red() -> Color32 {
    pick(L_RED, D_RED)
}

pub fn red_wash() -> Color32 {
    pick(L_RED_WASH, D_RED_WASH)
}

pub fn toggle_off() -> Color32 {
    pick(
        Color32::from_rgb(218, 218, 222),
        Color32::from_rgb(58, 61, 68),
    )
}

pub fn knob() -> Color32 {
    pick(Color32::WHITE, Color32::from_rgb(242, 243, 245))
}

pub fn glass_fill() -> Color32 {
    pick(
        Color32::from_white_alpha(238),
        Color32::from_rgba_unmultiplied(22, 23, 27, 238),
    )
}

pub fn glass_border() -> Color32 {
    pick(Color32::from_black_alpha(22), Color32::from_white_alpha(24))
}

// ---------------------------------------------------------------------------
// Type

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Uppercase label with wide tracking, the house style for controls.
pub fn tracked_job(text: impl Into<String>, size: f32, color: Color32, tracking: f32) -> LayoutJob {
    LayoutJob::single_section(
        text.into(),
        TextFormat {
            font_id: semibold(size),
            color,
            extra_letter_spacing: tracking,
            ..Default::default()
        },
    )
}

pub fn tracked(ui: &mut Ui, text: impl Into<String>, size: f32, color: Color32, tracking: f32) {
    ui.add(egui::Label::new(tracked_job(
        text.into().to_uppercase(),
        size,
        color,
        tracking,
    )));
}

/// Small muted caption, no tracking.
pub fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.add(
        egui::Label::new(RichText::new(text).size(11.5).color(ink_soft()))
            .wrap()
            .selectable(false),
    );
}

/// Section label with a hairline rule: the structural rhythm of the sidebar.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(12.0);
    tracked(ui, title, 9.5, ink_faint(), 1.35);
    ui.add_space(6.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, line());
    ui.add_space(8.0);
}

pub fn micro(ui: &mut Ui, text: impl Into<String>) {
    tracked(ui, text, 9.0, ink_faint(), 1.15);
}

// ---------------------------------------------------------------------------
// Buttons

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Dark,
    Ghost,
}

struct Palette {
    fill: Color32,
    fg: Color32,
    stroke: Color32,
    hover_fill: Color32,
    hover_stroke: Color32,
    pressed_fill: Color32,
}

fn palette(kind: Kind, enabled: bool) -> Palette {
    if !enabled {
        return Palette {
            fill: field_bg(),
            fg: ink_faint(),
            stroke: line(),
            hover_fill: field_bg(),
            hover_stroke: line(),
            pressed_fill: field_bg(),
        };
    }
    match kind {
        Kind::Primary => Palette {
            fill: accent(),
            fg: on_accent(),
            stroke: Color32::TRANSPARENT,
            hover_fill: accent_hover(),
            hover_stroke: Color32::TRANSPARENT,
            pressed_fill: accent_pressed(),
        },
        Kind::Dark => Palette {
            fill: selected_fill(),
            fg: selected_text(),
            stroke: Color32::TRANSPARENT,
            hover_fill: selected_hover(),
            hover_stroke: Color32::TRANSPARENT,
            pressed_fill: selected_pressed(),
        },
        Kind::Ghost => Palette {
            fill: surface(),
            fg: ink(),
            stroke: line_strong(),
            hover_fill: field_bg(),
            hover_stroke: line_hover(),
            pressed_fill: field_hover(),
        },
    }
}

pub fn button(ui: &mut Ui, label: &str, kind: Kind) -> Response {
    button_sized(ui, label, kind, ui.is_enabled(), 0.0, 34.0)
}

pub fn button_sized(
    ui: &mut Ui,
    label: &str,
    kind: Kind,
    enabled: bool,
    width: f32,
    height: f32,
) -> Response {
    let job = tracked_job(
        label.to_uppercase(),
        10.0,
        if enabled {
            palette(kind, true).fg
        } else {
            ink_faint()
        },
        1.05,
    );
    let galley = ui.painter().layout_job(job);
    let pad = 18.0f32;
    let desired = if width > 0.0 {
        width
    } else {
        (galley.size().x + pad * 2.0).max(64.0)
    };
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(desired, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    paint_button(
        ui.painter(),
        rect,
        label,
        kind,
        enabled,
        enabled && response.hovered(),
        enabled && response.is_pointer_button_down_on(),
    );
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn paint_button(
    painter: &Painter,
    rect: Rect,
    label: &str,
    kind: Kind,
    enabled: bool,
    hovered: bool,
    pressed: bool,
) {
    let colors = palette(kind, enabled);
    let fill = if pressed {
        colors.pressed_fill
    } else if hovered {
        colors.hover_fill
    } else {
        colors.fill
    };
    let stroke = if hovered {
        colors.hover_stroke
    } else {
        colors.stroke
    };
    let radius = CornerRadius::same((rect.height() * 0.5).round() as u8);
    painter.rect_filled(rect, radius, fill);
    if stroke != Color32::TRANSPARENT {
        painter.rect_stroke(rect, radius, Stroke::new(1.0, stroke), StrokeKind::Inside);
    }
    let job = tracked_job(
        label.to_uppercase(),
        10.0,
        if enabled { colors.fg } else { ink_faint() },
        1.05,
    );
    let galley = painter.layout_job(job);
    let offset = if pressed {
        Vec2::new(0.0, 0.5)
    } else {
        Vec2::ZERO
    };
    painter.galley(
        rect.center() - galley.size() * 0.5 + offset,
        galley,
        colors.fg,
    );
}

/// Compact tracked pill used for presets and camera angles.
pub fn chip_button(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let color = if selected {
        selected_text()
    } else {
        ink_soft()
    };
    let job = tracked_job(label, 9.0, color, 0.9);
    let galley = ui.painter().layout_job(job);
    let height = 26.0;
    let width = galley.size().x + 24.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered();
    let fill = if selected {
        selected_fill()
    } else if hovered {
        field_hover()
    } else {
        field_bg()
    };
    painter_round_rect(ui.painter(), rect, height * 0.5, fill, None);
    let galley = ui.painter().layout_job(tracked_job(label, 9.0, color, 0.9));
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, color);
    let _ = galley;
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn painter_round_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    stroke: Option<Stroke>,
) {
    let radius = CornerRadius::same(radius.round() as u8);
    painter.rect_filled(rect, radius, fill);
    if let Some(stroke) = stroke {
        painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    }
}

// ---------------------------------------------------------------------------
// Segmented controls

/// A track of pill options. Selected item is graphite, the rest are muted.
/// `full_width` stretches every item to share the available width.
pub fn segment(ui: &mut Ui, labels: &[&str], selected: usize, full_width: bool) -> Option<usize> {
    let height = 32.0;
    let pad = 3.0;
    let spacing = 2.0;
    let galleys: Vec<_> = labels
        .iter()
        .map(|label| {
            ui.painter()
                .layout_job(tracked_job(*label, 9.0, ink_soft(), 0.9))
        })
        .collect();
    let widths: Vec<f32> = galleys
        .iter()
        .map(|galley| (galley.size().x + 22.0).max(40.0))
        .collect();
    let natural = widths.iter().sum::<f32>() + spacing * (labels.len().saturating_sub(1) as f32);
    let total = if full_width {
        ui.available_width().max(natural + pad * 2.0)
    } else {
        natural + pad * 2.0
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, height), Sense::hover());
    painter_round_rect(ui.painter(), rect, height * 0.5, track(), None);

    let inner = total - pad * 2.0;
    let item_width = if full_width {
        (inner - spacing * (labels.len().saturating_sub(1) as f32)) / labels.len() as f32
    } else {
        0.0
    };

    let mut clicked = None;
    let mut x = rect.left() + pad;
    for (index, label) in labels.iter().enumerate() {
        let width = if full_width {
            item_width
        } else {
            widths[index]
        };
        let item_rect = Rect::from_min_size(
            egui::pos2(x, rect.top() + pad),
            Vec2::new(width, height - pad * 2.0),
        );
        let response = ui.interact(
            item_rect,
            ui.scope_id().with(("segment", index, *label)),
            Sense::click(),
        );
        let active = index == selected;
        if active {
            painter_round_rect(
                ui.painter(),
                item_rect,
                item_rect.height() * 0.5,
                selected_fill(),
                None,
            );
        } else if response.hovered() {
            painter_round_rect(
                ui.painter(),
                item_rect,
                item_rect.height() * 0.5,
                surface(),
                None,
            );
        }
        let color = if active { selected_text() } else { ink_soft() };
        let galley = ui
            .painter()
            .layout_job(tracked_job(*label, 9.0, color, 0.9));
        ui.painter()
            .galley(item_rect.center() - galley.size() * 0.5, galley, color);
        if response.clicked() {
            clicked = Some(index);
        }
        x += width + spacing;
    }
    clicked
}

// ---------------------------------------------------------------------------
// Inputs

pub fn field(ui: &mut Ui, text: &mut String, hint_text: &str, multiline: bool) -> Response {
    let edit = if multiline {
        egui::TextEdit::multiline(text).desired_rows(3)
    } else {
        egui::TextEdit::singleline(text)
    };
    ui.add(
        edit.hint_text(hint_text)
            .font(font(13.0))
            .text_color(ink())
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(11, 9))
            .frame(
                egui::Frame::NONE
                    .fill(field_bg())
                    .stroke(Stroke::new(1.0, line()))
                    .corner_radius(8),
            ),
    )
}

/// Boxed numeric drag value. Click to type, drag to scrub.
pub fn number_sized(
    ui: &mut Ui,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    speed: f64,
    width: f32,
) -> Response {
    egui::Frame::NONE
        .fill(field_bg())
        .stroke(Stroke::new(1.0, line()))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(11, 7))
        .show(ui, |ui| {
            ui.set_width((width - 22.0).max(24.0));
            ui.add(
                egui::DragValue::new(value)
                    .range(range)
                    .speed(speed)
                    .max_decimals(0),
            )
        })
        .inner
}

pub fn toggle(ui: &mut Ui, value: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(44.0, 24.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("knob"), *value, 0.12);
    let hovered = response.hovered();
    let track = if *value {
        if hovered {
            accent_hover()
        } else {
            accent()
        }
    } else if hovered {
        line_strong()
    } else {
        toggle_off()
    };
    let radius = CornerRadius::same(12);
    ui.painter().rect_filled(rect, radius, track);
    let left = rect.left() + 12.0;
    let right = rect.right() - 12.0;
    let x = left + (right - left) * t;
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 9.0, knob());
    ui.painter().circle_stroke(
        egui::pos2(x, rect.center().y),
        9.0,
        Stroke::new(1.0, Color32::from_black_alpha(36)),
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn toggle_row(ui: &mut Ui, label: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.set_height(26.0);
        ui.add(
            egui::Label::new(tracked_job(label.to_uppercase(), 9.0, ink_soft(), 0.9))
                .selectable(false),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let response = toggle(ui, value);
            changed = response.changed();
        });
    });
    changed
}

pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font(12.5), ink_soft());
    let height = 24.0;
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let hovered = response.hovered();
    let box_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 9.0, rect.center().y),
        Vec2::splat(18.0),
    );
    let radius = CornerRadius::same(5);
    if *checked {
        ui.painter().rect_filled(box_rect, radius, selected_fill());
        let c = box_rect.center();
        let stroke = Stroke::new(1.8, selected_text());
        ui.painter()
            .line_segment([c + Vec2::new(-4.5, 0.0), c + Vec2::new(-1.2, 3.2)], stroke);
        ui.painter()
            .line_segment([c + Vec2::new(-1.2, 3.2), c + Vec2::new(4.8, -3.6)], stroke);
    } else {
        ui.painter().rect_filled(box_rect, radius, surface());
        ui.painter().rect_stroke(
            box_rect,
            radius,
            Stroke::new(1.2, if hovered { ink_soft() } else { ink_faint() }),
            StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        egui::pos2(
            box_rect.right() + 10.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        ink_soft(),
    );
    response.on_hover_cursor(CursorIcon::PointingHand).changed()
}

pub fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
) -> bool {
    let mut changed = false;
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        micro(ui, label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = format!("{value:.decimals$}{suffix}");
            value_chip(ui, &text);
        });
    });
    ui.add_space(4.0);
    ui.scope(|ui| {
        let width = ui.available_width();
        ui.spacing_mut().slider_width = (width - 4.0).max(60.0);
        ui.spacing_mut().slider_rail_height = 4.0;
        // Slider fill uses selection.bg_fill; keep it the full accent instead of
        // the pale text-selection wash.
        ui.visuals_mut().selection.bg_fill = accent();
        let response = ui.add(
            egui::Slider::new(value, range)
                .show_value(false)
                .trailing_fill(true),
        );
        changed = response.changed();
    });
    changed
}

pub fn value_chip(ui: &mut Ui, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), medium(10.5), ink_soft());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x + 16.0, 20.0), Sense::hover());
    painter_round_rect(
        ui.painter(),
        rect,
        6.0,
        field_bg(),
        Some(Stroke::new(1.0, line())),
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, ink_soft());
}

// ---------------------------------------------------------------------------
// Icons

#[derive(Clone, Copy)]
pub enum Icon {
    Fit,
    Play,
    Wireframe,
}

pub fn paint_icon_button(painter: &Painter, rect: Rect, icon: Icon, hovered: bool, active: bool) {
    let fill = if active {
        selected_fill()
    } else if hovered {
        field_hover()
    } else {
        surface()
    };
    let stroke = if active {
        selected_fill()
    } else {
        line_strong()
    };
    painter_round_rect(
        painter,
        rect,
        rect.height() * 0.5,
        fill,
        Some(Stroke::new(1.0, stroke)),
    );
    paint_icon(
        painter,
        rect.center(),
        icon,
        if active { selected_text() } else { ink() },
    );
}

/// Round sun/moon toggle for the title bar.
pub fn theme_button(ui: &mut Ui, dark: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let fill = if response.hovered() {
        field_hover()
    } else {
        field_bg()
    };
    painter_round_rect(
        ui.painter(),
        rect,
        17.0,
        fill,
        Some(Stroke::new(1.0, line())),
    );
    let center = rect.center();
    if dark {
        // Sun: the action takes you back to light mode.
        ui.painter()
            .circle_stroke(center, 3.4, Stroke::new(1.5, ink()));
        for index in 0..8 {
            let angle = index as f32 * std::f32::consts::FRAC_PI_4;
            let inner = center + Vec2::new(5.6 * angle.cos(), 5.6 * angle.sin());
            let outer = center + Vec2::new(7.6 * angle.cos(), 7.6 * angle.sin());
            ui.painter()
                .line_segment([inner, outer], Stroke::new(1.5, ink()));
        }
    } else {
        // Crescent moon.
        ui.painter().circle_filled(center, 5.8, ink());
        ui.painter()
            .circle_filled(center + Vec2::new(3.0, -2.2), 4.8, fill);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_icon(painter: &Painter, center: Pos2, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    match icon {
        Icon::Fit => {
            let radius = 5.5;
            let arm = 4.5;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = egui::pos2(center.x + sx * radius, center.y + sy * radius);
                painter.line_segment([corner, corner + Vec2::new(-sx * arm, 0.0)], stroke);
                painter.line_segment([corner, corner + Vec2::new(0.0, -sy * arm)], stroke);
            }
        }
        Icon::Play => {
            let points = [
                center + Vec2::new(-3.2, -5.6),
                center + Vec2::new(-3.2, 5.6),
                center + Vec2::new(5.6, 0.0),
            ];
            for index in 0..3 {
                painter.line_segment([points[index], points[(index + 1) % 3]], stroke);
            }
        }
        Icon::Wireframe => {
            let radius = 6.5;
            let mut points = Vec::with_capacity(6);
            for index in 0..6 {
                let angle =
                    std::f32::consts::FRAC_PI_6 + index as f32 * std::f32::consts::FRAC_PI_3;
                points.push(egui::pos2(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                ));
            }
            for index in 0..6 {
                painter.line_segment([points[index], points[(index + 1) % 6]], stroke);
            }
            for index in [0, 2, 4] {
                painter.line_segment([points[index], center], stroke);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Surfaces

pub fn card_frame(fill: Color32, margin: i8, radius: u8) -> egui::Frame {
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, line()))
        .corner_radius(radius)
        .inner_margin(Margin::same(margin))
}

pub fn shadow() -> Shadow {
    Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if is_dark() { 80 } else { 24 }),
    }
}

pub fn swatch(ui: &mut Ui, color: Color32, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let center = rect.center();
    if selected {
        ui.painter()
            .circle_stroke(center, 12.0, Stroke::new(1.8, accent_text()));
    } else if response.hovered() {
        ui.painter()
            .circle_stroke(center, 12.0, Stroke::new(1.0, line_strong()));
    }
    ui.painter().circle_filled(center, 8.5, color);
    ui.painter()
        .circle_stroke(center, 8.5, Stroke::new(1.0, line_strong()));
    let clicked = response.clicked();
    response.on_hover_cursor(CursorIcon::PointingHand);
    clicked
}

/// An outlined action row with a title, a subtitle and a chevron.
pub fn action_row(ui: &mut Ui, title: &str, subtitle: &str, enabled: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 58.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = enabled && response.hovered();
    let painter = ui.painter();
    painter_round_rect(
        painter,
        rect,
        10.0,
        if hovered { field_bg() } else { surface() },
        Some(Stroke::new(
            1.0,
            if hovered { line_strong() } else { line() },
        )),
    );
    let title_color = if enabled { ink() } else { ink_faint() };
    let subtitle_color = if enabled { ink_soft() } else { ink_faint() };
    let title_galley = painter.layout_job(tracked_job(title, 10.0, title_color, 0.9));
    painter.galley(
        egui::pos2(rect.left() + 14.0, rect.top() + 12.0),
        title_galley,
        title_color,
    );
    let subtitle_galley = painter.layout_no_wrap(subtitle.to_owned(), font(11.5), subtitle_color);
    painter.galley(
        egui::pos2(rect.left() + 14.0, rect.top() + 32.0),
        subtitle_galley,
        subtitle_color,
    );
    let chevron = if enabled { ink_faint() } else { line_strong() };
    let center = egui::pos2(rect.right() - 20.0, rect.center().y);
    let stroke = Stroke::new(1.4, chevron);
    painter.line_segment(
        [center + Vec2::new(-2.5, -4.5), center + Vec2::new(2.0, 0.0)],
        stroke,
    );
    painter.line_segment(
        [center + Vec2::new(2.0, 0.0), center + Vec2::new(-2.5, 4.5)],
        stroke,
    );
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn stat_pair(ui: &mut Ui, left: (&str, &str), right: (&str, &str)) {
    let gap = ui.spacing().item_spacing.x;
    let width = ((ui.available_width() - gap) * 0.5).max(60.0);
    ui.horizontal(|ui| {
        stat_tile(ui, left.0, left.1, width);
        stat_tile(ui, right.0, right.1, width);
    });
}

fn stat_tile(ui: &mut Ui, label: &str, value: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 56.0), Sense::hover());
    let painter = ui.painter();
    painter_round_rect(
        painter,
        rect,
        8.0,
        field_bg(),
        Some(Stroke::new(1.0, line())),
    );
    let label_galley = painter.layout_job(tracked_job(label, 8.5, ink_faint(), 1.0));
    painter.galley(
        egui::pos2(rect.left() + 10.0, rect.top() + 10.0),
        label_galley,
        ink_faint(),
    );
    let value_galley = painter.layout_no_wrap(value.to_owned(), semibold(15.0), ink());
    painter.galley(
        egui::pos2(rect.left() + 10.0, rect.top() + 26.0),
        value_galley,
        ink(),
    );
}

/// Small status pill with a colored dot, used in the title bar.
pub fn status_chip(ui: &mut Ui, text: &str, color: Color32, max_width: f32) -> Response {
    let mut job = tracked_job(text, 9.0, ink_soft(), 0.55);
    job.wrap.max_width = (max_width - 26.0).max(48.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 26.0, 26.0), Sense::hover());
    let wash = if color == green() {
        green_wash()
    } else if color == red() {
        red_wash()
    } else if color == accent() || color == accent_text() {
        accent_wash()
    } else {
        field_bg()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(13), wash);
    ui.painter()
        .circle_filled(egui::pos2(rect.left() + 12.0, rect.center().y), 3.2, color);
    ui.painter().galley(
        egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
        galley,
        ink_soft(),
    );
    response
}

/// Glass chip drawn over the viewport; flips with the theme.
pub fn overlay_chip(painter: &Painter, position: Pos2, text: &str) -> Rect {
    let galley = painter.layout_job(tracked_job(text, 9.0, ink(), 0.6));
    let padding = Vec2::new(10.0, 6.0);
    let rect = Rect::from_min_size(position, galley.size() + padding * 2.0);
    painter_round_rect(
        painter,
        rect,
        7.0,
        glass_fill(),
        Some(Stroke::new(1.0, glass_border())),
    );
    painter.galley(rect.left_top() + padding, galley, ink());
    rect
}

// ---------------------------------------------------------------------------
// Theme + fonts

pub fn apply(ctx: &egui::Context, dark: bool) {
    DARK_MODE.store(dark, Ordering::Relaxed);
    if !FONTS_READY.swap(true, Ordering::Relaxed) {
        install_fonts(ctx);
    }

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = canvas();
    visuals.window_fill = surface();
    visuals.extreme_bg_color = field_bg();
    visuals.faint_bg_color = field_bg();
    visuals.code_bg_color = field_bg();
    visuals.override_text_color = Some(ink());
    visuals.weak_text_color = Some(ink_soft());
    visuals.hyperlink_color = accent_text();
    visuals.warn_fg_color = accent_text();
    visuals.error_fg_color = red();
    visuals.selection.bg_fill = accent_wash();
    visuals.selection.stroke = Stroke::new(1.0, accent_text());
    visuals.window_stroke = Stroke::new(1.0, line());
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_shadow = shadow();
    visuals.popup_shadow = shadow();
    visuals.button_frame = false;
    visuals.striped = false;
    visuals.slider_trailing_fill = true;

    use egui::style::WidgetVisuals;
    let base = WidgetVisuals {
        bg_fill: surface(),
        weak_bg_fill: field_bg(),
        bg_stroke: Stroke::new(1.0, line()),
        corner_radius: CornerRadius::same(8),
        fg_stroke: Stroke::new(1.0, ink()),
        expansion: 0.0,
    };
    visuals.widgets.noninteractive = WidgetVisuals {
        bg_fill: field_bg(),
        weak_bg_fill: field_bg(),
        bg_stroke: Stroke::new(1.0, line()),
        corner_radius: CornerRadius::same(8),
        fg_stroke: Stroke::new(1.0, ink()),
        expansion: 0.0,
    };
    visuals.widgets.inactive = WidgetVisuals {
        bg_fill: track(),
        weak_bg_fill: track(),
        bg_stroke: Stroke::new(1.0, line()),
        corner_radius: CornerRadius::same(8),
        // Also used as the scrollbar handle when scroll.foreground_color is on.
        fg_stroke: Stroke::new(1.0, ink_soft()),
        expansion: 0.0,
    };
    visuals.widgets.hovered = WidgetVisuals {
        bg_fill: field_hover(),
        weak_bg_fill: field_hover(),
        bg_stroke: Stroke::new(1.0, line_strong()),
        corner_radius: CornerRadius::same(8),
        fg_stroke: Stroke::new(1.0, ink()),
        expansion: 0.0,
    };
    visuals.widgets.active = WidgetVisuals {
        bg_fill: field_hover(),
        weak_bg_fill: field_hover(),
        bg_stroke: Stroke::new(1.0, line_strong()),
        corner_radius: CornerRadius::same(8),
        fg_stroke: Stroke::new(1.0, ink()),
        expansion: 0.0,
    };
    visuals.widgets.open = base.clone();

    let theme = if dark { Theme::Dark } else { Theme::Light };
    let mut style = (*ctx.style_of(theme)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(9.0, 8.0);
    style.spacing.button_padding = Vec2::new(14.0, 8.0);
    style.spacing.slider_width = 170.0;
    style.spacing.slider_rail_height = 4.0;
    style.spacing.indent = 16.0;
    style.spacing.interact_size = Vec2::new(40.0, 30.0);
    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 6.0;
    scroll.floating_width = 4.0;
    scroll.dormant_handle_opacity = 0.25;
    scroll.active_handle_opacity = 0.85;
    scroll.interact_handle_opacity = 1.0;
    style.spacing.scroll = scroll;
    style.drag_value_text_style = TextStyle::Name("Value".into());
    style.text_styles = [
        (TextStyle::Heading, medium(21.0)),
        (TextStyle::Body, font(13.0)),
        (TextStyle::Button, semibold(10.0)),
        (TextStyle::Small, font(11.0)),
        (TextStyle::Monospace, FontId::monospace(11.0)),
        (TextStyle::Name("Value".into()), medium(12.5)),
    ]
    .into_iter()
    .collect();
    ctx.set_theme(theme);
    ctx.set_style_of(theme, style);
}

#[cfg(test)]
mod contrast_tests {
    use super::*;

    fn channel(value: u8) -> f32 {
        let value = value as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: Color32) -> f32 {
        let [r, g, b, _] = color.to_array();
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    fn ratio(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn assert_aa(name: &str, fg: Color32, bg: Color32) {
        let ratio = ratio(fg, bg);
        assert!(
            ratio >= 4.5,
            "{name}: {ratio:.2}:1 is below the 4.5:1 text minimum"
        );
    }

    #[test]
    fn both_palettes_keep_text_readable() {
        for dark in [false, true] {
            DARK_MODE.store(dark, Ordering::Relaxed);
            let mode = if dark { "dark" } else { "light" };
            assert_aa(&format!("{mode} ink/surface"), ink(), surface());
            assert_aa(&format!("{mode} soft/surface"), ink_soft(), surface());
            assert_aa(&format!("{mode} faint/surface"), ink_faint(), surface());
            assert_aa(&format!("{mode} faint/field"), ink_faint(), field_bg());
            assert_aa(
                &format!("{mode} accent text/field"),
                accent_text(),
                field_bg(),
            );
            assert_aa(
                &format!("{mode} selected text"),
                selected_text(),
                selected_fill(),
            );
            assert_aa(
                &format!("{mode} selected hover"),
                selected_text(),
                selected_hover(),
            );
            assert_aa(&format!("{mode} accent"), on_accent(), accent());
            assert_aa(&format!("{mode} accent hover"), on_accent(), accent_hover());
            assert_aa(
                &format!("{mode} accent pressed"),
                on_accent(),
                accent_pressed(),
            );
            assert_aa(&format!("{mode} green/field"), green(), field_bg());
            assert_aa(&format!("{mode} red/field"), red(), field_bg());
            assert_aa(&format!("{mode} status/wa"), ink_soft(), accent_wash());
            assert_aa(&format!("{mode} status/green"), ink_soft(), green_wash());
            assert_aa(&format!("{mode} status/red"), ink_soft(), red_wash());
        }
        DARK_MODE.store(false, Ordering::Relaxed);
    }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    // Inter is bundled (SIL OFL) so the app looks the same on every machine.
    fonts.font_data.insert(
        "inter".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter_medium".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Medium.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter_semibold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter_bold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Bold.ttf"
        ))),
    );

    let fallback = ["Ubuntu-Light", "egui-icons"];
    let family = |primary: &[&str]| -> Vec<String> {
        primary
            .iter()
            .copied()
            .chain(fallback.iter().copied())
            .map(str::to_owned)
            .collect()
    };

    fonts
        .families
        .insert(FontFamily::Proportional, family(&["inter"]));
    fonts.families.insert(
        FontFamily::Name("medium".into()),
        family(&["inter_medium", "inter"]),
    );
    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        family(&["inter_semibold", "inter"]),
    );
    fonts.families.insert(
        FontFamily::Name("bold".into()),
        family(&["inter_bold", "inter"]),
    );
    // Keep the monospace defaults (Hack) as-is.

    ctx.set_fonts(fonts);
}
