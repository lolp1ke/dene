// SPDX-License-Identifier: Apache-2.0

use dene::{
  actions,
  app::{AppContext as _, Application, Context},
  color::rgb,
  dispatch::DispatchPhase,
  element::{
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StyleableElement as _,
  },
  elements::{
    UniformList, UniformListScrollHandle, div,
    input::{Input, InputState},
  },
  entity::Entity,
  focus::FocusHandle,
  keybind::{Keybind, Keystroke},
  window::{Window, WindowOptions},
};

actions! {
  [
    Quit,
    FocusNext,
    FocusPrev,
  ]
}

fn main() {
  let app = Application::new();

  app.run(|cx| {
    cx.bind_keys([
      Keybind::new(
        Quit,
        [Keystroke::parse("ctrl-;"), Keystroke::parse("ctrl-q")],
        None,
      ),
      Keybind::new(FocusNext, [Keystroke::parse("tab")], None),
      Keybind::new(FocusPrev, [Keystroke::parse("shift-tab")], None),
    ]);
    cx.on_action(|_: &Quit, phase, cx| {
      if phase == DispatchPhase::Bubble {
        cx.quit();
      }
    });

    cx.open_window(WindowOptions::default(), |window, cx| {
      cx.new_entity(|cx| Backgrounds::new(window, cx))
    });
  });
}

struct Backgrounds {
  panel_focus: FocusHandle,
  input: Entity<InputState>,
  scroll: UniformListScrollHandle,
}

impl Backgrounds {
  fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let panel_focus = cx.focus_handle();
    panel_focus.focus(window);

    Self {
      panel_focus,
      input: cx.new_entity(|cx| InputState::new(window, cx)),
      scroll: UniformListScrollHandle::new(),
    }
  }
}

impl Render for Backgrounds {
  fn render(
    &mut self,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> impl IntoElement {
    div()
      .size_full()
      .on_action(|_: &FocusNext, window, _| window.focus_next())
      .on_action(|_: &FocusPrev, window, _| window.focus_prev())
      .flex()
      .flex_col()
      .p(1.)
      .gap_y(1.)
      .bg(rgb(0x111111))
      .child(
        div()
          .flex()
          .flex_col()
          .flex_shrink(0.)
          .border()
          .px(1.)
          .bg(rgb(0x222222))
          .track_focus(&self.panel_focus)
          .tab_index(0)
          .focused(|style| style.bg(rgb(0x666666)))
          .child("focused panel")
          .child(
            div()
              .flex()
              .gap_x(2.)
              .child(div().px(1.).bg(rgb(0xff0000)).child("red"))
              .child(div().px(1.).bg(rgb(0x00ff00)).child("green"))
              .child(div().px(1.).bg(rgb(0x0000ff)).child("blue")),
          ),
      )
      .child(Input::new(&self.input).tab_index(1).bg(rgb(0x222222)))
      .child(
        UniformList::new(100, &self.scroll, |range, _, _| {
          range.map(|index| {
            let bg = if index % 2 == 0 { 0xffffff } else { 0xff00ff };
            div()
              .w_full()
              .px(1.)
              .bg(rgb(bg))
              .child(format!("row {index:03} — scroll here"))
          })
        })
        .border()
        .min_h(5.)
        .max_h(5.)
        .bg(rgb(0x222222)),
      )
  }
}
