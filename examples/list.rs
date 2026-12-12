// SPDX-License-Identifier: Apache-2.0

use std::{rc::Rc, sync::Arc};

use dene::{
  actions,
  app::{App, AppContext as _, Application, Context},
  color::rgb,
  dispatch::DispatchPhase,
  element::{
    ElementExt as _, IntoElement, ParentElement as _, Render, RenderOnce,
    StyleableElement as _,
  },
  elements::{
    IndexPath, div,
    list::{List, ListAdapter, ListEvent, ListItem, ListItemState, ListState},
  },
  entity::Entity,
  focus::Focusable as _,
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

  app.run(move |cx| {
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

    cx.open_window(WindowOptions::default(), move |window, cx| {
      cx.new_entity(|cx| ListExample::new(window, cx))
    });
  });
}

struct ListExample {
  list_state: Entity<ListState<TitlesListAdapter>>,
  status: Arc<str>,
}
impl ListExample {
  fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let this = cx.entity();
    let list_state = cx.new_entity(|cx| {
      ListState::new(
        TitlesListAdapter {
          sections: vec![
            Section {
              category: Category::Series,
              titles: vec![
                Title::new("breaking bad", "vince gilligan", 9.5),
                Title::new("andor", "tony gilroy", 8.6),
                Title::new("severance", "dan erickson", 8.7),
                Title::new("the wire", "david simon", 9.3),
              ],
            },
            Section {
              category: Category::Film,
              titles: vec![
                Title::new("spirited away", "hayao miyazaki", 8.6),
                Title::new("parasite", "bong joon-ho", 8.5),
                Title::new("dune: part two", "denis villeneuve", 8.5),
                Title::new("blade runner 2049", "denis villeneuve", 8.0),
              ],
            },
            Section {
              category: Category::Manga,
              titles: vec![
                Title::new("one piece", "eiichiro oda", 10.0),
                Title::new("berserk", "kentaro miura", 9.5),
                Title::new("vagabond", "takehiko inoue", 9.2),
                Title::new("monster", "naoki urasawa", 9.1),
                Title::new("vinland saga", "makoto yukimura", 9.0),
              ],
            },
          ],
        },
        window,
        cx,
      )
    });

    cx.on_event(&list_state, move |_, event: &ListEvent, cx| {
      let status: Arc<str> = match event {
        ListEvent::Select(idx) => {
          format!("selected: section {}, row {}", idx.section, idx.row).into()
        }
        ListEvent::Submit(idx) => {
          format!("submitted: section {}, row {}", idx.section, idx.row).into()
        }
        ListEvent::Clear => "selection cleared".into(),
      };

      this.update(cx, |this, cx| {
        this.status = status;
        cx.notify();
      });
      true
    });

    window.focus(&list_state.focus_handle(cx));

    Self {
      list_state,
      status: "".into(),
    }
  }
}
impl Render for ListExample {
  fn render(
    &mut self,
    _: &mut Window,
    _: &mut Context<Self>,
  ) -> impl IntoElement {
    div()
      .size_full()
      .flex()
      .flex_col()
      .child("up/down: move | return: submit | esc: clear | ctrl-q: quit")
      .child(
        div()
          .flex_grow(1.)
          .min_h(0.)
          .w_full()
          .border()
          .child(List::new(&self.list_state).separator(true)),
      )
      .child(
        div()
          .w_full()
          .px(1.)
          .bg(rgb(0x161922))
          .child(self.status.clone()),
      )
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
enum Category {
  Series,
  Film,
  Manga,
}

struct Title {
  name: Arc<str>,
  author: Arc<str>,
  rating: f32,
}
impl Title {
  fn new(name: &str, author: &str, rating: f32) -> Rc<Self> {
    Rc::new(Self {
      name: name.into(),
      author: author.into(),
      rating,
    })
  }
}

struct Section {
  category: Category,
  titles: Vec<Rc<Title>>,
}
impl Section {
  fn avg_rating(&self) -> f64 {
    if self.titles.is_empty() {
      return 0.0;
    }
    let sum = f64::from(self.titles.iter().map(|t| t.rating).sum::<f32>());
    sum / self.titles.len() as f64
  }
}

#[derive(IntoElement)]
struct TitleListItem {
  base: ListItem,
  state: ListItemState,
  title: Rc<Title>,
}
impl TitleListItem {
  fn new(title: Rc<Title>, state: ListItemState) -> Self {
    Self {
      base: ListItem::new(),
      state,
      title,
    }
  }
}
impl RenderOnce for TitleListItem {
  fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
    let selected = self.state.selected;
    let confirmed = self.state.confirmed;
    let prefix = if selected { ">" } else { "" };
    let badge = if confirmed { "[x]" } else { "" };

    self
      .base
      .w_full()
      .overflow_x_hidden()
      .when(confirmed && !selected, |this| this.bg(rgb(0x1f3a2e)))
      .when(selected, |this| this.bg(rgb(0x3b4261)))
      .child(
        div()
          .w_full()
          .flex()
          .flex_row()
          .justify_between()
          .px(1.)
          .child(format!(
            "{} {} by {} {}",
            prefix, self.title.name, self.title.author, badge
          ))
          .child(format!("* {:.1}", self.title.rating)),
      )
  }
}

struct TitlesListAdapter {
  sections: Vec<Section>,
}
impl ListAdapter for TitlesListAdapter {
  type Item = TitleListItem;

  fn sections_count(&self) -> usize {
    self.sections.len()
  }

  fn items_count(&mut self, section: usize) -> usize {
    self
      .sections
      .get(section)
      .map_or(0, |section| section.titles.len())
  }

  fn render_loading(
    &mut self,
    _: &mut Window,
    _: &mut Context<ListState<Self>>,
  ) -> Option<impl IntoElement> {
    Some(
      div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child("loading titles..."),
    )
  }

  fn render_item(
    &mut self,
    idx: IndexPath,
    item_state: ListItemState,
    _: &mut Window,
    _: &mut Context<ListState<Self>>,
  ) -> Option<Self::Item> {
    let title = self.sections.get(idx.section)?.titles.get(idx.row)?;

    Some(TitleListItem::new(title.clone(), item_state))
  }

  fn render_header(
    &mut self,
    section_idx: usize,
    _: &mut Window,
    _: &mut Context<ListState<Self>>,
  ) -> Option<impl IntoElement> {
    let section = self.sections.get(section_idx)?;

    Some(
      div()
        .w_full()
        .px(1.)
        .bg(rgb(0x2b3040))
        .child(format!("{:?}", section.category)),
    )
  }

  fn render_footer(
    &mut self,
    section_idx: usize,
    _: &mut Window,
    _: &mut Context<ListState<Self>>,
  ) -> Option<impl IntoElement> {
    let section = self.sections.get(section_idx)?;

    Some(div().w_full().px(1.).bg(rgb(0x1f2330)).child(format!(
      "{} | avg {:.1}",
      section.titles.len(),
      section.avg_rating()
    )))
  }

  fn render_empty(
    &mut self,
    _: &mut Window,
    _: &mut Context<ListState<Self>>,
  ) -> impl IntoElement {
    div()
      .size_full()
      .flex()
      .items_center()
      .justify_center()
      .child("no titles available")
  }

  fn has_header(&self, section: usize) -> bool {
    self.sections.get(section).is_some()
  }
  fn has_footer(&self, section: usize) -> bool {
    self.sections.get(section).is_some()
  }
}
