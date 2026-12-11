// SPDX-License-Identifier: Apache-2.0

use std::ops::Range;

use crate::{App, Axis, Entity, Keystroke, Modifiers, Pos, Window};

#[derive(Debug)]
pub(crate) enum MouseInput {
  ButtonDown(MouseButtonDownEvent),
  ButtonUp(MouseButtonUpEvent),
  ScrollWheel(ScrollWheelEvent),
}

#[derive(Debug)]
pub(crate) enum KeyInput {
  Down(KeyDownEvent),
  Up(KeyUpEvent),
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq)]
#[derive(Default)]
pub enum MouseButton {
  #[default]
  Left,
  Middle,
  Right,
}
impl From<crossterm::event::MouseButton> for MouseButton {
  fn from(value: crossterm::event::MouseButton) -> Self {
    match value {
      crossterm::event::MouseButton::Left => Self::Left,
      crossterm::event::MouseButton::Middle => Self::Middle,
      crossterm::event::MouseButton::Right => Self::Right,
    }
  }
}

#[derive(Debug)]
#[derive(Clone)]
pub struct MouseButtonDownEvent {
  pub button: MouseButton,
  pub pos: Pos,
  pub modifiers: Modifiers,
}

#[derive(Debug)]
#[derive(Clone)]
pub struct MouseButtonUpEvent {
  pub button: MouseButton,
  pub pos: Pos,
  pub modifiers: Modifiers,
}

#[derive(Debug)]
#[derive(Clone)]
pub struct ScrollWheelEvent {
  pub pos: Pos,
  pub modifiers: Modifiers,
  pub scroll_delta: i32,
  pub axis: Axis,
}

#[derive(Debug)]
pub struct KeyDownEvent {
  pub keystroke: Keystroke,
  pub is_held: bool,
}

#[derive(Debug)]
pub struct KeyUpEvent {
  pub keystroke: Keystroke,
}

pub trait InputHandler: 'static {
  fn insert_str(
    &mut self,
    range: Option<Range<usize>>,
    str: &str,
    window: &mut Window,
    cx: &mut App,
  );
  fn selected_text(
    &mut self,
    window: &mut Window,
    cx: &mut App,
  ) -> Option<(Range<usize>, bool)>;
}
impl<V> InputHandler for Entity<V>
where
  V: InputHandler,
{
  fn insert_str(
    &mut self,
    range: Option<Range<usize>>,
    str: &str,
    window: &mut Window,
    cx: &mut App,
  ) {
    self.update(cx, |this, cx| {
      this.insert_str(range, str, window, cx);
    });
  }
  fn selected_text(
    &mut self,
    window: &mut Window,
    cx: &mut App,
  ) -> Option<(Range<usize>, bool)> {
    self.update(cx, |this, cx| this.selected_text(window, cx))
  }
}
