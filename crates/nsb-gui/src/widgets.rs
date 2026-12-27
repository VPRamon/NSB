// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Small controls shared by several views.

use crate::theme::{self, palette, stroke};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, Id, Key, Rect, Response, RichText, Sense, Shape, StrokeKind,
    TextEdit, Ui, Vec2,
};
use eframe::emath::GuiRounding;

#[derive(Clone, Default)]
struct Draft {
    text: String,
    error: Option<String>,
}

/// Space between the edge of a text field and its text.
pub const FIELD_MARGIN: Vec2 = vec2(6.0, 3.0);

/// Text field that commits a parsed value on Enter or when it loses focus.
///
/// Until then the draft lives in the field; rejected text stays there with the
/// reason next to it, and Escape returns to the current value.
pub fn value_field<T>(
    ui: &mut Ui,
    id: &str,
    current: &str,
    width: f32,
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> (Response, Option<T>) {
    let id = Id::unique(id);
    let draft: Option<Draft> = ui.data(|data| data.get_temp(id));
    let mut text = draft
        .as_ref()
        .map_or_else(|| current.to_owned(), |draft| draft.text.clone());
    let response = text_edit(
        ui,
        TextEdit::singleline(&mut text)
            .id(id)
            .font(egui::TextStyle::Monospace)
            .desired_width(width + 2.0 * FIELD_MARGIN.x),
    );
    select_all_on_focus(ui, &response);
    let mut draft = if response.changed() {
        Some(Draft { text, error: None })
    } else {
        draft
    };
    let mut committed = None;
    if response.lost_focus() {
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            draft = None;
        } else if let Some(pending) = &mut draft {
            match parse(&pending.text) {
                Ok(value) => {
                    committed = Some(value);
                    draft = None;
                }
                Err(message) => pending.error = Some(message),
            }
        }
    }
    if let Some(message) = draft.as_ref().and_then(|draft| draft.error.as_ref()) {
        let color = palette(ui).error;
        ui.painter()
            .rect_stroke(response.rect, 4.0, stroke(1.5, color), StrokeKind::Inside);
        response.show_tooltip_text(RichText::new(message).color(color));
    }
    ui.data_mut(|data| {
        if let Some(draft) = draft {
            data.insert_temp(id, draft);
        } else {
            data.remove_temp::<Draft>(id);
        }
    });
    (response, committed)
}

/// Typing into a field that was just entered replaces its value. The selection
/// waits for the button release, because a held button drags its own.
fn select_all_on_focus(ui: &Ui, response: &Response) {
    let pending = response.id.with("select-all");
    if response.gained_focus() {
        ui.data_mut(|data| data.insert_temp(pending, true));
    }
    let waiting = ui.data(|data| data.get_temp(pending).unwrap_or(false));
    if !waiting || ui.input(|input| input.pointer.any_down()) {
        return;
    }
    ui.data_mut(|data| data.remove_temp::<bool>(pending));
    if let Some(mut state) = TextEditState::load(ui.ctx(), response.id) {
        let dragged = state
            .cursor
            .char_range()
            .is_some_and(|range| !range.is_empty());
        if !dragged {
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(usize::MAX),
            )));
            state.store(ui.ctx(), response.id);
            ui.ctx().request_repaint();
        }
    }
}

/// Text field whose selected text stays legible.
///
/// Selected buttons invert to ink on surface, but egui keeps the text colour
/// of a selection inside a field, so that background has to be a mid grey.
pub fn text_edit(ui: &mut Ui, edit: TextEdit<'_>) -> Response {
    ui.scope(|ui| {
        ui.visuals_mut().selection.bg_fill = palette(ui).hatch;
        ui.add(edit.margin(FIELD_MARGIN))
    })
    .inner
}

/// Button that opens a menu, with a chevron the bundled fonts lack.
pub fn menu_button(ui: &mut Ui, text: &str) -> Response {
    let color = palette(ui).ink;
    let response = ui.add(
        egui::Button::new(text)
            .right_text(RichText::new("   "))
            .truncate(),
    );
    let center = pos2(response.rect.right() - 12.0, response.rect.center().y);
    chevron(ui, center, vec2(0.0, 1.0), color);
    response
}

/// Square button with a chevron pointing left or right.
pub fn step_button(ui: &mut Ui, forward: bool) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(theme::CONTROL_HEIGHT), Sense::click());
    let style = ui.style().interact(&response);
    ui.painter()
        .rect_filled(rect, style.corner_radius, style.weak_bg_fill);
    let direction = vec2(if forward { 1.0 } else { -1.0 }, 0.0);
    chevron(ui, rect.center(), direction, palette(ui).ink);
    response
}

fn chevron(ui: &Ui, center: egui::Pos2, direction: egui::Vec2, color: Color32) {
    let across = direction.rot90() * 3.5;
    let along = direction * 1.75;
    ui.painter().add(Shape::line(
        vec![
            center - along + across,
            center + along,
            center - along - across,
        ],
        stroke(1.5, color),
    ));
}

/// Two or more exclusive choices side by side.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    selected: T,
    choices: &[(T, &str)],
) -> Option<T> {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        choices
            .iter()
            .filter(|(value, label)| {
                ui.selectable_label(*value == selected, *label).clicked() && *value != selected
            })
            .map(|(value, _)| *value)
            .last()
    })
    .inner
}

/// Diagonal lines over `rect`, clipped to it: "no value here".
pub fn hatch(painter: &egui::Painter, rect: Rect, color: Color32) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    painter.extend(hatch_lines(rect).map(|points| Shape::line_segment(points, stroke(1.0, color))));
}

/// 45° segments that cover `rect`; they extend past its left and right edges.
fn hatch_lines(rect: Rect) -> impl Iterator<Item = [egui::Pos2; 2]> {
    const SPACING: f32 = 7.0;
    // Anchored to the screen, so neighbouring hatched areas line up.
    let first = ((rect.left() - rect.height()) / SPACING).floor() as i32;
    let last = (rect.right() / SPACING).ceil() as i32;
    (first..=last).map(move |index| {
        let x = index as f32 * SPACING;
        [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())]
    })
}

/// Text with a background, so it stays readable over marks.
pub fn plate(ui: &Ui, painter: &egui::Painter, at: egui::Pos2, anchor: Align2, text: &str) -> Rect {
    let colors = palette(ui);
    let galley = painter.layout_no_wrap(text.to_owned(), theme::small(), colors.ink);
    let rect = anchor
        .anchor_size(at, galley.size() + vec2(8.0, 4.0))
        .round_to_pixels(ui.pixels_per_point());
    painter.rect_filled(rect, 3.0, colors.surface);
    painter.galley(rect.min + vec2(4.0, 2.0), galley, colors.ink);
    rect
}

/// A [`plate`] next to a mark, on the side of the drawing with more room.
pub fn plate_beside(ui: &Ui, painter: &egui::Painter, mark: egui::Pos2, gap: f32, text: &str) {
    let (side, anchor) = if mark.x > painter.clip_rect().center().x {
        (-gap, Align2::RIGHT_CENTER)
    } else {
        (gap, Align2::LEFT_CENTER)
    };
    plate(ui, painter, mark + vec2(side, 0.0), anchor, text);
}

/// Left-aligned secondary name with a right-aligned value in the same row.
pub fn fact(ui: &mut Ui, name: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(name)
                .font(theme::small())
                .color(palette(ui).ink_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).font(theme::small_mono()));
        });
    });
}
