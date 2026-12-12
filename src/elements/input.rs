// SPDX-License-Identifier: Apache-2.0

use std::{ops::Range, sync::Arc, time::Duration};

use ropey::Rope;
use smallvec::{SmallVec, smallvec};

use crate::{
  App, AppContext as _, Context, Element, ElementExt as _, Entity,
  EventDispatcher, FocusHandle, Focusable, InputHandler,
  InteractiveElement as _, IntoElement, Keybind, Keystroke, ParentElement as _,
  Refine as _, RenderOnce, ScrollHandle, StyleRefinement, StyleableElement,
  Task, Window, actions, div, get_terminal,
};

actions! {
  "input",
  [
    Delete,
    DeleteTillLineStart,
    DeleteTillLineEnd,
    DeleteTillWordStart,
    SelectAll,
    SelectTillLineStart,
    SelectTillLineEnd,
    SelectTillWordStart,
    SelectTillWordEnd,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Submit,
    Cancel,
  ]
}

const SAFE_MARGIN: usize = 3;

#[derive(Debug)]
#[derive(IntoElement)]
pub struct Input {
  state: Entity<InputState>,
  style: StyleRefinement,
  tab_index: isize,
  disabled: bool,
}
impl Input {
  #[must_use]
  pub fn new(state: &Entity<InputState>) -> Self {
    Self {
      state: state.clone(),
      style: StyleRefinement::default(),
      tab_index: 0,
      disabled: false,
    }
  }

  #[must_use]
  pub const fn tab_index(mut self, tab_index: isize) -> Self {
    self.tab_index = tab_index;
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
    let style = self.style.clone();

    div()
      .map(|mut this| {
        this.style().refine(&style);
        this
      })
      .key_context(KEY_CONTEXT)
      .track_focus(&state.focus_handle)
      .tab_index(self.tab_index)
      .when(!disabled, |this| {
        this
          .on_action(window.listener(&self.state, InputState::delete))
          .on_action(window.listener(&self.state, InputState::move_left))
          .on_action(window.listener(&self.state, InputState::move_right))
          .on_action(window.listener(&self.state, InputState::move_up))
          .on_action(window.listener(&self.state, InputState::move_down))
          .on_action(window.listener(&self.state, InputState::submit))
          .on_action(window.listener(&self.state, InputState::cancel))
      })
      .child(
        div()
          .size_full()
          .border()
          .min_w(32.)
          .min_h(3.)
          .track_scroll(&state.scroll_handle)
          .child(InputContent {
            focus_handle: state.focus_handle.clone(),
            input: self.state.clone(),
            disabled,
            text: state.text.to_string(),
            cursors: smallvec![Cursor {
              pos: state.cursor_pos,
              visible: !disabled
                && state.cursor.read(cx).visible
                && state.focus_handle.is_focused(window),
              style: CursorStyle::Underscore,
            }],
          }),
      )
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
  scroll_handle: ScrollHandle,
  text: Rope,
  placeholder: Option<Arc<str>>,
  mode: InputMode,
  disabled: bool,
  cursor_pos: usize,
  selection: Option<Range<usize>>,
  cursor: Entity<CursorBlinking>,
}
impl InputState {
  pub fn new(cx: &mut Context<Self>) -> Self {
    let focus_handle = cx.focus_handle().tab_stop(true);
    let cursor_blinker = cx.new_entity(CursorBlinking::new);
    let scroll_handle =
      ScrollHandle::new([taffy::Overflow::Scroll, taffy::Overflow::Hidden]);

    Self {
      focus_handle,
      scroll_handle,
      text: Rope::new(),
      placeholder: None,
      mode: InputMode::SingleLine,
      disabled: false,
      cursor_pos: 0,
      selection: None,
      cursor: cursor_blinker,
    }
  }
  #[must_use]
  pub fn placeholder<S>(mut self, placeholder: Option<S>) -> Self
  where
    S: Into<Arc<str>>,
  {
    self.placeholder = placeholder.map(Into::into);
    self
  }

  fn ensure_cursor_visible(&self) {
    let inner = self.scroll_handle.0.borrow();
    let viewport_width = inner.bounds.width as usize;
    if viewport_width == 0 {
      return;
    }
    let mut offset = inner.offset.borrow_mut();
    let scroll_x = offset.x as usize;
    if self.cursor_pos < scroll_x + SAFE_MARGIN {
      offset.x = self.cursor_pos.saturating_sub(SAFE_MARGIN) as u16;
    } else if self.cursor_pos >= scroll_x + viewport_width {
      offset.x = (self.cursor_pos - viewport_width + 1) as u16;
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
    if self.text.len_chars() > 0 && self.cursor_pos > 0 {
      self.cursor_pos -= 1;
      self.text.remove(self.cursor_pos..=self.cursor_pos);
      self.ensure_cursor_visible();
      cx.notify();
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
    if self.cursor_pos > 0 {
      self.cursor_pos -= 1;
      self.ensure_cursor_visible();
      cx.notify();
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
    if self.cursor_pos < self.text.len_chars() {
      self.cursor_pos += 1;
      self.ensure_cursor_visible();
      cx.notify();
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_up(&mut self, _: &Up, _: &mut Window, _: &mut Context<Self>) {
    if matches!(self.mode, InputMode::SingleLine) {
      return;
    }

    todo!();
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_down(&mut self, _: &Down, _: &mut Window, _: &mut Context<Self>) {
    if matches!(self.mode, InputMode::SingleLine) {
      return;
    }

    todo!();
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
    if matches!(self.mode, InputMode::MultiLine) {
      todo!("insert new line");
    }

    cx.emit(InputEvent::Submit(self.text.to_string()));
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
    if self.selection.take().is_some() {
      cx.notify();
    }
  }
}
impl InputHandler for InputState {
  fn insert_str(
    &mut self,
    _: Option<Range<usize>>,
    str: &str,
    window: &mut Window,
    _: &mut App,
  ) {
    if str.is_empty() {
      return;
    }
    self.text.insert(self.cursor_pos, str);
    self.cursor_pos += str.chars().count();
    self.ensure_cursor_visible();
    window.mark_dirty();
  }
  fn selected_text(
    &mut self,
    _: &mut Window,
    _: &mut App,
  ) -> Option<(Range<usize>, bool)> {
    match self.selection.clone() {
      Some(range) => {
        let is_reversed = range.start > self.cursor_pos;
        Some((range, is_reversed))
      }
      None => None,
    }
  }
}
impl Focusable for InputState {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}
impl EventDispatcher<InputEvent> for InputState {}

#[derive(Debug)]
pub enum InputMode {
  SingleLine,
  MultiLine,
}
#[derive(Debug)]
pub enum InputEvent {
  Submit(String),
  Change,
}

#[derive(Debug)]
pub struct InputContent {
  focus_handle: FocusHandle,
  input: Entity<InputState>,
  disabled: bool,
  pub(crate) text: String,
  cursors: SmallVec<[Cursor; 2]>,
}
impl Element for InputContent {
  type RequestLayoutState = ();
  type PreRenderState = ();

  fn request_layout(
    &mut self,
    window: &mut Window,
    cx: &mut App,
  ) -> (taffy::NodeId, Self::RequestLayoutState) {
    let mut style = taffy::Style::DEFAULT;
    style.size.width = taffy::Dimension::percent(1.);
    let node_id = window.request_layout(style, &[], cx);
    (node_id, ())
  }
  fn pre_render(
    &mut self,
    _: crate::Rect,
    (): &mut Self::RequestLayoutState,
    window: &mut Window,
    _: &mut App,
  ) -> Self::PreRenderState {
    if !self.disabled {
      window.handle_input(&self.focus_handle, self.input.clone());
    }
  }
  fn render(
    &mut self,
    bounds: crate::Rect,
    (): &mut Self::RequestLayoutState,
    (): &mut Self::PreRenderState,
    _: &mut Window,
    _: &mut App,
  ) {
    let mut terminal = get_terminal().write();

    for (i, line) in self.text.lines().enumerate() {
      let y = bounds.y + i as u16;
      if y >= bounds.y + bounds.height {
        break;
      }

      terminal.write_at(bounds.x, y, line);
    }

    for cursor in &self.cursors {
      if !cursor.visible {
        continue;
      }

      let x = bounds.x + cursor.pos as u16;
      let y = bounds.y;

      match cursor.style {
        CursorStyle::Bar => {
          let original = self.text[cursor.pos..].chars().next().unwrap_or(' ');
          let mut buf = [0u8; 4];
          let orig = original.encode_utf8(&mut buf);
          terminal.write_ansi_at(x, y, "\u{258f}", orig);
        }
        CursorStyle::Block => {
          if let Some(ch) = self.text[cursor.pos..].chars().next() {
            let mut buf = [0; 4];
            let buf = ch.encode_utf8(&mut buf);
            terminal.write_ansi_at(
              x,
              y,
              &format!("\x1b[7m{}\x1b[27m", buf),
              buf,
            );
          } else {
            terminal.write_ansi_at(x, y, "\x1b[7m \x1b[27m", " ");
          }
        }
        CursorStyle::Underscore => {
          if let Some(ch) = self.text[cursor.pos..].chars().next() {
            let mut buf = [0; 4];
            let buf = ch.encode_utf8(&mut buf);
            terminal.write_ansi_at(
              x,
              y,
              &format!("\x1b[4m{}\x1b[24m", buf),
              buf,
            );
          } else {
            terminal.write_ansi_at(x, y, "\x1b[4m \x1b[24m", " ");
          }
        }
      }
    }
  }
}
impl IntoElement for InputContent {
  type Element = Self;

  fn into_element(self) -> Self::Element {
    self
  }
}
#[derive(Debug)]
struct Cursor {
  pub(crate) pos: usize,
  pub(crate) visible: bool,
  pub(crate) style: CursorStyle,
}

const CURSOR_BLINK_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub(crate) struct CursorBlinking {
  pub(crate) visible: bool,
  step: usize,
  _task: Option<Task<()>>,
}
impl CursorBlinking {
  fn new(cx: &mut Context<Self>) -> Self {
    let mut this = Self {
      visible: true,
      step: 0,
      _task: None,
    };
    this.start_blinking(cx);
    this
  }

  fn start_blinking(&mut self, cx: &mut Context<Self>) {
    let next_step = self.step + 1;
    self.step = next_step;
    self._task = Some(cx.spawn(async move |this, cx| {
      tokio::time::sleep(CURSOR_BLINK_INTERVAL).await;
      this.update(cx, |this, cx| {
        this.blink(next_step, cx);
      });
    }));
  }
  fn blink(&mut self, step: usize, cx: &mut Context<Self>) {
    if step != self.step {
      self.visible = true;
      return;
    }

    self.visible = !self.visible;
    cx.notify();

    self.step += 1;
    let next_step = self.step;
    self._task = Some(cx.spawn(async move |this, cx| {
      tokio::time::sleep(CURSOR_BLINK_INTERVAL).await;
      this.update(cx, |this, cx| {
        this.blink(next_step, cx);
      });
    }));
  }
}
#[derive(Debug)]
pub enum CursorStyle {
  Bar,
  Block,
  Underscore,
}

const KEY_CONTEXT: &str = "input";
pub(crate) fn init(cx: &mut App) {
  let key_context = Some(KEY_CONTEXT);
  cx.bind_keys([
    Keybind::new(Delete, [Keystroke::parse("backspace")], key_context),
    Keybind::new(Left, [Keystroke::parse("left")], key_context),
    Keybind::new(Right, [Keystroke::parse("right")], key_context),
    Keybind::new(Up, [Keystroke::parse("up")], key_context),
    Keybind::new(Down, [Keystroke::parse("down")], key_context),
    Keybind::new(Submit, [Keystroke::parse("return")], key_context),
    Keybind::new(Cancel, [Keystroke::parse("esc")], key_context),
  ]);
}
