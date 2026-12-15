//! Lightweight native single-line text input for GPUI 0.3.
//!
//! Logical-order editing state (byte cursor + selection range)
//! over a UTF-8 string, so Arabic and mixed RTL/LTR text edit
//! correctly while GPUI's text shaping handles visual order.
//! Rendering right-aligns when the content is RTL-dominant and
//! highlights active keyboard selections.

use std::ops::Range;

use gpui::{
    ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, SharedString,
    Window, div, prelude::*, px,
};

use crate::theme::{RADIUS_SM, SP_LG, SP_SM, TEXT_BASE, Theme};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextInputEvent {
    Submit(String),
    Changed(String),
}

pub struct TextInput {
    focus_handle: FocusHandle,
    placeholder: SharedString,
    content: String,
    /// Byte offset of the cursor, always on a char boundary.
    cursor: usize,
    /// Selected byte range; empty means no selection.
    selection: Range<usize>,
    /// True for YouTube's split search bar (rounded left only).
    split_left: bool,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn new(
        placeholder: impl Into<SharedString>,
        initial: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let content = initial.into();
        let cursor = content.len();
        Self {
            focus_handle: cx.focus_handle(),
            placeholder: placeholder.into(),
            content,
            cursor,
            selection: cursor..cursor,
            split_left: false,
        }
    }

    /// Style as the left half of YouTube's split pill search bar.
    pub fn with_split_left(mut self) -> Self {
        self.split_left = true;
        self
    }

    pub fn value(&self) -> &str {
        &self.content
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        self.content = value.into();
        self.cursor = self.content.len();
        self.collapse_selection();
        cx.notify();
    }

    fn emit_changed(&self, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Changed(self.content.clone()));
    }

    fn collapse_selection(&mut self) {
        self.selection = self.cursor..self.cursor;
    }

    fn delete_selection(&mut self) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        let range = self.selection.clone();
        self.content.replace_range(range.clone(), "");
        self.cursor = range.start;
        self.collapse_selection();
        true
    }

    fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        self.delete_selection();
        self.content.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        self.collapse_selection();
        self.emit_changed(cx);
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content[..offset]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content[offset..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| offset + index)
            .unwrap_or(self.content.len())
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let command = modifiers.control || modifiers.platform;
        match keystroke.key.as_str() {
            "enter" => {
                cx.emit(TextInputEvent::Submit(self.content.clone()));
            }
            "backspace" => {
                if !self.delete_selection() && self.cursor > 0 {
                    let previous = self.previous_boundary(self.cursor);
                    self.content.replace_range(previous..self.cursor, "");
                    self.cursor = previous;
                    self.collapse_selection();
                }
                self.emit_changed(cx);
            }
            "delete" => {
                if !self.delete_selection() && self.cursor < self.content.len() {
                    let next = self.next_boundary(self.cursor);
                    self.content.replace_range(self.cursor..next, "");
                    self.collapse_selection();
                }
                self.emit_changed(cx);
            }
            "left" => {
                if modifiers.shift {
                    let anchor = if self.selection.is_empty() {
                        self.cursor
                    } else {
                        self.selection.end
                    };
                    let start = self.previous_boundary(self.selection.start);
                    self.selection = start..anchor;
                    self.cursor = start;
                } else if !self.selection.is_empty() {
                    self.cursor = self.selection.start;
                    self.collapse_selection();
                } else {
                    self.cursor = self.previous_boundary(self.cursor);
                    self.collapse_selection();
                }
            }
            "right" => {
                if modifiers.shift {
                    let anchor = if self.selection.is_empty() {
                        self.cursor
                    } else {
                        self.selection.start
                    };
                    let end = self.next_boundary(self.selection.end);
                    self.selection = anchor..end;
                    self.cursor = end;
                } else if !self.selection.is_empty() {
                    self.cursor = self.selection.end;
                    self.collapse_selection();
                } else {
                    self.cursor = self.next_boundary(self.cursor);
                    self.collapse_selection();
                }
            }
            "home" => {
                if modifiers.shift {
                    let anchor = if self.selection.is_empty() {
                        self.cursor
                    } else {
                        self.selection.end
                    };
                    self.selection = 0..anchor;
                    self.cursor = 0;
                } else {
                    self.cursor = 0;
                    self.collapse_selection();
                }
            }
            "end" => {
                if modifiers.shift {
                    let anchor = if self.selection.is_empty() {
                        self.cursor
                    } else {
                        self.selection.start
                    };
                    self.selection = anchor..self.content.len();
                    self.cursor = self.content.len();
                } else {
                    self.cursor = self.content.len();
                    self.collapse_selection();
                }
            }
            "a" if command => {
                self.selection = 0..self.content.len();
                self.cursor = self.content.len();
            }
            "c" if command => {
                if !self.selection.is_empty() {
                    let text = self.content[self.selection.clone()].to_string();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            "x" if command => {
                if !self.selection.is_empty() {
                    let text = self.content[self.selection.clone()].to_string();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.delete_selection();
                    self.emit_changed(cx);
                }
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.insert_text(&text.replace(['\n', '\r'], " "), cx);
                }
            }
            _ => {
                if !command
                    && !modifiers.alt
                    && let Some(text) = &keystroke.key_char
                {
                    self.insert_text(text, cx);
                }
            }
        }
        cx.notify();
    }

    fn is_rtl_dominant(&self) -> bool {
        let rtl = self
            .content
            .chars()
            .filter(|ch| {
                matches!(
                    *ch,
                    '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
                )
            })
            .count();
        let ltr = self
            .content
            .chars()
            .filter(|ch| ch.is_ascii_alphabetic())
            .count();
        rtl > ltr
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let focused = self.focus_handle.is_focused(window);
        let rtl = self.is_rtl_dominant();
        let has_selection = focused && !self.selection.is_empty();

        let inner = if self.content.is_empty() {
            div()
                .w_full()
                .text_color(theme.text_muted)
                .child(self.placeholder.clone())
                .into_any_element()
        } else if has_selection {
            let before = self.content[..self.selection.start].to_string();
            let selected = self.content[self.selection.clone()].to_string();
            let after = self.content[self.selection.end..].to_string();
            div()
                .flex()
                .items_center()
                .w_full()
                .when(rtl, |el| el.justify_end())
                .child(before)
                .child(
                    div()
                        .bg(theme.primary.alpha(0.32))
                        .rounded(px(2.))
                        .child(selected),
                )
                .child(after)
                .into_any_element()
        } else {
            let mut text = self.content.clone();
            if focused {
                text.insert(self.cursor, '|');
            }
            div()
                .w_full()
                .when(rtl, |el| el.text_right())
                .child(text)
                .into_any_element()
        };

        let mut container = div()
            .id("text-input")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|input, _event, window, cx| {
                    cx.stop_propagation();
                    window.focus(&input.focus_handle, cx);
                }),
            )
            .flex()
            .items_center()
            .w_full()
            .h(px(40.))
            .px(px(SP_LG))
            .bg(theme.input)
            .border_1()
            .border_color(if focused {
                theme.secondary
            } else {
                theme.border
            })
            .text_size(px(TEXT_BASE))
            .text_color(theme.text_primary)
            .overflow_hidden()
            .child(inner);

        if self.split_left {
            container = container.rounded_l(px(999.));
        } else {
            container = container.rounded(px(RADIUS_SM));
        }
        let _ = SP_SM;
        container
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rtl_detection_ranges_cover_arabic() {
        let arabic = "مرحبا";
        assert!(
            arabic
                .chars()
                .all(|ch| matches!(ch, '\u{0590}'..='\u{08FF}'))
        );
    }
}
