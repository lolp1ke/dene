// SPDX-License-Identifier: Apache-2.0

use std::rc::Rc;

use crate::{
  AnyElement, App, Component, Confirmable, Context, Disableable, Div,
  ElementExt, Entity, EventDispatcher, FocusHandle, Focusable, IndexPath,
  InteractiveElement, IntoElement, Keybind, Keystroke, ParentElement,
  RenderOnce, ScrollAlignment, Selectable, StyleRefinement, StyleableElement,
  UniformListScrollHandle, Window, actions, div, uniform_list,
};

use smallvec::SmallVec;

actions! {
  "list",
  [
    Prev,
    Next,
    Cancel,
    Submit,
  ]
}

pub struct List<A>
where
  A: ListAdapter,
{
  state: Entity<ListState<A>>,
  style: StyleRefinement,
  separator: Option<bool>,
}
impl<A> List<A>
where
  A: ListAdapter,
{
  #[must_use]
  pub fn new(state: &Entity<ListState<A>>) -> Self {
    Self {
      state: state.clone(),
      style: StyleRefinement::default(),
      separator: None,
    }
  }

  #[must_use]
  pub fn separator(mut self, separator: impl Into<Option<bool>>) -> Self {
    self.separator = separator.into();
    self
  }
}
impl<A> RenderOnce for List<A>
where
  A: 'static + ListAdapter,
{
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let (focus_handle, content) = self.state.update(cx, |state, cx| {
      state.prepare_rows(self.separator.unwrap_or(false), cx);

      let content = if state.adapter.loading(cx) {
        state
          .adapter
          .render_loading(window, cx)
          .map(IntoElement::into_any_element)
      } else {
        Some(
          state
            .render_items(state.rows.items_count, state.rows.len(), window, cx)
            .into_any_element(),
        )
      };

      (state.focus_handle.clone(), content)
    });

    div()
      .key_context(KEY_CONTEXT)
      .tab_stop(true)
      .track_focus(&focus_handle)
      .size_full()
      .min_h(0.)
      .flex()
      .flex_col()
      .overflow_hidden()
      .refine_style(&self.style)
      .on_action(window.listener(&self.state, ListState::prev))
      .on_action(window.listener(&self.state, ListState::next))
      .on_action(window.listener(&self.state, ListState::cancel))
      .on_action(window.listener(&self.state, ListState::submit))
      .children(content)
  }
}
impl<A> IntoElement for List<A>
where
  A: 'static + ListAdapter,
{
  type Element = Component<Self>;

  fn into_element(self) -> Self::Element {
    Component::new(self)
  }
}
impl<A> StyleableElement for List<A>
where
  A: ListAdapter,
{
  fn style(&mut self) -> &mut StyleRefinement {
    &mut self.style
  }
}

#[derive(Debug)]
pub struct ListItem {
  base: Div,
  children: SmallVec<[AnyElement; 2]>,
  kind: ListItemKind,
  style: StyleRefinement,

  disabled: bool,
  confirmed: bool,
  selected: bool,
}
impl ListItem {
  #[must_use]
  pub fn new() -> Self {
    Self {
      base: div().flex().flex_col(),
      children: SmallVec::new(),
      kind: ListItemKind::Item,
      style: StyleRefinement::default(),

      disabled: false,
      confirmed: false,
      selected: false,
    }
  }

  #[must_use]
  pub fn kind(mut self, kind: ListItemKind) -> Self {
    self.kind = kind;
    self
  }
}
impl StyleableElement for ListItem {
  fn style(&mut self) -> &mut StyleRefinement {
    &mut self.style
  }
}
impl ParentElement for ListItem {
  fn extend<Iter>(&mut self, children: Iter)
  where
    Iter: IntoIterator,
    Iter::Item: IntoElement,
  {
    self
      .children
      .extend(children.into_iter().map(IntoElement::into_any_element));
  }
}
impl RenderOnce for ListItem {
  fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
    self
      .base
      .relative()
      .items_center()
      .justify_between()
      .w_full()
      .refine_style(&self.style)
      .when(self.kind == ListItemKind::Item, |this| {
        this.children(self.children)
      })
      .when(self.kind == ListItemKind::Separator, |this| {
        this.child(div().self_stretch().mx(2.).border_t())
      })
  }
}
impl IntoElement for ListItem {
  type Element = Component<Self>;
  fn into_element(self) -> Self::Element {
    Component::new(self)
  }
}
impl Selectable for ListItem {
  fn selected(mut self, selected: bool) -> Self {
    self.selected = selected;
    self
  }

  fn is_selected(&self) -> bool {
    self.selected
  }
}
impl Confirmable for ListItem {
  fn confirmed(mut self, confirmed: bool) -> Self {
    self.confirmed = confirmed;
    self
  }

  fn is_confirmed(&self) -> bool {
    self.confirmed
  }
}
impl Disableable for ListItem {
  fn disabled(mut self, disabled: bool) -> Self {
    self.disabled = disabled;
    self
  }

  fn is_disabled(&self) -> bool {
    self.disabled
  }
}

impl Default for ListItem {
  fn default() -> Self {
    Self::new()
  }
}

#[derive(Debug)]
#[derive(PartialEq)]
pub enum ListItemKind {
  Item,
  Separator,
}

pub struct ListState<A>
where
  A: ListAdapter,
{
  focus_handle: FocusHandle,
  adapter: A,
  rows: Rows,
  scroll_handle: UniformListScrollHandle,

  selected_idx: Option<IndexPath>,
  selectable: bool,
}
impl<A> ListState<A>
where
  A: 'static + ListAdapter,
{
  pub fn new(adapter: A, _: &mut Window, cx: &mut Context<Self>) -> Self {
    Self {
      focus_handle: cx.focus_handle(),
      adapter,
      rows: Rows::default(),
      scroll_handle: UniformListScrollHandle::new(),
      selected_idx: None,
      selectable: true,
    }
  }

  pub fn adapter(&self) -> &A {
    &self.adapter
  }
  pub fn adapter_mut(&mut self) -> &mut A {
    &mut self.adapter
  }

  pub fn set_selected_idx(
    &mut self,
    idx: impl Into<Option<IndexPath>>,
    cx: &mut Context<Self>,
  ) {
    let Some(idx) = idx.into() else {
      self.clear_selected(cx);
      return;
    };
    if !self.selectable || !self.is_valid_idx(idx) {
      return;
    }

    self.selected_idx = Some(idx);
    self.adapter.set_selected_idx(Some(idx), cx);
    if let Some(pos) = self.rows.position_of(idx) {
      self
        .scroll_handle
        .scroll_to_item(pos, ScrollAlignment::Nearest);
    }
    cx.emit(ListEvent::Select(idx));
    cx.notify();
  }
  pub fn clear_selected(&mut self, cx: &mut Context<Self>) {
    self.selected_idx = None;
    self.adapter.set_selected_idx(None, cx);
    cx.emit(ListEvent::Clear);
    cx.notify();
  }
  pub fn selected_idx(&self) -> Option<IndexPath> {
    self.selected_idx
  }
}
impl<A> ListState<A>
where
  A: 'static + ListAdapter,
{
  fn prepare_rows(&mut self, separator: bool, cx: &mut Context<Self>) {
    let sections_count = self.adapter.sections_count();
    let mut entities = Vec::new();
    let mut sections = Vec::with_capacity(sections_count);
    let mut items_count = 0;

    for section in 0..sections_count {
      let count = self.adapter.items_count(section);
      sections.push(count);
      items_count += count;
      if count == 0 {
        continue;
      }

      if separator && !entities.is_empty() {
        entities.push(RowEntry::Separator);
      }

      if self.adapter.has_header(section) {
        entities.push(RowEntry::Header(section));
      }
      for row in 0..count {
        entities.push(RowEntry::Entry(IndexPath {
          section,
          row,
          col: 0,
        }));
      }
      if self.adapter.has_footer(section) {
        entities.push(RowEntry::Footer(section));
      }
    }
    self.rows = Rows {
      entities: Rc::new(entities),
      items_count,
      sections: Rc::new(sections),
    };

    if let Some(idx) = self.selected_idx
      && !self.rows.contains(idx)
    {
      self.clear_selected(cx);
    }
  }
  fn is_valid_idx(&mut self, idx: IndexPath) -> bool {
    idx.col == 0
      && idx.section < self.adapter.sections_count()
      && idx.row < self.adapter.items_count(idx.section)
  }

  fn render_list_item(
    &mut self,
    idx: IndexPath,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    div()
      .relative()
      .w_full()
      .overflow_hidden()
      .children(self.adapter.render_item(idx, window, cx))
  }

  fn render_items(
    &mut self,
    items_count: usize,
    entities_count: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let rows = self.rows.clone();

    div()
      .size_full()
      .min_h(0.)
      .flex()
      .flex_col()
      .flex_grow(1.)
      .relative()
      .when(items_count == 0, |this| {
        this.child(self.adapter.render_empty(window, cx))
      })
      .when(items_count > 0, |this| {
        this.child(uniform_list(
          &cx.entity(),
          entities_count,
          &self.scroll_handle,
          move |state, range, window, cx| {
            range
              .map(|idx| {
                let Some(row_entry) = rows.get(idx) else {
                  return div();
                };

                div().children(match row_entry {
                  RowEntry::Entry(idx_path) => Some(
                    state
                      .render_list_item(idx_path, window, cx)
                      .into_any_element(),
                  ),
                  RowEntry::Header(section_idx) => state
                    .adapter
                    .render_header(section_idx, window, cx)
                    .map(IntoElement::into_any_element),
                  RowEntry::Footer(section_idx) => state
                    .adapter
                    .render_footer(section_idx, window, cx)
                    .map(IntoElement::into_any_element),
                  RowEntry::Separator => Some(
                    ListItem::new()
                      .kind(ListItemKind::Separator)
                      .into_any_element(),
                  ),
                })
              })
              .collect::<Vec<_>>()
          },
        ))
      })
  }
}
impl<A> ListState<A>
where
  A: ListAdapter,
{
  #[must_use]
  pub fn selectable(mut self, selectable: bool) -> Self {
    self.selectable = selectable;
    self
  }
}
impl<A> ListState<A>
where
  A: 'static + ListAdapter,
{
  #[allow(clippy::trivially_copy_pass_by_ref)]
  fn prev(&mut self, _: &Prev, _: &mut Window, cx: &mut Context<Self>) {
    if self.rows.len() == 0 {
      return;
    }

    if let Some(prev_idx) = self.rows.prev(self.selected_idx) {
      self.set_selected_idx(prev_idx, cx);
    }
  }
  #[allow(clippy::trivially_copy_pass_by_ref)]
  fn next(&mut self, _: &Next, _: &mut Window, cx: &mut Context<Self>) {
    if self.rows.len() == 0 {
      return;
    }

    if let Some(next_idx) = self.rows.next(self.selected_idx) {
      self.set_selected_idx(next_idx, cx);
    }
  }
  #[allow(clippy::trivially_copy_pass_by_ref)]
  fn cancel(
    &mut self,
    _: &Cancel,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.clear_selected(cx);
    self.adapter.cancel(window, cx);
  }
  #[allow(clippy::trivially_copy_pass_by_ref)]
  fn submit(
    &mut self,
    _: &Submit,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(idx) = self.selected_idx else {
      return;
    };
    if !self.is_valid_idx(idx) {
      self.clear_selected(cx);
      return;
    }

    self.adapter.set_selected_idx(self.selected_idx, cx);
    self.adapter.confirm(window, cx);
    cx.emit(ListEvent::Submit(idx));
    cx.notify();
  }
}
impl<A> Focusable for ListState<A>
where
  A: 'static + ListAdapter,
{
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}

#[allow(unused)]
pub trait ListAdapter: Sized {
  type Item: IntoElement;

  fn sections_count(&self) -> usize {
    1
  }
  fn items_count(&mut self, section: usize) -> usize;

  fn set_selected_idx(
    &mut self,
    idx_path: Option<IndexPath>,
    cx: &mut Context<ListState<Self>>,
  );

  fn confirm(
    &mut self,
    window: &mut Window,
    cx: &mut Context<ListState<Self>>,
  ) {
  }
  fn cancel(&mut self, window: &mut Window, cx: &mut Context<ListState<Self>>) {
  }

  fn loading(&self, cx: &App) -> bool {
    false
  }
  fn render_loading(
    &mut self,
    window: &mut Window,
    cx: &mut Context<ListState<Self>>,
  ) -> Option<impl IntoElement> {
    None::<AnyElement>
  }

  fn render_item(
    &mut self,
    idx: IndexPath,
    window: &mut Window,
    cx: &mut Context<ListState<Self>>,
  ) -> Option<Self::Item> {
    None
  }
  fn render_header(
    &mut self,
    section_idx: usize,
    window: &mut Window,
    cx: &mut Context<ListState<Self>>,
  ) -> Option<impl IntoElement> {
    None::<AnyElement>
  }
  fn render_footer(
    &mut self,
    section_idx: usize,
    window: &mut Window,
    cx: &mut Context<ListState<Self>>,
  ) -> Option<impl IntoElement> {
    None::<AnyElement>
  }

  fn render_empty(
    &mut self,
    window: &mut Window,
    cx: &mut Context<ListState<Self>>,
  ) -> impl IntoElement {
    div().child("empty list")
  }

  fn has_header(&self, section: usize) -> bool {
    false
  }
  fn has_footer(&self, section: usize) -> bool {
    false
  }
}

#[derive(Debug)]
#[derive(Clone)]
#[derive(Default)]
struct Rows {
  entities: Rc<Vec<RowEntry>>,
  items_count: usize,
  sections: Rc<Vec<usize>>,
}
impl Rows {
  fn get(&self, idx: usize) -> Option<RowEntry> {
    self.entities.get(idx).copied()
  }
  fn len(&self) -> usize {
    self.entities.len()
  }

  fn position_of(&self, idx: IndexPath) -> Option<usize> {
    self.entities.iter().position(
      |row| matches!(row, RowEntry::Entry(idx_path) if *idx_path == idx),
    )
  }

  fn first_entry(&self) -> Option<IndexPath> {
    self.entities.iter().find_map(RowEntry::entry_idx)
  }
  fn last_entry(&self) -> Option<IndexPath> {
    self.entities.iter().rev().find_map(RowEntry::entry_idx)
  }

  fn prev(&self, path: Option<IndexPath>) -> Option<IndexPath> {
    path
      .and_then(|path| self.position_of(path))
      .and_then(|pos| {
        self.entities[..pos]
          .iter()
          .rev()
          .find_map(RowEntry::entry_idx)
      })
      .or_else(|| self.last_entry())
  }
  fn next(&self, path: Option<IndexPath>) -> Option<IndexPath> {
    path
      .and_then(|path| self.position_of(path))
      .and_then(|pos| {
        self.entities[pos + 1..]
          .iter()
          .find_map(RowEntry::entry_idx)
      })
      .or_else(|| self.first_entry())
  }

  fn contains(&self, idx: IndexPath) -> bool {
    idx.col == 0
      && self
        .sections
        .get(idx.section)
        .is_some_and(|count| idx.row < *count)
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
enum RowEntry {
  Entry(IndexPath),
  Header(usize),
  Footer(usize),
  Separator,
}
impl RowEntry {
  fn entry_idx(&self) -> Option<IndexPath> {
    match self {
      Self::Entry(idx) => Some(*idx),
      _ => None,
    }
  }
}

#[derive(Debug)]
pub enum ListEvent {
  Select(IndexPath),
  Clear,
  Submit(IndexPath),
}
impl<A> EventDispatcher<ListEvent> for ListState<A> where A: ListAdapter {}

const KEY_CONTEXT: &str = "list";
pub(crate) fn init(cx: &mut App) {
  let key_context = Some(KEY_CONTEXT);
  cx.bind_keys([
    Keybind::new(Prev, [Keystroke::parse("up")], key_context),
    Keybind::new(Next, [Keystroke::parse("down")], key_context),
    Keybind::new(Prev, [Keystroke::parse("left")], key_context),
    Keybind::new(Next, [Keystroke::parse("right")], key_context),
    Keybind::new(Cancel, [Keystroke::parse("esc")], key_context),
    Keybind::new(Submit, [Keystroke::parse("return")], key_context),
  ]);
}
