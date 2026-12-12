// SPDX-License-Identifier: Apache-2.0

mod render;
mod text;

use std::{
  borrow::Cow, cell::Cell, collections::VecDeque, ops::Range, sync::Arc,
  time::Duration,
};

use ropey::Rope;

use self::render::InputContent;
use crate::{
  App, AppContext as _, Axis, Context, ElementExt as _, Entity,
  EntityInputHandler, EventDispatcher, FocusHandle, Focusable,
  InteractiveElement as _, IntoElement, Keybind, Keystroke, Modifiers,
  ParentElement as _, RenderOnce, StyleRefinement, StyleableElement, Task,
  Window, actions, div,
};

const SAFE_MARGIN: usize = 3;
const CURSOR_BLINK_INTERVAL: Duration = Duration::from_millis(500);
const MAX_HISTORY: usize = 128;
const SCROLL_WHEEL_STEP: usize = 3;
const KEY_CONTEXT: &str = "input";
const MULTILINE_KEY_CONTEXT: &str = "input multiline";
const MULTILINE_BIND_CONTEXT: &str = "input && multiline";

actions! {
  "input",
  [
    Delete,
    DeleteForward,
    DeleteTillLineStart,
    DeleteTillLineEnd,
    DeleteTillWordStart,
    DeleteTillWordEnd,
    SelectAll,
    SelectLeft,
    SelectRight,
    SelectUp,
    SelectDown,
    SelectTillLineStart,
    SelectTillLineEnd,
    SelectTillWordStart,
    SelectTillWordEnd,
    Undo,
    Redo,
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    Home,
    End,
    Newline,
    Submit,
    Cancel,
  ]
}

#[derive(Debug)]
#[derive(IntoElement)]
pub struct Input {
  state: Entity<InputState>,
  style: StyleRefinement,
  tab_index: Option<isize>,
  disabled: bool,
}
impl Input {
  #[must_use]
  pub fn new(state: &Entity<InputState>) -> Self {
    Self {
      state: state.clone(),
      style: StyleRefinement::default(),
      tab_index: None,
      disabled: false,
    }
  }

  #[must_use]
  pub const fn tab_index(mut self, tab_index: isize) -> Self {
    self.tab_index = Some(tab_index);
    self
  }

  #[must_use]
  pub const fn disabled(mut self, disabled: bool) -> Self {
    self.disabled = disabled;
    self
  }
}
impl RenderOnce for Input {
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let state = self.state.read(cx);
    let disabled = self.disabled || state.disabled;
    let is_multiline = state.mode == InputMode::MultiLine;
    let focus_handle = state.focus_handle.clone();
    // short-circuit so unfocused or disabled inputs do not register the blink
    // entity as rendered and trigger periodic full-window redraws.
    let cursor_visible = !disabled
      && focus_handle.is_focused(window)
      && state.cursor.read(cx).is_visible();

    div()
      .border()
      .min_w(32.)
      .min_h(3.)
      .overflow_hidden()
      .refine_style(&self.style)
      .when(!disabled, |this| {
        this
          .key_context(if is_multiline {
            MULTILINE_KEY_CONTEXT
          } else {
            KEY_CONTEXT
          })
          .track_focus(&focus_handle)
          .map(|this| match self.tab_index {
            Some(tab_index) => this.tab_index(tab_index),
            None => this,
          })
          .on_action(window.listener(&self.state, InputState::delete))
          .on_action(window.listener(&self.state, InputState::delete_forward))
          .on_action(
            window.listener(&self.state, InputState::delete_till_line_start),
          )
          .on_action(
            window.listener(&self.state, InputState::delete_till_line_end),
          )
          .on_action(
            window.listener(&self.state, InputState::delete_till_word_start),
          )
          .on_action(
            window.listener(&self.state, InputState::delete_till_word_end),
          )
          .on_action(window.listener(&self.state, InputState::select_all))
          .on_action(window.listener(&self.state, InputState::select_left))
          .on_action(window.listener(&self.state, InputState::select_right))
          .on_action(
            window.listener(&self.state, InputState::select_till_line_start),
          )
          .on_action(
            window.listener(&self.state, InputState::select_till_line_end),
          )
          .on_action(
            window.listener(&self.state, InputState::select_till_word_start),
          )
          .on_action(
            window.listener(&self.state, InputState::select_till_word_end),
          )
          .on_action(window.listener(&self.state, InputState::undo))
          .on_action(window.listener(&self.state, InputState::redo))
          .on_action(window.listener(&self.state, InputState::move_left))
          .on_action(window.listener(&self.state, InputState::move_right))
          .on_action(window.listener(&self.state, InputState::move_word_left))
          .on_action(window.listener(&self.state, InputState::move_word_right))
          .on_action(window.listener(&self.state, InputState::move_home))
          .on_action(window.listener(&self.state, InputState::move_end))
          .on_action(window.listener(&self.state, InputState::submit))
          .on_action(window.listener(&self.state, InputState::cancel))
          .when(is_multiline, |this| {
            let input = self.state.clone();
            this
              .on_action(window.listener(&self.state, InputState::select_up))
              .on_action(window.listener(&self.state, InputState::select_down))
              .on_action(window.listener(&self.state, InputState::move_up))
              .on_action(window.listener(&self.state, InputState::move_down))
              .on_action(
                window.listener(&self.state, InputState::insert_newline),
              )
              .on_scroll_wheel(move |event, window, cx| {
                if input.read(cx).scroll_by(
                  event.axis,
                  event.scroll_delta,
                  event.modifiers,
                ) {
                  window.mark_dirty();
                  cx.stop_propagation();
                }
              })
          })
      })
      .child(InputContent {
        focus_handle,
        input: self.state,
        disabled,
        cursor_visible,
      })
  }
}
impl StyleableElement for Input {
  fn style(&mut self) -> &mut StyleRefinement {
    &mut self.style
  }
}

#[derive(Debug)]
pub struct InputState {
  focus_handle: FocusHandle,
  pub(crate) text: Rope,
  pub(crate) placeholder: Option<Arc<str>>,
  pub(crate) mode: InputMode,
  pub(crate) cursor_style: CursorStyle,
  disabled: bool,
  is_focused: bool,
  pub(crate) selection: Selection,
  preferred_col: Option<usize>,
  scroll: Cell<ViewportScroll>,
  undo_stack: VecDeque<EditSnapshot>,
  redo_stack: Vec<EditSnapshot>,
  last_edit_kind: Option<EditKind>,
  cursor: Entity<CursorBlinking>,
}
impl InputState {
  pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let focus_handle = cx.focus_handle().tab_stop(true);
    let cursor = cx.new_entity(|_| CursorBlinking::new());

    cx.on_focus(&focus_handle, window, |this, _, cx| {
      this.is_focused = true;
      if !this.disabled {
        cx.update_entity(&this.cursor, CursorBlinking::start);
      }
      true
    });
    cx.on_blur(&focus_handle, window, |this, _, cx| {
      this.is_focused = false;
      cx.update_entity(&this.cursor, |cursor, _| cursor.stop());
      true
    });

    Self {
      focus_handle,
      text: Rope::new(),
      placeholder: None,
      mode: InputMode::SingleLine,
      cursor_style: CursorStyle::Underscore,
      disabled: false,
      is_focused: false,
      selection: Selection::default(),
      preferred_col: None,
      scroll: Cell::new(ViewportScroll::default()),
      undo_stack: VecDeque::new(),
      redo_stack: Vec::new(),
      last_edit_kind: None,
      cursor,
    }
  }

  #[must_use]
  pub fn value(&self) -> Cow<'_, str> {
    self
      .text
      .slice(..)
      .as_str()
      .map_or_else(|| Cow::Owned(self.text.to_string()), Cow::Borrowed)
  }

  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.text.len_bytes() == 0
  }

  #[must_use]
  pub fn len_bytes(&self) -> usize {
    self.text.len_bytes()
  }

  #[must_use]
  pub fn line_count(&self) -> usize {
    self.text.len_lines()
  }

  #[must_use]
  pub const fn selection(&self) -> Selection {
    self.selection
  }

  #[must_use]
  pub const fn mode(&self) -> InputMode {
    self.mode
  }

  #[must_use]
  pub const fn cursor_style(&self) -> CursorStyle {
    self.cursor_style
  }

  #[must_use]
  pub fn placeholder(&self) -> Option<&str> {
    self.placeholder.as_deref()
  }

  #[must_use]
  pub const fn is_disabled(&self) -> bool {
    self.disabled
  }

  pub fn set_value(&mut self, value: impl AsRef<str>, cx: &mut Context<Self>) {
    let normalized = normalize_text(value.as_ref(), self.mode);
    if self.text == normalized.as_ref() {
      return;
    }

    self.text = Rope::from_str(normalized.as_ref());
    self.selection = Selection::collapsed(self.text.len_bytes());
    self.preferred_col = None;
    self.undo_stack.clear();
    self.redo_stack.clear();
    self.last_edit_kind = None;
    self.request_follow_cursor();
    self.pause_blink(cx);
    cx.notify();
  }

  pub fn clear(&mut self, cx: &mut Context<Self>) {
    self.set_value("", cx);
  }

  pub fn set_placeholder(
    &mut self,
    placeholder: impl Into<Arc<str>>,
    cx: &mut Context<Self>,
  ) {
    let next = placeholder.into();
    if self.placeholder.as_deref() == Some(next.as_ref()) {
      return;
    }
    self.placeholder = Some(next);
    cx.notify();
  }

  pub fn clear_placeholder(&mut self, cx: &mut Context<Self>) {
    if self.placeholder.take().is_some() {
      cx.notify();
    }
  }

  pub fn set_mode(&mut self, mode: InputMode, cx: &mut Context<Self>) {
    if self.mode == mode {
      return;
    }
    self.mode = mode;
    if mode == InputMode::SingleLine {
      if self.text.len_lines() > 1 {
        self.text = text::strip_rope_line_breaks(&self.text);
        self.selection = Selection::collapsed(self.text.len_bytes());
      }
      self.undo_stack.clear();
      self.redo_stack.clear();
      self.last_edit_kind = None;
    }
    self.preferred_col = None;
    self.request_follow_cursor();
    cx.notify();
  }

  pub fn set_cursor_style(
    &mut self,
    cursor_style: CursorStyle,
    cx: &mut Context<Self>,
  ) {
    if self.cursor_style != cursor_style {
      self.cursor_style = cursor_style;
      cx.notify();
    }
  }

  pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
    if self.disabled == disabled {
      return;
    }
    self.disabled = disabled;
    if disabled {
      cx.update_entity(&self.cursor, |cursor, _| cursor.stop());
    } else if self.is_focused {
      cx.update_entity(&self.cursor, CursorBlinking::start);
    }
    cx.notify();
  }

  pub fn set_selection(
    &mut self,
    selection: Selection,
    cx: &mut Context<Self>,
  ) {
    let anchor = text::clamp_to_grapheme_boundary(&self.text, selection.anchor);
    let head = if selection.head == selection.anchor {
      anchor
    } else {
      text::clamp_to_grapheme_boundary(&self.text, selection.head)
    };
    self.apply_selection(Selection { anchor, head }, None, cx);
  }

  fn sync_viewport(
    &self,
    width: usize,
    height: usize,
    cursor_visible: bool,
  ) -> (usize, usize, Option<CursorMetrics>) {
    let mut scroll = self.scroll.get();
    let resized = scroll.width != width || scroll.height != height;
    scroll.width = width;
    scroll.height = height;

    if width == 0 || height == 0 {
      self.scroll.set(scroll);
      return (scroll.x, scroll.y, None);
    }

    let need_metrics = cursor_visible || scroll.follow_cursor || resized;
    let metrics = need_metrics.then(|| self.cursor_metrics());

    match self.mode {
      InputMode::SingleLine => {
        scroll.y = 0;
      }
      InputMode::MultiLine => {
        let max_y = self.text.len_lines().saturating_sub(height);
        scroll.y = scroll.y.min(max_y);
        if scroll.follow_cursor
          && let Some(metrics) = metrics
        {
          if metrics.line < scroll.y {
            scroll.y = metrics.line;
          } else if metrics.line >= scroll.y + height {
            scroll.y = metrics.line + 1 - height;
          }
        }
      }
    }

    if (scroll.follow_cursor || resized)
      && let Some(metrics) = metrics
    {
      let cursor_width = metrics.cell_width.min(width);
      let margin = SAFE_MARGIN.min(width.saturating_sub(cursor_width));
      let cursor_end = metrics.col + cursor_width;
      if metrics.col < scroll.x + margin {
        scroll.x = metrics.col.saturating_sub(margin);
      } else if cursor_end > scroll.x + width {
        scroll.x = cursor_end - width;
      }

      if self.mode == InputMode::SingleLine && scroll.x > 0 {
        let line_width =
          text::line_display_width(text::line_content_slice(&self.text, 0));
        let max_x = line_width.saturating_add(1).saturating_sub(width);
        scroll.x = scroll.x.min(max_x);
      }
    }

    scroll.follow_cursor = false;
    self.scroll.set(scroll);
    (scroll.x, scroll.y, metrics)
  }

  fn request_follow_cursor(&self) {
    let mut scroll = self.scroll.get();
    scroll.follow_cursor = true;
    self.scroll.set(scroll);
  }

  fn pause_blink(&self, cx: &mut Context<Self>) {
    cx.update_entity(&self.cursor, |cursor, _| cursor.pause());
  }

  fn push_undo(&mut self, kind: EditKind) {
    let should_snapshot = self.undo_stack.is_empty()
      || kind == EditKind::Other
      || self.last_edit_kind != Some(kind);

    if should_snapshot {
      if self.undo_stack.len() >= MAX_HISTORY {
        self.undo_stack.pop_front();
      }
      self.undo_stack.push_back(EditSnapshot {
        text: self.text.clone(),
        selection: self.selection,
      });
    }
    self.redo_stack.clear();
    self.last_edit_kind = Some(kind);
  }

  fn replace_byte_range(
    &mut self,
    range: Range<usize>,
    replacement: &str,
    edit_kind: EditKind,
    cx: &mut Context<Self>,
  ) -> bool {
    let start_byte = text::clamp_to_grapheme_boundary(&self.text, range.start);
    let end_byte = if range.end == range.start {
      start_byte
    } else {
      text::clamp_to_grapheme_boundary(&self.text, range.end).max(start_byte)
    };

    if start_byte == end_byte && replacement.is_empty() {
      return false;
    }

    self.push_undo(edit_kind);

    let start_char = self.text.byte_to_char(start_byte);
    if start_byte < end_byte {
      let end_char = self.text.byte_to_char(end_byte);
      self.text.remove(start_char..end_char);
    }
    if !replacement.is_empty() {
      self.text.insert(start_char, replacement);
    }

    let cursor_byte = text::clamp_to_grapheme_boundary(
      &self.text,
      start_byte + replacement.len(),
    );
    self.selection = Selection::collapsed(cursor_byte);
    self.preferred_col = None;
    self.request_follow_cursor();
    self.pause_blink(cx);
    cx.emit(InputEvent::Change);
    cx.notify();
    true
  }

  fn apply_selection(
    &mut self,
    next: Selection,
    preferred_col: Option<usize>,
    cx: &mut Context<Self>,
  ) {
    self.preferred_col = preferred_col;
    if self.selection == next {
      return;
    }
    self.selection = next;
    self.last_edit_kind = None;
    self.request_follow_cursor();
    self.pause_blink(cx);
    cx.notify();
  }

  fn move_to(
    &mut self,
    target: usize,
    mode: SelectionMode,
    cx: &mut Context<Self>,
  ) {
    let next = match mode {
      SelectionMode::Extend => Selection {
        anchor: self.selection.anchor,
        head: target,
      },
      SelectionMode::Collapse => Selection::collapsed(target),
    };
    self.apply_selection(next, None, cx);
  }

  fn move_vertical(
    &mut self,
    dir: VerticalDir,
    mode: SelectionMode,
    cx: &mut Context<Self>,
  ) {
    if self.mode == InputMode::SingleLine {
      return;
    }

    let origin = if mode == SelectionMode::Extend || self.selection.is_empty() {
      self.selection.head
    } else {
      match dir {
        VerticalDir::Up => self.selection.start(),
        VerticalDir::Down => self.selection.end(),
      }
    };

    let current_line = self.text.byte_to_line(origin);
    let last_line = self.text.len_lines().saturating_sub(1);
    let target_line = match dir {
      VerticalDir::Up => current_line.saturating_sub(1),
      VerticalDir::Down => (current_line + 1).min(last_line),
    };

    let target_col = self
      .preferred_col
      .unwrap_or_else(|| self.display_col_at(origin));
    let (target_offset, next_preferred_col) = if target_line == current_line {
      let edge = match dir {
        VerticalDir::Up => 0,
        VerticalDir::Down => self.text.len_bytes(),
      };
      (edge, None)
    } else {
      let line_start = self.text.line_to_byte(target_line);
      let line_slice = text::line_content_slice(&self.text, target_line);
      (
        line_start + text::byte_offset_for_display_col(line_slice, target_col),
        Some(target_col),
      )
    };

    let next = match mode {
      SelectionMode::Extend => Selection {
        anchor: self.selection.anchor,
        head: target_offset,
      },
      SelectionMode::Collapse => Selection::collapsed(target_offset),
    };
    self.apply_selection(next, next_preferred_col, cx);
  }

  fn current_line_bounds(&self, byte_idx: usize) -> Range<usize> {
    let line_idx = self.text.byte_to_line(byte_idx);
    let start = self.text.line_to_byte(line_idx);
    let len = text::line_content_byte_len(self.text.line(line_idx));
    start..start + len
  }

  fn display_col_at(&self, byte_idx: usize) -> usize {
    let line_idx = self.text.byte_to_line(byte_idx);
    let line_start = self.text.line_to_byte(line_idx);
    let line_slice = text::line_content_slice(&self.text, line_idx);
    let rel_byte = byte_idx
      .saturating_sub(line_start)
      .min(line_slice.len_bytes());
    text::line_display_width(line_slice.byte_slice(..rel_byte))
  }

  fn cursor_metrics(&self) -> CursorMetrics {
    let head = self.selection.head.min(self.text.len_bytes());
    let line_idx = self.text.byte_to_line(head);
    let line_start = self.text.line_to_byte(line_idx);
    let line_slice = text::line_content_slice(&self.text, line_idx);
    let rel_byte = head.saturating_sub(line_start).min(line_slice.len_bytes());
    let col = text::line_display_width(line_slice.byte_slice(..rel_byte));
    let cell_width = if rel_byte < line_slice.len_bytes() {
      if text::is_ascii_slice(line_slice) {
        1
      } else {
        let next_byte = text::next_grapheme_boundary(&self.text, head)
          .min(line_start + line_slice.len_bytes());
        let grapheme_slice = self.text.byte_slice(head..next_byte);
        let width = grapheme_slice.as_str().map_or_else(
          || text::grapheme_width(&grapheme_slice.to_string()),
          text::grapheme_width,
        );
        width.max(1)
      }
    } else {
      1
    };

    CursorMetrics {
      line: line_idx,
      col,
      cell_width,
    }
  }

  fn scroll_by(&self, axis: Axis, delta: i32, modifiers: Modifiers) -> bool {
    let mut scroll = self.scroll.get();
    if scroll.width == 0 || scroll.height == 0 {
      return false;
    }

    let is_horizontal = axis == Axis::Horizontal
      || (axis == Axis::Vertical && modifiers.contains(Modifiers::SHIFT));
    let distance =
      (delta.unsigned_abs() as usize).saturating_mul(SCROLL_WHEEL_STEP);

    if is_horizontal {
      let end_line = (scroll.y + scroll.height).min(self.text.len_lines());
      let max_visible_width = (scroll.y..end_line)
        .map(|line_idx| {
          text::line_display_width(text::line_content_slice(
            &self.text, line_idx,
          ))
        })
        .max()
        .unwrap_or(0);
      let max_x = max_visible_width
        .saturating_add(1)
        .saturating_sub(scroll.width);
      let next_x = if delta < 0 {
        scroll.x.saturating_sub(distance)
      } else if scroll.x >= max_x {
        return false;
      } else {
        scroll.x.saturating_add(distance).min(max_x)
      };
      if next_x == scroll.x {
        return false;
      }
      scroll.x = next_x;
    } else {
      let max_y = self.text.len_lines().saturating_sub(scroll.height);
      let next_y = if delta < 0 {
        scroll.y.saturating_sub(distance)
      } else {
        scroll.y.saturating_add(distance).min(max_y)
      };
      if next_y == scroll.y {
        return false;
      }
      scroll.y = next_y;
    }

    scroll.follow_cursor = false;
    self.scroll.set(scroll);
    true
  }
}
#[expect(
  clippy::trivially_copy_pass_by_ref,
  reason = "action listener signature"
)]
impl InputState {
  fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
    if !self.selection.is_empty() {
      self.replace_byte_range(self.selection.range(), "", EditKind::Other, cx);
      return;
    }
    let head = self.selection.head;
    if head == 0 {
      return;
    }
    let prev = text::prev_grapheme_boundary(&self.text, head);
    self.replace_byte_range(prev..head, "", EditKind::Delete, cx);
  }

  fn delete_forward(
    &mut self,
    _: &DeleteForward,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.selection.is_empty() {
      self.replace_byte_range(self.selection.range(), "", EditKind::Other, cx);
      return;
    }
    let head = self.selection.head;
    if head >= self.text.len_bytes() {
      return;
    }
    let next = text::next_grapheme_boundary(&self.text, head);
    self.replace_byte_range(head..next, "", EditKind::Delete, cx);
  }

  fn delete_till_line_start(
    &mut self,
    _: &DeleteTillLineStart,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.selection.is_empty() {
      self.replace_byte_range(self.selection.range(), "", EditKind::Other, cx);
      return;
    }
    let head = self.selection.head;
    let line_bounds = self.current_line_bounds(head);
    self.replace_byte_range(line_bounds.start..head, "", EditKind::Other, cx);
  }

  fn delete_till_line_end(
    &mut self,
    _: &DeleteTillLineEnd,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.selection.is_empty() {
      self.replace_byte_range(self.selection.range(), "", EditKind::Other, cx);
      return;
    }
    let head = self.selection.head;
    let line_bounds = self.current_line_bounds(head);
    let end = if head < line_bounds.end {
      line_bounds.end
    } else if head < self.text.len_bytes() {
      text::next_grapheme_boundary(&self.text, head)
    } else {
      return;
    };
    self.replace_byte_range(head..end, "", EditKind::Other, cx);
  }

  fn delete_till_word_start(
    &mut self,
    _: &DeleteTillWordStart,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.selection.is_empty() {
      self.replace_byte_range(self.selection.range(), "", EditKind::Other, cx);
      return;
    }
    let head = self.selection.head;
    let start = text::prev_word_boundary(&self.text, head);
    self.replace_byte_range(start..head, "", EditKind::Other, cx);
  }

  fn delete_till_word_end(
    &mut self,
    _: &DeleteTillWordEnd,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if !self.selection.is_empty() {
      self.replace_byte_range(self.selection.range(), "", EditKind::Other, cx);
      return;
    }
    let head = self.selection.head;
    let end = text::next_word_boundary(&self.text, head);
    self.replace_byte_range(head..end, "", EditKind::Other, cx);
  }

  fn select_all(
    &mut self,
    _: &SelectAll,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.apply_selection(Selection::new(0, self.text.len_bytes()), None, cx);
  }

  fn select_left(
    &mut self,
    _: &SelectLeft,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let prev = text::prev_grapheme_boundary(&self.text, self.selection.head);
    self.move_to(prev, SelectionMode::Extend, cx);
  }

  fn select_right(
    &mut self,
    _: &SelectRight,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let next = text::next_grapheme_boundary(&self.text, self.selection.head);
    self.move_to(next, SelectionMode::Extend, cx);
  }

  fn select_up(
    &mut self,
    _: &SelectUp,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.move_vertical(VerticalDir::Up, SelectionMode::Extend, cx);
  }

  fn select_down(
    &mut self,
    _: &SelectDown,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.move_vertical(VerticalDir::Down, SelectionMode::Extend, cx);
  }

  fn select_till_line_start(
    &mut self,
    _: &SelectTillLineStart,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let start = self.current_line_bounds(self.selection.head).start;
    self.move_to(start, SelectionMode::Extend, cx);
  }

  fn select_till_line_end(
    &mut self,
    _: &SelectTillLineEnd,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let end = self.current_line_bounds(self.selection.head).end;
    self.move_to(end, SelectionMode::Extend, cx);
  }

  fn select_till_word_start(
    &mut self,
    _: &SelectTillWordStart,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let start = text::prev_word_boundary(&self.text, self.selection.head);
    self.move_to(start, SelectionMode::Extend, cx);
  }

  fn select_till_word_end(
    &mut self,
    _: &SelectTillWordEnd,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let end = text::next_word_boundary(&self.text, self.selection.head);
    self.move_to(end, SelectionMode::Extend, cx);
  }

  fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
    let Some(prev) = self.undo_stack.pop_back() else {
      return;
    };
    self.redo_stack.push(EditSnapshot {
      text: self.text.clone(),
      selection: self.selection,
    });
    self.text = prev.text;
    self.selection = prev.selection;
    self.preferred_col = None;
    self.last_edit_kind = None;
    self.request_follow_cursor();
    self.pause_blink(cx);
    cx.emit(InputEvent::Change);
    cx.notify();
  }

  fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
    let Some(next) = self.redo_stack.pop() else {
      return;
    };
    if self.undo_stack.len() >= MAX_HISTORY {
      self.undo_stack.pop_front();
    }
    self.undo_stack.push_back(EditSnapshot {
      text: self.text.clone(),
      selection: self.selection,
    });
    self.text = next.text;
    self.selection = next.selection;
    self.preferred_col = None;
    self.last_edit_kind = None;
    self.request_follow_cursor();
    self.pause_blink(cx);
    cx.emit(InputEvent::Change);
    cx.notify();
  }

  fn move_left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
    let target = if self.selection.is_empty() {
      text::prev_grapheme_boundary(&self.text, self.selection.head)
    } else {
      self.selection.start()
    };
    self.move_to(target, SelectionMode::Collapse, cx);
  }

  fn move_right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
    let target = if self.selection.is_empty() {
      text::next_grapheme_boundary(&self.text, self.selection.head)
    } else {
      self.selection.end()
    };
    self.move_to(target, SelectionMode::Collapse, cx);
  }

  fn move_up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
    self.move_vertical(VerticalDir::Up, SelectionMode::Collapse, cx);
  }

  fn move_down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
    self.move_vertical(VerticalDir::Down, SelectionMode::Collapse, cx);
  }

  fn move_word_left(
    &mut self,
    _: &WordLeft,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let start = text::prev_word_boundary(&self.text, self.selection.head);
    self.move_to(start, SelectionMode::Collapse, cx);
  }

  fn move_word_right(
    &mut self,
    _: &WordRight,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let end = text::next_word_boundary(&self.text, self.selection.head);
    self.move_to(end, SelectionMode::Collapse, cx);
  }

  fn move_home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
    let start = self.current_line_bounds(self.selection.head).start;
    self.move_to(start, SelectionMode::Collapse, cx);
  }

  fn move_end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
    let end = self.current_line_bounds(self.selection.head).end;
    self.move_to(end, SelectionMode::Collapse, cx);
  }

  fn insert_newline(
    &mut self,
    _: &Newline,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if self.mode != InputMode::MultiLine {
      return;
    }
    self.replace_byte_range(self.selection.range(), "\n", EditKind::Other, cx);
  }

  fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
    cx.emit(InputEvent::Submit(self.text.to_string()));
  }

  fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
    if self.selection.is_empty() {
      cx.propagate();
      return;
    }
    self.apply_selection(Selection::collapsed(self.selection.head), None, cx);
  }
}
impl EntityInputHandler for InputState {
  fn insert_str(
    &mut self,
    range: Option<Range<usize>>,
    text: &str,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let normalized = normalize_text(text, self.mode);
    let is_explicit_range = range.is_some();
    let target_range = range.unwrap_or_else(|| self.selection.range());
    let edit_kind = if !is_explicit_range
      && target_range.is_empty()
      && !normalized.contains(char::is_whitespace)
    {
      EditKind::Insert
    } else {
      EditKind::Other
    };
    self.replace_byte_range(target_range, normalized.as_ref(), edit_kind, cx);
  }

  fn selected_text(
    &mut self,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> Option<(Range<usize>, bool)> {
    (!self.selection.is_empty())
      .then(|| (self.selection.range(), self.selection.is_reversed()))
  }
}
impl Focusable for InputState {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}
impl EventDispatcher<InputEvent> for InputState {}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
pub struct Selection {
  pub anchor: usize,
  pub head: usize,
}
impl Selection {
  #[must_use]
  pub const fn new(anchor: usize, head: usize) -> Self {
    Self { anchor, head }
  }

  #[must_use]
  pub const fn collapsed(offset: usize) -> Self {
    Self {
      anchor: offset,
      head: offset,
    }
  }

  #[must_use]
  pub const fn start(self) -> usize {
    if self.anchor <= self.head {
      self.anchor
    } else {
      self.head
    }
  }

  #[must_use]
  pub const fn end(self) -> usize {
    if self.anchor >= self.head {
      self.anchor
    } else {
      self.head
    }
  }

  #[must_use]
  pub const fn range(self) -> Range<usize> {
    self.start()..self.end()
  }

  #[must_use]
  pub const fn is_empty(self) -> bool {
    self.anchor == self.head
  }

  #[must_use]
  pub const fn is_reversed(self) -> bool {
    self.head < self.anchor
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
pub enum InputMode {
  #[default]
  SingleLine,
  MultiLine,
}

#[derive(Debug)]
#[derive(Clone)]
#[derive(PartialEq, Eq)]
pub enum InputEvent {
  Submit(String),
  Change,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
pub enum CursorStyle {
  Bar,
  Block,
  #[default]
  Underscore,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum SelectionMode {
  Collapse,
  Extend,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum VerticalDir {
  Up,
  Down,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
struct ViewportScroll {
  x: usize,
  y: usize,
  width: usize,
  height: usize,
  follow_cursor: bool,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
struct CursorMetrics {
  line: usize,
  col: usize,
  cell_width: usize,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum EditKind {
  Insert,
  Delete,
  Other,
}

#[derive(Debug)]
#[derive(Clone)]
struct EditSnapshot {
  text: Rope,
  selection: Selection,
}

#[derive(Debug)]
struct CursorBlinking {
  visible: bool,
  active: bool,
  paused_until: Option<tokio::time::Instant>,
  _task: Option<Task<()>>,
}
impl CursorBlinking {
  const fn new() -> Self {
    Self {
      visible: true,
      active: false,
      paused_until: None,
      _task: None,
    }
  }

  const fn is_visible(&self) -> bool {
    self.visible
  }

  fn start(&mut self, cx: &mut Context<Self>) {
    self.active = true;
    self.visible = true;
    if self._task.is_some() {
      self.pause();
      return;
    }
    self.paused_until = None;

    self._task = Some(cx.spawn(async move |this, cx| {
      let mut next_tick = tokio::time::Instant::now() + CURSOR_BLINK_INTERVAL;
      loop {
        tokio::time::sleep_until(next_tick).await;
        let next = this.update(cx, |this, cx| {
          if !this.active {
            return None;
          }
          let now = tokio::time::Instant::now();
          if let Some(deadline) = this.paused_until {
            if now < deadline {
              return Some(deadline);
            }
            this.paused_until = None;
          }
          this.visible = !this.visible;
          cx.notify();
          Some(now + CURSOR_BLINK_INTERVAL)
        });
        let Some(deadline) = next else {
          break;
        };
        next_tick = deadline;
      }
    }));
  }

  fn stop(&mut self) {
    self.active = false;
    self.visible = false;
    self.paused_until = None;
    self._task = None;
  }

  fn pause(&mut self) {
    if !self.active {
      return;
    }
    self.visible = true;
    self.paused_until =
      Some(tokio::time::Instant::now() + CURSOR_BLINK_INTERVAL);
  }
}

pub(crate) fn init(cx: &mut App) {
  let key_context = Some(KEY_CONTEXT);
  let multiline_context = Some(MULTILINE_BIND_CONTEXT);

  cx.bind_keys([
    Keybind::new(Delete, [Keystroke::parse("backspace")], key_context),
    Keybind::new(DeleteForward, [Keystroke::parse("delete")], key_context),
    Keybind::new(
      DeleteTillLineStart,
      [Keystroke::parse("ctrl-u")],
      key_context,
    ),
    Keybind::new(DeleteTillLineEnd, [Keystroke::parse("ctrl-k")], key_context),
    Keybind::new(
      DeleteTillWordStart,
      [Keystroke::parse("ctrl-w")],
      key_context,
    ),
    Keybind::new(
      DeleteTillWordStart,
      [Keystroke::parse("alt-backspace")],
      key_context,
    ),
    Keybind::new(
      DeleteTillWordEnd,
      [Keystroke::parse("alt-delete")],
      key_context,
    ),
    Keybind::new(DeleteTillWordEnd, [Keystroke::parse("alt-d")], key_context),
    Keybind::new(SelectAll, [Keystroke::parse("ctrl-a")], key_context),
    Keybind::new(SelectLeft, [Keystroke::parse("shift-left")], key_context),
    Keybind::new(SelectRight, [Keystroke::parse("shift-right")], key_context),
    Keybind::new(SelectUp, [Keystroke::parse("shift-up")], multiline_context),
    Keybind::new(
      SelectDown,
      [Keystroke::parse("shift-down")],
      multiline_context,
    ),
    Keybind::new(
      SelectTillLineStart,
      [Keystroke::parse("shift-home")],
      key_context,
    ),
    Keybind::new(
      SelectTillLineEnd,
      [Keystroke::parse("shift-end")],
      key_context,
    ),
    Keybind::new(
      SelectTillWordStart,
      [Keystroke::parse("alt-shift-left")],
      key_context,
    ),
    Keybind::new(
      SelectTillWordStart,
      [Keystroke::parse("ctrl-shift-left")],
      key_context,
    ),
    Keybind::new(
      SelectTillWordEnd,
      [Keystroke::parse("alt-shift-right")],
      key_context,
    ),
    Keybind::new(
      SelectTillWordEnd,
      [Keystroke::parse("ctrl-shift-right")],
      key_context,
    ),
    Keybind::new(Undo, [Keystroke::parse("ctrl-z")], key_context),
    Keybind::new(Redo, [Keystroke::parse("ctrl-shift-z")], key_context),
    Keybind::new(Redo, [Keystroke::parse("ctrl-y")], key_context),
    Keybind::new(Left, [Keystroke::parse("left")], key_context),
    Keybind::new(Right, [Keystroke::parse("right")], key_context),
    Keybind::new(Up, [Keystroke::parse("up")], multiline_context),
    Keybind::new(Down, [Keystroke::parse("down")], multiline_context),
    Keybind::new(WordLeft, [Keystroke::parse("alt-left")], key_context),
    Keybind::new(WordLeft, [Keystroke::parse("ctrl-left")], key_context),
    Keybind::new(WordRight, [Keystroke::parse("alt-right")], key_context),
    Keybind::new(WordRight, [Keystroke::parse("ctrl-right")], key_context),
    Keybind::new(Home, [Keystroke::parse("home")], key_context),
    Keybind::new(End, [Keystroke::parse("end")], key_context),
    Keybind::new(Submit, [Keystroke::parse("return")], key_context),
    // registered after single-line Submit so `return` inserts a newline when
    // the `multiline` context is active.
    Keybind::new(Newline, [Keystroke::parse("return")], multiline_context),
    Keybind::new(
      Newline,
      [Keystroke::parse("shift-return")],
      multiline_context,
    ),
    Keybind::new(Submit, [Keystroke::parse("ctrl-return")], multiline_context),
    Keybind::new(Submit, [Keystroke::parse("alt-return")], multiline_context),
    Keybind::new(Cancel, [Keystroke::parse("esc")], key_context),
  ]);
}

fn normalize_text(text: &str, mode: InputMode) -> Cow<'_, str> {
  match mode {
    InputMode::SingleLine => {
      if text.contains(['\r', '\n']) {
        Cow::Owned(text::strip_line_breaks(text))
      } else {
        Cow::Borrowed(text)
      }
    }
    InputMode::MultiLine => {
      if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
      } else {
        Cow::Borrowed(text)
      }
    }
  }
}
