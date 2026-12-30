//! The pieces both forms of the window are made of.

use std::path::Path;
use std::time::Duration;

use recorder_words::{self as words, Button, Words};

use crate::look;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    Align, Align2, Color32, CursorIcon, FontId, Layout, Rect, Response, Role, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand, WidgetInfo, pos2, vec2,
};

pub fn text(ui: &mut Ui, text: impl Words, font: FontId, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
}

/// At the right end of a row.
pub fn text_at_end(ui: &mut Ui, content: impl Words, font: FontId, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(content.to_string(), font.clone(), color);
    ui.add_space(ui.available_width() - galley.size().x);
    text(ui, content, font, color);
}

/// Side by side, centered on one line.
pub fn row(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 9.0;
        ui.set_min_height(height);
        content(ui);
    });
}

/// Drops the beginning of a long path, since the end says which folder it is.
pub fn path(ui: &mut Ui, path: &Path, width: f32) {
    let whole = path.display().to_string();
    let layout = |text: String| {
        ui.painter()
            .layout_no_wrap(text, look::body(13.0), look::TEXT)
    };
    let mut galley = layout(whole.clone());
    let mut rest = whole.chars();
    while galley.size().x > width && rest.next().is_some() {
        galley = layout(format!("…{}", rest.as_str()));
    }
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, look::TEXT);
    response.on_hover_text(whole);
}

/// Ends in … where it is too long.
pub fn short_text(ui: &mut Ui, text: impl Words, font: FontId, color: Color32, width: f32) {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width);
    let galley = ui.painter().layout_job(job);
    let cut = galley.elided;
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    if cut {
        response.on_hover_text(text.text());
    }
}

/// Scrolls what is higher than `height`. The bar is in the margin of the window, because over
/// the content it would take the clicks of the buttons there.
pub fn scrolling<R>(
    ui: &mut Ui,
    name: &str,
    height: f32,
    to_top: bool,
    content: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_width();
    let mut room = ui.available_rect_before_wrap();
    let start = room.min;
    room.max.x += f32::from(look::MARGIN) - 4.0;
    let mut wider = ui.new_child(UiBuilder::new().max_rect(room));
    let mut area = ScrollArea::vertical().id_salt(name);
    if to_top {
        area = area.vertical_scroll_offset(0.0);
    }
    let inner = area
        .max_height(height)
        .auto_shrink([false, true])
        .show(&mut wider, |ui| {
            ui.set_max_width(width);
            content(ui)
        })
        .inner;
    let size = vec2(width, wider.min_rect().height());
    ui.advance_cursor_after_rect(Rect::from_min_size(start, size));
    inner
}

pub fn line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, look::LINE);
}

/// How far a take has played. A click or a drag gives the new place, from 0 to 1.
pub fn seek_bar(ui: &mut Ui, part: f32, width: f32) -> Option<f32> {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 18.0), Sense::click_and_drag());
    let bar = Rect::from_center_size(rect.center(), vec2(width, 4.0));
    ui.painter().rect_filled(bar, 2.0, look::LEVEL_GROUND);
    let at = pos2(
        bar.left() + bar.width() * part.clamp(0.0, 1.0),
        bar.center().y,
    );
    let played = Rect::from_min_max(bar.min, pos2(at.x, bar.bottom()));
    ui.painter().rect_filled(played, 2.0, look::GREEN);
    ui.painter().circle_filled(at, 5.0, look::GREEN);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let pointer = response.interact_pointer_pos()?;
    (response.clicked() || response.dragged())
        .then(|| ((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0))
}

/// Wraps, for whole sentences.
pub fn sentence(ui: &mut Ui, text: impl Words, color: Color32) {
    let galley = ui.painter().layout(
        text.to_string(),
        look::body(12.0),
        color,
        ui.available_width(),
    );
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
}

/// As wide as nine hours, so nothing beside it moves while the digits change.
pub fn time(ui: &mut Ui, time: Duration, size: f32) {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let text = format!("{hours}:{minutes:02}:{seconds:02}");
    let widest = ui
        .painter()
        .layout_no_wrap("0:00:00".into(), look::serif(size), look::TEXT);
    let (rect, _) = ui.allocate_exact_size(widest.size() + vec2(2.0, 0.0), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        text,
        look::serif(size),
        look::TEXT,
    );
}

#[derive(Clone, Copy)]
pub enum Paint {
    Green,
    Red,
    /// For everything that is not the main act.
    Plain,
}

pub fn button(ui: &mut Ui, label: Button, size: Vec2, font: FontId, paint: Paint) -> bool {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    let fill = match (enabled, paint, response.hovered()) {
        (false, _, _) => look::DISABLED,
        (true, Paint::Green, false) => look::GREEN,
        (true, Paint::Green, true) => look::GREEN_HOVER,
        (true, Paint::Red, false) => look::RED,
        (true, Paint::Red, true) => look::RED_HOVER,
        (true, Paint::Plain, false) => look::GROUND,
        (true, Paint::Plain, true) => look::TITLE_BAR,
    };
    let (ink, edge) = match paint {
        Paint::Plain => (look::TEXT, look::LINE),
        Paint::Green | Paint::Red => (look::ON_COLOR, fill),
    };
    ui.painter().rect(
        rect,
        look::BUTTON_RADIUS,
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, &label, font, ink);
    described(response, label.text(), enabled).clicked()
}

#[derive(Clone, Copy)]
pub enum Icon {
    Play,
    Pause,
    More,
    Settings,
    Close,
    Minimize,
    /// From the strip back to the window.
    Expand,
    /// From the window to the strip.
    Shrink,
}

pub fn icon(ui: &mut Ui, icon: Icon, label: Button) -> bool {
    icon_response(ui, icon, label).clicked()
}

pub fn icon_response(ui: &mut Ui, icon: Icon, label: Button) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let color = if response.hovered() {
        look::TEXT
    } else {
        look::QUIET_TEXT
    };
    let line = |from: (f32, f32), to: (f32, f32)| {
        let at = |(x, y)| rect.center() + vec2(x, y);
        ui.painter()
            .line_segment([at(from), at(to)], Stroke::new(1.4, color));
    };
    match icon {
        Icon::Play => {
            let corners = [(-4.0, -6.0), (6.0, 0.0), (-4.0, 6.0)];
            let corners = corners.map(|(x, y)| rect.center() + vec2(x, y));
            let shape = Shape::convex_polygon(corners.into(), color, Stroke::NONE);
            ui.painter().add(shape);
        }
        Icon::Pause => {
            for x in [-3.5, 3.5] {
                let bar = Rect::from_center_size(rect.center() + vec2(x, 0.0), vec2(3.5, 12.0));
                ui.painter().rect_filled(bar, 1.0, color);
            }
        }
        Icon::More => {
            for x in [-5.0, 0.0, 5.0] {
                ui.painter()
                    .circle_filled(rect.center() + vec2(x, 0.0), 1.6, color);
            }
        }
        Icon::Settings => {
            for (y, knob) in [(-4.0, 2.0), (0.0, -2.0), (4.0, 1.0)] {
                line((-5.0, y), (5.0, y));
                let center = rect.center() + vec2(knob, y);
                ui.painter().circle_filled(center, 1.9, color);
            }
        }
        Icon::Close => {
            line((-4.0, -4.0), (4.0, 4.0));
            line((-4.0, 4.0), (4.0, -4.0));
        }
        Icon::Minimize => line((-4.5, 3.0), (4.5, 3.0)),
        Icon::Expand => {
            line((-4.5, 4.5), (4.5, -4.5));
            line((0.5, -4.5), (4.5, -4.5));
            line((4.5, -4.5), (4.5, -0.5));
            line((-4.5, 0.5), (-4.5, 4.5));
            line((-4.5, 4.5), (-0.5, 4.5));
        }
        Icon::Shrink => {
            let strip = Rect::from_center_size(rect.center(), vec2(12.0, 6.0));
            ui.painter()
                .rect_stroke(strip, 3.0, Stroke::new(1.4, color), StrokeKind::Middle);
        }
    }
    described(response.on_hover_text(label.text()), label.text(), true)
}

fn described(response: Response, label: &str, enabled: bool) -> Response {
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn dot(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, look::RED);
}

/// The level of one track.
pub fn level(ui: &mut Ui, peak: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    let bar = Rect::from_center_size(rect.center(), vec2(width, look::LEVEL_HEIGHT));
    let round = look::LEVEL_HEIGHT / 2.0;
    ui.painter().rect_filled(bar, round, look::LEVEL_GROUND);
    let filled = bar.width() * loudness(peak);
    if filled >= 1.0 {
        let filled = Rect::from_min_size(bar.min, vec2(filled, bar.height()));
        ui.painter().rect_filled(filled, round, look::GREEN);
    }
}

/// Stands where the level would be while nothing comes from a track that should have sound.
pub fn silent(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 18.0), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        words::SILENT.text(),
        look::bold(12.0),
        look::RED,
    );
}

/// 60 dB of range, so that quiet speech is visible.
fn loudness(peak: f32) -> f32 {
    (1.0 + 20.0 * peak.max(1e-6).log10() / 60.0).clamp(0.0, 1.0)
}

/// Lets the whole of `rect` move the window. Call it before the buttons on top of it.
pub fn drag_window(ui: &Ui, rect: Rect) {
    let response = ui.interact(rect, ui.scope_id().with("drag"), Sense::drag());
    if response.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

pub fn title(ui: &mut Ui, rect: Rect, name: &str) {
    let mut round = eframe::egui::CornerRadius::same(look::WINDOW_RADIUS);
    (round.sw, round.se) = (0, 0);
    ui.painter().rect_filled(rect, round, look::TITLE_BAR);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0, look::LINE),
    );
    ui.painter().text(
        pos2(rect.left() + f32::from(look::MARGIN), rect.center().y),
        Align2::LEFT_CENTER,
        name,
        look::serif(14.0),
        look::TEXT,
    );
}
