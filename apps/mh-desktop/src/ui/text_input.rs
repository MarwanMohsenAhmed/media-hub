//! Lightweight native GPUI single-line text input primitive with mouse & keyboard selection.
//!
//! Built directly on `gpui` 0.3.0 with zero external widget dependencies.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, Pixels, ShapedLine, SharedString, TextRun, Window, canvas, div,
    point, prelude::*, px, size,
};

use crate::theme::{RADIUS_SM, SP_MD, SP_SM, TEXT_SM, Theme};

/// Display-only BiDi wrappers:
/// - RLE (U+202B) establishes an RTL embedding level for `shape_line`.
/// - RLM (U+200F) before PDF (U+202C) anchors trailing spaces inside the RTL run so UBA Rule L1
///   does not reset them to the LTR paragraph level.
const RTL_PREFIX: &str = "\u{202B}";
const RTL_SUFFIX: &str = "\u{200F}\u{202C}";

/// Events emitted by `TextInput`.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum TextInputEvent {
    Submit(String),
    Changed(String),
}

#[derive(Clone, Copy, Debug)]
struct VisualCluster {
    byte_start: usize,
    byte_end: usize,
    left_x: Pixels,
    right_x: Pixels,
    is_rtl: bool,
}

/// Reusable single-line text input entity supporting cursor navigation, mouse drag selection,
/// double/triple-click selection, BiDi Arabic/number editing, and clipboard shortcuts.
pub struct TextInput {
    focus_handle: FocusHandle,
    value: String,
    placeholder: SharedString,
    cursor: usize,
    selection_anchor: Option<usize>,
    is_dragging: bool,
    last_text_x: Rc<Cell<Pixels>>,
    scroll_x: Rc<Cell<Pixels>>,
    last_clusters: Vec<VisualCluster>,
    last_line_width: Pixels,
    split_left: bool,
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn new(
        placeholder: impl Into<SharedString>,
        initial: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let value = initial.into();
        let cursor = value.len();
        Self {
            focus_handle: cx.focus_handle(),
            value,
            placeholder: placeholder.into(),
            cursor,
            selection_anchor: None,
            is_dragging: false,
            last_text_x: Rc::new(Cell::new(px(0.0))),
            scroll_x: Rc::new(Cell::new(px(0.0))),
            last_clusters: Vec::new(),
            last_line_width: px(0.0),
            split_left: false,
        }
    }

    /// Render as the left half of a split pill (search bar).
    pub fn with_split_left(mut self) -> Self {
        self.split_left = true;
        self
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.set_value("", cx);
        cx.emit(TextInputEvent::Changed(String::new()));
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, next: impl Into<String>, cx: &mut Context<Self>) {
        self.value = next.into();
        self.cursor = self.value.len();
        self.selection_anchor = None;
        self.last_clusters.clear();
        cx.notify();
    }

    fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        if anchor == self.cursor {
            None
        } else if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection_range()?;
        self.value.get(start..end)
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            return false;
        };
        self.value.drain(start..end);
        self.cursor = start;
        self.selection_anchor = None;
        true
    }

    fn set_cursor_with_shift(&mut self, next: usize, shift: bool) {
        let clamped = next.min(self.value.len());
        if shift {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
            self.cursor = clamped;
        } else {
            self.selection_anchor = None;
            self.cursor = clamped;
        }
    }

    fn prev_char_boundary(&self, idx: usize) -> usize {
        if idx == 0 {
            return 0;
        }
        let mut i = idx.min(self.value.len()) - 1;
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

    fn word_bounds_at(&self, idx: usize) -> (usize, usize) {
        if self.value.is_empty() {
            return (0, 0);
        }
        let idx = idx.min(self.value.len());
        let is_word_char = |c: char| {
            c.is_alphanumeric()
                || c == '_'
                || c == '-'
                || matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}')
        };

        let mut start = idx;
        while start > 0 {
            let prev = self.prev_char_boundary(start);
            let ch = self.value[prev..start].chars().next().unwrap_or(' ');
            if !is_word_char(ch) {
                break;
            }
            start = prev;
        }

        let mut end = idx;
        while end < self.value.len() {
            let next = self.next_char_boundary(end);
            let ch = self.value[end..next].chars().next().unwrap_or(' ');
            if !is_word_char(ch) {
                break;
            }
            end = next;
        }

        if start == end && idx < self.value.len() {
            (idx, self.next_char_boundary(idx))
        } else {
            (start, end)
        }
    }

    /// Strong RTL letters/marks (excludes Arabic-Indic & Persian digits, which lay out LTR).
    fn is_rtl_char(ch: char) -> bool {
        matches!(
            ch as u32,
            0x0590..=0x05FF
                | 0x0600..=0x065F
                | 0x066E..=0x06EF
                | 0x06FA..=0x077F
                | 0x08A0..=0x08FF
                | 0xFB50..=0xFDFF
                | 0xFE70..=0xFEFF
        )
    }

    /// Characters that lay out LTR inside an RTL paragraph (Latin, Western digits, Arabic-Indic digits).
    fn is_ltr_or_digit_char(ch: char) -> bool {
        ch.is_ascii_alphanumeric()
            || matches!(ch as u32, 0x0660..=0x0669 | 0x06F0..=0x06F9)
            || (ch.is_alphabetic() && !Self::is_rtl_char(ch))
    }

    /// Paragraph base direction by first strong directional letter (UBA Rules P2/P3).
    fn is_rtl_text(text: &str) -> bool {
        for ch in text.chars() {
            if Self::is_rtl_char(ch) {
                return true;
            }
            if ch.is_alphabetic() {
                return false;
            }
        }
        false
    }

    fn cluster_direction(
        text: &str,
        byte_start: usize,
        byte_end: usize,
        visual_raw: &[(usize, usize, Pixels)],
        vis_idx: usize,
        para_rtl: bool,
    ) -> bool {
        if let Some(slice) = text.get(byte_start..byte_end) {
            for ch in slice.chars() {
                if Self::is_rtl_char(ch) {
                    return true;
                }
                if Self::is_ltr_or_digit_char(ch) {
                    return false;
                }
            }
        }
        // Neutral cluster (spaces, punctuation, decimal separators): infer from visual neighbors.
        if vis_idx > 0 {
            let (l_start, l_end, _) = visual_raw[vis_idx - 1];
            if l_start == byte_end {
                return true;
            }
            if l_end == byte_start {
                return false;
            }
        }
        if vis_idx + 1 < visual_raw.len() {
            let (r_start, r_end, _) = visual_raw[vis_idx + 1];
            if r_end == byte_start {
                return true;
            }
            if r_start == byte_end {
                return false;
            }
        }
        para_rtl
    }

    fn build_visual_clusters(
        text: &str,
        shaped: &ShapedLine,
        prefix_len: usize,
        para_rtl: bool,
    ) -> Vec<VisualCluster> {
        let text_len = text.len();
        if text_len == 0 {
            return Vec::new();
        }

        // 1. Group glyphs by logical byte index (collapses diacritics and multi-glyph ligatures).
        let mut by_index: BTreeMap<usize, Pixels> = BTreeMap::new();
        for run in &shaped.runs {
            for g in &run.glyphs {
                if g.index < prefix_len || g.index >= prefix_len + text_len {
                    continue;
                }
                let idx = g.index - prefix_len;
                if !text.is_char_boundary(idx) {
                    continue;
                }
                by_index
                    .entry(idx)
                    .and_modify(|x| {
                        if g.position.x < *x {
                            *x = g.position.x;
                        }
                    })
                    .or_insert(g.position.x);
            }
        }

        if by_index.is_empty() {
            return Vec::new();
        }

        // 2. Pair each cluster with its logical end byte.
        let logical_keys: Vec<usize> = by_index.keys().copied().collect();
        let mut raw: Vec<(usize, usize, Pixels)> = Vec::with_capacity(logical_keys.len());
        for (i, &start) in logical_keys.iter().enumerate() {
            let end = logical_keys.get(i + 1).copied().unwrap_or(text_len);
            raw.push((start, end, by_index[&start]));
        }

        // 3. Sort visually left-to-right across all font-fallback runs.
        raw.sort_by(|a, b| {
            a.2.partial_cmp(&b.2)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    if para_rtl {
                        b.0.cmp(&a.0)
                    } else {
                        a.0.cmp(&b.0)
                    }
                })
        });

        // 4. Derive right_x from the next visual cluster and determine per-cluster direction.
        let mut clusters = Vec::with_capacity(raw.len());
        for (i, &(byte_start, byte_end, left_x)) in raw.iter().enumerate() {
            let right_x = raw
                .get(i + 1)
                .map(|next| next.2)
                .unwrap_or(shaped.width)
                .max(left_x);
            let is_rtl = Self::cluster_direction(text, byte_start, byte_end, &raw, i, para_rtl);
            clusters.push(VisualCluster {
                byte_start,
                byte_end,
                left_x,
                right_x,
                is_rtl,
            });
        }
        clusters
    }

    fn cluster_x_for_index(&self, c: VisualCluster, index: usize) -> Pixels {
        let width = c.right_x - c.left_x;
        if index <= c.byte_start {
            if c.is_rtl { c.right_x } else { c.left_x }
        } else if index >= c.byte_end {
            if c.is_rtl { c.left_x } else { c.right_x }
        } else {
            // Interpolate inside multi-codepoint clusters (e.g. Arabic "لا" ligature).
            let total = self.value[c.byte_start..c.byte_end].chars().count().max(1) as f32;
            let offset = self.value[c.byte_start..index].chars().count() as f32;
            let t = (offset / total).clamp(0.0, 1.0);
            if c.is_rtl {
                c.right_x - width * t
            } else {
                c.left_x + width * t
            }
        }
    }

    fn x_for_index_visual(
        &self,
        clusters: &[VisualCluster],
        line_w: Pixels,
        index: usize,
        para_rtl: bool,
    ) -> Pixels {
        if clusters.is_empty() {
            return px(0.0);
        }
        let index = index.min(self.value.len());

        // 1. Inside a ligature / multi-codepoint cluster.
        if let Some(&c) = clusters
            .iter()
            .find(|c| index > c.byte_start && index < c.byte_end)
        {
            return self.cluster_x_for_index(c, index);
        }

        // 2. Logical end of text: trailing edge of the logically last cluster (handles trailing digits).
        if index >= self.value.len() {
            if let Some(&last) = clusters.iter().max_by_key(|c| c.byte_end) {
                return self.cluster_x_for_index(last, index);
            }
            return if para_rtl { px(0.0) } else { line_w };
        }

        // 3. Leading edge of the cluster starting at `index`.
        if let Some(&c) = clusters.iter().find(|c| c.byte_start == index) {
            return self.cluster_x_for_index(c, index);
        }

        // 4. Fallback: trailing edge of the cluster ending at `index`.
        if let Some(&c) = clusters.iter().find(|c| c.byte_end == index) {
            return self.cluster_x_for_index(c, index);
        }

        if para_rtl { px(0.0) } else { line_w }
    }

    fn selection_rects(
        &self,
        clusters: &[VisualCluster],
        start: usize,
        end: usize,
    ) -> Vec<(Pixels, Pixels)> {
        let mut spans: Vec<(Pixels, Pixels)> = Vec::new();
        for &c in clusters {
            let ov_start = start.max(c.byte_start);
            let ov_end = end.min(c.byte_end);
            if ov_start >= ov_end {
                continue;
            }
            let x1 = self.cluster_x_for_index(c, ov_start);
            let x2 = self.cluster_x_for_index(c, ov_end);
            let (lx, rx) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
            if let Some(last) = spans.last_mut()
                && lx <= last.1 + px(0.5) {
                    last.1 = last.1.max(rx);
                    continue;
                }
            spans.push((lx, rx));
        }
        spans
    }

    fn index_for_mouse_x(&self, window_x: Pixels) -> usize {
        if self.value.is_empty() || self.last_clusters.is_empty() {
            return 0;
        }
        let rel_x = window_x - self.last_text_x.get();
        let para_rtl = Self::is_rtl_text(&self.value);

        if rel_x <= px(0.0) {
            return if para_rtl { self.value.len() } else { 0 };
        }
        if rel_x >= self.last_line_width {
            return if para_rtl { 0 } else { self.value.len() };
        }

        let cluster = self
            .last_clusters
            .iter()
            .copied()
            .find(|c| rel_x >= c.left_x && rel_x <= c.right_x)
            .or_else(|| {
                self.last_clusters.iter().copied().min_by(|a, b| {
                    let da = ((a.left_x + a.right_x) * 0.5 - rel_x).abs();
                    let db = ((b.left_x + b.right_x) * 0.5 - rel_x).abs();
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
            });

        let Some(c) = cluster else {
            return self.value.len();
        };

        let mid = (c.left_x + c.right_x) * 0.5;
        let idx = if c.is_rtl {
            if rel_x < mid {
                c.byte_end
            } else {
                c.byte_start
            }
        } else if rel_x < mid {
            c.byte_start
        } else {
            c.byte_end
        };

        idx.min(self.value.len())
    }

    fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.delete_selection();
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
        // Exclude AltGr (Ctrl+Alt on Windows/Linux) so international keyboard chars are not dropped.
        let cmd_or_ctrl = (mods.control || mods.platform) && !mods.alt;

        if cmd_or_ctrl {
            match key {
                "a" | "ش" => {
                    self.selection_anchor = Some(0);
                    self.cursor = self.value.len();
                    cx.notify();
                    return;
                }
                "c" | "ؤ" => {
                    if let Some(sel) = self.selected_text() {
                        cx.write_to_clipboard(ClipboardItem::new_string(sel.to_string()));
                    }
                    return;
                }
                "x" | "ئ" => {
                    if let Some(sel) = self.selected_text() {
                        cx.write_to_clipboard(ClipboardItem::new_string(sel.to_string()));
                        self.delete_selection();
                        cx.emit(TextInputEvent::Changed(self.value.clone()));
                        cx.notify();
                    }
                    return;
                }
                "v" | "ر" => {
                    if let Some(clip) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.insert_text(&clip, cx);
                    }
                    return;
                }
                "u" | "k" => {
                    self.value.clear();
                    self.cursor = 0;
                    self.selection_anchor = None;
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
                if self.delete_selection() {
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                } else if self.cursor > 0 {
                    let prev = self.prev_char_boundary(self.cursor);
                    self.value.drain(prev..self.cursor);
                    self.cursor = prev;
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                }
            }
            "delete" => {
                if self.delete_selection() {
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                } else if self.cursor < self.value.len() {
                    let next = self.next_char_boundary(self.cursor);
                    self.value.drain(self.cursor..next);
                    cx.emit(TextInputEvent::Changed(self.value.clone()));
                    cx.notify();
                }
            }
            "left" => {
                let is_rtl = Self::is_rtl_text(&self.value);
                if !mods.shift
                    && let Some((start, end)) = self.selection_range() {
                        self.selection_anchor = None;
                        self.cursor = if is_rtl { end } else { start };
                        cx.notify();
                        return;
                    }
                let next = if is_rtl {
                    self.next_char_boundary(self.cursor)
                } else {
                    self.prev_char_boundary(self.cursor)
                };
                self.set_cursor_with_shift(next, mods.shift);
                cx.notify();
            }
            "right" => {
                let is_rtl = Self::is_rtl_text(&self.value);
                if !mods.shift
                    && let Some((start, end)) = self.selection_range() {
                        self.selection_anchor = None;
                        self.cursor = if is_rtl { start } else { end };
                        cx.notify();
                        return;
                    }
                let next = if is_rtl {
                    self.prev_char_boundary(self.cursor)
                } else {
                    self.next_char_boundary(self.cursor)
                };
                self.set_cursor_with_shift(next, mods.shift);
                cx.notify();
            }
            "home" => {
                self.set_cursor_with_shift(0, mods.shift);
                cx.notify();
            }
            "end" => {
                self.set_cursor_with_shift(self.value.len(), mods.shift);
                cx.notify();
            }
            "space" => {
                self.insert_text(" ", cx);
            }
            _ => {
                if let Some(ref ch) = event.keystroke.key_char
                    && !ch.chars().any(|c| c.is_control()) {
                        self.insert_text(ch, cx);
                    }
            }
        }
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let (input_bg, idle_border, active_accent, primary_text, muted_text, split_radius) =
            if self.split_left {
                let tb = theme.topbar_palette();
                (
                    tb.input_bg,
                    tb.input_border,
                    tb.accent,
                    tb.text_primary,
                    tb.text_muted,
                    tb.search_radius,
                )
            } else {
                (
                    theme.input,
                    theme.border,
                    theme.accent,
                    theme.text_primary,
                    theme.text_muted,
                    RADIUS_SM,
                )
            };
        let focused = self.focus_handle.is_focused(window);
        let border_color = if focused { active_accent } else { idle_border };
        let is_empty = self.value.is_empty();

        let font_size = px(TEXT_SM + 1.0);
        let line_height = px(18.0);
        let text_style = window.text_style();

        let (raw_text, text_color) = if is_empty {
            (self.placeholder.as_ref(), muted_text)
        } else {
            (self.value.as_str(), primary_text)
        };

        let is_rtl = Self::is_rtl_text(raw_text);
        let (display_text, prefix_len) = if is_rtl && !raw_text.is_empty() {
            (
                SharedString::from(format!("{RTL_PREFIX}{raw_text}{RTL_SUFFIX}")),
                RTL_PREFIX.len(),
            )
        } else {
            (SharedString::from(raw_text.to_string()), 0)
        };

        let run = TextRun {
            len: display_text.len(),
            font: text_style.font(),
            color: text_color.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(display_text, font_size, &[run], None);

        let clusters = if is_empty {
            Vec::new()
        } else {
            Self::build_visual_clusters(&self.value, &shaped, prefix_len, is_rtl)
        };

        let cursor_idx = if is_empty {
            0
        } else {
            self.cursor.min(self.value.len())
        };
        let cursor_x_pre = if is_empty {
            if is_rtl { shaped.width } else { px(0.0) }
        } else {
            self.x_for_index_visual(&clusters, shaped.width, cursor_idx, is_rtl)
        };
        let sel_rects = if is_empty {
            Vec::new()
        } else if let Some((start, end)) = self.selection_range() {
            self.selection_rects(&clusters, start, end)
        } else {
            Vec::new()
        };

        self.last_clusters = clusters;
        self.last_line_width = shaped.width;

        let last_text_x = Rc::clone(&self.last_text_x);
        let scroll_x_cell = Rc::clone(&self.scroll_x);
        let accent = active_accent;

        div()
            .id("text-input")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    let idx = this.index_for_mouse_x(event.position.x);
                    if event.click_count >= 3 {
                        this.selection_anchor = Some(0);
                        this.cursor = this.value.len();
                        this.is_dragging = false;
                    } else if event.click_count == 2 {
                        let (start, end) = this.word_bounds_at(idx);
                        this.selection_anchor = Some(start);
                        this.cursor = end;
                        this.is_dragging = false;
                    } else if event.modifiers.shift {
                        this.set_cursor_with_shift(idx, true);
                        this.is_dragging = false;
                    } else {
                        this.selection_anchor = Some(idx);
                        this.cursor = idx;
                        this.is_dragging = true;
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, _window, cx| {
                    if this.is_dragging {
                        let idx = this.index_for_mouse_x(event.position.x);
                        if this.cursor != idx {
                            this.cursor = idx;
                            cx.notify();
                        }
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event, _window, _cx| {
                    this.is_dragging = false;
                    if this.selection_anchor == Some(this.cursor) {
                        this.selection_anchor = None;
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _event, _window, _cx| {
                    this.is_dragging = false;
                    if this.selection_anchor == Some(this.cursor) {
                        this.selection_anchor = None;
                    }
                }),
            )
            .flex()
            .items_center()
            .flex_1()
            .h(px(if self.split_left { 40.0 } else { 34.0 }))
            .px(px(SP_MD))
            .py(px(SP_SM - 2.0))
            .bg(input_bg)
            .border_1()
            .border_color(border_color)
            .when(self.split_left, |el| el.rounded_l(px(split_radius)))
            .when(!self.split_left, |el| el.rounded(px(RADIUS_SM)))
            .cursor(CursorStyle::IBeam)
            .overflow_hidden()
            .child(
                canvas(
                    move |_bounds, _window, _cx| {},
                    move |bounds, _, window, cx| {
                        let visible_w = bounds.size.width;
                        let text_y = bounds.origin.y + (bounds.size.height - line_height) * 0.5;
                        let line_w = shaped.width;
                        let cursor_x = cursor_x_pre;

                        // Keep the caret inside the visible viewport when text exceeds input width
                        let scroll_x = if is_empty || line_w <= visible_w {
                            px(0.0)
                        } else {
                            let max_scroll = (line_w - visible_w + px(4.0)).max(px(0.0));
                            let mut sx = scroll_x_cell.get().clamp(px(0.0), max_scroll);
                            if cursor_x - sx > visible_w - px(4.0) {
                                sx = (cursor_x - visible_w + px(4.0)).clamp(px(0.0), max_scroll);
                            } else if cursor_x - sx < px(4.0) {
                                sx = (cursor_x - px(4.0)).clamp(px(0.0), max_scroll);
                            }
                            sx
                        };
                        scroll_x_cell.set(scroll_x);

                        // Right-align Arabic/RTL text when it fits within the input box
                        let align_offset = if is_rtl && line_w < visible_w {
                            (visible_w - line_w - px(2.0)).max(px(0.0))
                        } else {
                            px(0.0)
                        };

                        let origin_x = bounds.origin.x + align_offset - scroll_x;
                        last_text_x.set(origin_x);
                        let text_origin = point(origin_x, text_y);

                        // 1. Paint selection highlight(s) behind text (supports disjoint BiDi spans)
                        for &(left_x, right_x) in &sel_rects {
                            let sel_w = (right_x - left_x).max(px(2.0));
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    point(origin_x + left_x, text_y),
                                    size(sel_w, line_height),
                                ),
                                accent.opacity(0.32),
                            ));
                        }

                        // 2. Paint text or placeholder
                        let _ = shaped.paint(
                            text_origin,
                            line_height,
                            gpui::TextAlign::Left,
                            None,
                            window,
                            cx,
                        );

                        // 3. Paint caret when focused (clamped inside canvas bounds)
                        if focused {
                            let caret_x = (origin_x + cursor_x).clamp(
                                bounds.origin.x,
                                (bounds.right() - px(1.5)).max(bounds.origin.x),
                            );
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    point(caret_x, text_y + px(1.0)),
                                    size(px(1.5), line_height - px(2.0)),
                                ),
                                accent,
                            ));
                        }
                    },
                )
                .w_full()
                .h(line_height),
            )
    }
}
