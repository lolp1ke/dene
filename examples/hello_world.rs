// SPDX-License-Identifier: Apache-2.0

use dene::{
  actions,
  app::{App, AppContext as _, Application, Context},
  color::rgb,
  dispatch::DispatchPhase,
  element::{
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StyleableElement as _,
  },
  elements::{
    div,
    input::{Input, InputEvent, InputState},
  },
  entity::Entity,
  focus::{FocusHandle, Focusable},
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
      cx.new_entity(|cx| HelloWorld::new(window, cx))
    });
  });
}

struct HelloWorld {
  focus_handle: FocusHandle,
  input: Entity<InputState>,
  input2: Entity<InputState>,

  search: String,
}
impl HelloWorld {
  fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let this = cx.entity();
    let input = cx.new_entity(|cx| InputState::new(window, cx));
    let input2 = cx.new_entity(|cx| InputState::new(window, cx));
    window.focus(&input.focus_handle(cx));

    cx.on_event(&input, {
      let this = this.clone();

      move |_, event: &InputEvent, cx| {
        if let InputEvent::Submit(text) = event {
          this.update(cx, |this, _| {
            this.search.clone_from(text);
            tracing::info!("input submit event: {}", text);
          });
        }

        true
      }
    });

    Self {
      focus_handle: cx.focus_handle(),
      input,
      input2,
      search: String::new(),
    }
  }
}
impl Render for HelloWorld {
  fn render(
    &mut self,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> impl IntoElement {
    div()
      .size_full()
      .track_focus(&self.focus_handle)
      .tab_stop(true)
      .on_action(|_: &FocusNext, window, _| window.focus_next())
      .on_action(|_: &FocusPrev, window, _| window.focus_prev())
      .flex()
      .flex_col()
      .gap_y(3.)
      .items_center()
      .justify_center()
      .child("hello world")
      .child(
        div()
          .flex()
          .flex_row()
          .gap_x(5.)
          .border()
          .bg(rgb(0x0000ff))
          .child("one")
          .child("piece"),
      )
      .child(Input::new(&self.input))
      .child(Input::new(&self.input2).w_full())
  }
}
impl Focusable for HelloWorld {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}
