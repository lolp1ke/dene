// SPDX-License-Identifier: Apache-2.0

use dene::{
  actions,
  app::{AppContext as _, Application, Context},
  dispatch::DispatchPhase,
  element::{IntoElement, ParentElement as _, Render, StyleableElement as _},
  elements::{
    Axis, ScrollAlignment, UniformList, UniformListScrollHandle, div,
  },
  keybind::{Keybind, Keystroke},
  window::{Window, WindowOptions},
};

actions! {
  [
    Quit,
  ]
}

fn main() {
  let app = Application::new();

  app.run(|cx| {
    cx.bind_key(Keybind::new(
      Quit,
      [Keystroke::parse("ctrl-;"), Keystroke::parse("ctrl-q")],
      None,
    ));
    cx.on_action(|_: &Quit, phase, cx| {
      if phase == DispatchPhase::Bubble {
        cx.quit();
      }
    });

    cx.open_window(WindowOptions::default(), |_, cx| {
      cx.new_entity(|_| {
        let vertical = UniformListScrollHandle::new();
        vertical.scroll_to_item(50000, ScrollAlignment::Start);
        Lists {
          vertical,
          horizontal: UniformListScrollHandle::new(),
        }
      })
    });
  });
}

struct Lists {
  vertical: UniformListScrollHandle,
  horizontal: UniformListScrollHandle,
}

impl Render for Lists {
  fn render(
    &mut self,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> impl IntoElement {
    let horizontal =
      UniformList::new(100000, &self.horizontal, |range, _, _| {
        range.map(|index| div().px(1.).child(format!("{index:06}")))
      })
      .axis(Axis::Horizontal)
      .border()
      .min_h(3.)
      .max_h(3.);

    let vertical = UniformList::new(1000000, &self.vertical, |range, _, _| {
      range.map(|index| {
        div()
          .flex()
          .flex_col()
          .child(format!("item {index:06}"))
          .child("  a measured two-line row")
      })
    })
    .border();

    div()
      .size_full()
      .flex()
      .flex_col()
      .child(vertical)
      .child(horizontal)
  }
}
