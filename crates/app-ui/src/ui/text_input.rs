//! Lightweight native GPUI single-line text input primitive.
//!
//! Built directly on `gpui` 0.3.0 with zero external widget dependencies.

use gpui::{
    App, Context, CursorStyle, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    SharedString, Window, div, prelude::*, px,
};

use crate::theme::{RADIUS_SM, SP_MD, SP_SM, TEXT_SM, Theme};

/// Events emitted by `TextInput`.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum TextInputEvent {
    Submit(String),
    Changed(String),
}

/// Reusable single-line text input entity.
pub struct TextInput {
    focus_handle: FocusHandle,
    value: String,
    placeholder: SharedString,
    cursor: usize,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, initial: impl Into<String>, cx: &mut Context<Self>) -> Self {
        let value = initial.into();
        let cursor = value.len();
        Self {
            focus_handle: cx.focus_handle(),
            value,
            placeholder: placeholder.into(),
            cursor,
        }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        self.value = next.into();
        self.cursor = self.value.len();
        cx.notify();
    }

    fn prev_char_boundary(&self, idx: usize) -> usize {
        if idx == 0 {
            return 0;
        }
        let mut i = idx - 1;
        while i > 0 && !self.value.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn next_char_boundary(&self, idx: usize) -> usize {
        if idx >= self.value.len() {
            return self.value.len();
        }
        let mut i = idx + 1;
        while i < self.value.len() && !self.value.is_char_boundary(i) {
            i += 1;
        }
        i
    }

    fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let clean = text.replace(['\r', '\n'], " ");
        self.value.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        cx.emit(TextInputEvent::Changed(self.value.clone()));
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let cmd_or_ctrl = mods.control || mods.platform;

        if cmd_or_ctrl {
            match key {
                "v" => {
                    if let Some(clip) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.insert_text(&clip, cx);
                    }
                    return;
                }
                "u" | "k" => {
                    self.value.clear();
                    self.cursor = 0;
                    cx.emit(TextInputEvent::Changed(String::new()));
                    cx.notify();
                    return;
                }
                _ => return,
            }
        }

        match key {
            "enter" => {
                cx.emit(TextInputEvent::Submit(self.value.clone()));
            }
            "backspace" => {
                if self.cursor > 0 {
                    let prev = self.prev_char_boundary(self.cursor);
                    self.value.drain(prev..self.cursor);
                    self.cursor = prev;
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                }
            }
            "delete" => {
                if self.cursor < self.value.len() {
                    let next = self.next_char_boundary(self.cursor);
                    self.value.drain(self.cursor..next);
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                }
            }
            "left" => {
                self.cursor = self.prev_char_boundary(self.cursor);
                cx.notify();
            }
            "right" => {
                self.cursor = self.next_char_boundary(self.cursor);
                cx.notify();
            }
            "home" => {
                self.cursor = 0;
                cx.notify();
            }
            "end" => {
                self.cursor = self.value.len();
                cx.notify();
            }
            "space" => {
                self.insert_text(" ", cx);
            }
            _ => {
                if let Some(ref ch) = event.keystroke.key_char {
                    if !ch.chars().any(|c| c.is_control()) {
                        self.insert_text(ch, cx);
                    }
                }
            }
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let focused = self.focus_handle.is_focused(window);
        let border_color = if focused { theme.accent } else { theme.border };

        let before = self.value[..self.cursor].to_string();
        let after = self.value[self.cursor..].to_string();
        let is_empty = self.value.is_empty();

        div()
            .id("text-input")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }),
            )
            .flex()
            .items_center()
            .flex_1()
            .h(px(34.0))
            .px(px(SP_MD))
            .py(px(SP_SM - 2.0))
            .bg(theme.input_bg)
            .border_1()
            .border_color(border_color)
            .rounded(px(RADIUS_SM))
            .cursor(CursorStyle::IBeam)
            .overflow_hidden()
            .text_size(px(TEXT_SM + 1.0))
            .child(if is_empty && !focused {
                div()
                    .text_color(theme.text_muted)
                    .child(self.placeholder.clone())
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .text_color(theme.text_primary)
                    .child(before)
                    .when(focused, |el| {
                        el.child(
                            div()
                                .w(px(1.5))
                                .h(px(15.0))
                                .bg(theme.accent),
                        )
                    })
                    .child(after)
                    .when(is_empty && focused, |el| {
                        el.child(
                            div()
                                .ml(px(2.0))
                                .text_color(theme.text_muted)
                                .child(self.placeholder.clone()),
                        )
                    })
                    .into_any_element()
            })
    }
}
