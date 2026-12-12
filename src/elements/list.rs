// SPDX-License-Identifier: Apache-2.0

use std::rc::Rc;

use smallvec::SmallVec;

use crate::{
  AnyElement, App, Context, ElementExt as _, Empty, Entity, EventDispatcher,
  FocusHandle, Focusable, IndexPath, InteractiveElement as _, IntoElement,
  Keybind, Keystroke, ParentElement, RenderOnce, ScrollAlignment,
  StyleRefinement, StyleableElement, UniformListScrollHandle, Window, actions,
  div, uniform_list,
};

actions! {
  "list",
  [
    Prev,
    Next,
    Cancel,
    Submit,
  ]
}

#[derive(IntoElement)]
pub struct List<A>
where
  A: ListAdapter,
{
  state: Entity<ListState<A>>,
  style: StyleRefinement,

  separator: bool,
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
      separator: false,
    }
  }

  #[must_use]
  pub const fn separator(mut self, separator: bool) -> Self {
    self.separator = separator;
    self
  }
}
impl<A> RenderOnce for List<A>
where
  A: 'static + ListAdapter,
{
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let loading = self.state.read(cx).adapter.loading(cx);
    let selectable = self.state.read(cx).selectable;
    let focus_handle = self.state.focus_handle(cx);

    let content = self.state.update(cx, |state, cx| {
      if loading {
        state
          .adapter
          .render_loading(window, cx)
          .map(IntoElement::into_any_element)
      } else {
        state.prepare_rows(self.separator, cx);
        Some(state.render_items(window, cx).into_any_element())
      }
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
      .when(selectable && !loading, |this| {
        this
          .on_action(window.listener(&self.state, ListState::prev))
          .on_action(window.listener(&self.state, ListState::next))
          .on_action(window.listener(&self.state, ListState::cancel))
          .on_action(window.listener(&self.state, ListState::submit))
      })
      .children(content)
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
#[derive(IntoElement)]
pub struct ListItem {
  children: SmallVec<[AnyElement; 2]>,
  style: StyleRefinement,
}
impl ListItem {
  #[must_use]
  pub fn new() -> Self {
    Self {
      children: SmallVec::new(),
      style: StyleRefinement::default(),
    }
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
    div()
      .flex()
      .flex_row()
      .relative()
      .items_center()
      .justify_between()
      .w_full()
      .refine_style(&self.style)
      .children(self.children)
  }
}

impl Default for ListItem {
  fn default() -> Self {
    Self::new()
  }
}

#[derive(Clone, Copy)]
#[derive(Default)]
pub struct ListItemState {
  pub selected: bool,
  pub confirmed: bool,
}

pub struct ListState<A>
where
  A: ListAdapter,
{
  focus_handle: FocusHandle,
  adapter: A,
  rows: Rows,
  scroll_handle: UniformListScrollHandle,

  selectable: bool,
  selected_idx: Option<IndexPath>,
  last_selected_idx: Option<IndexPath>,
  confirmed_idx: Option<IndexPath>,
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
      selectable: true,
      selected_idx: None,
      last_selected_idx: None,
      confirmed_idx: None,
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
    if self.selected_idx == Some(idx) {
      return;
    }
    if !self.selectable || !self.is_valid_idx(idx) {
      return;
    }

    self.selected_idx = Some(idx);
    self.last_selected_idx = None;
    if let Some(pos) = self.rows.position_of(idx) {
      self
        .scroll_handle
        .scroll_to_item(pos, ScrollAlignment::Nearest);
    }
    cx.emit(ListEvent::Select(idx));
    cx.notify();
  }
  pub fn clear_selected(&mut self, cx: &mut Context<Self>) {
    if self.selected_idx.is_none() {
      self.last_selected_idx = None;
      if self.confirmed_idx.take().is_some() {
        cx.notify();
      }
      return;
    }
    self.last_selected_idx = self.selected_idx.take();
    cx.emit(ListEvent::Clear);
    cx.notify();
  }
  pub fn selected_idx(&self) -> Option<IndexPath> {
    self.selected_idx
  }
  pub fn confirmed_idx(&self) -> Option<IndexPath> {
    self.confirmed_idx
  }
}
impl<A> ListState<A>
where
  A: 'static + ListAdapter,
{
  fn prepare_rows(&mut self, separator: bool, cx: &mut Context<Self>) {
    let sections_count = self.adapter.sections_count();
    let mut sections = Vec::with_capacity(sections_count);
    let mut items_count = 0;
    let mut total_rows = 0;

    for section in 0..sections_count {
      let count = self.adapter.items_count(section);
      if count == 0 {
        sections.push(SectionRows {
          start_row: total_rows,
          end_row: total_rows,
          items_count: 0,
          has_separator: false,
          has_header: false,
        });
        continue;
      }

      let has_separator = separator && total_rows > 0;
      let has_header = self.adapter.has_header(section);
      let has_footer = self.adapter.has_footer(section);
      let start_row = total_rows;
      let end_row = start_row
        + usize::from(has_separator)
        + usize::from(has_header)
        + count
        + usize::from(has_footer);

      sections.push(SectionRows {
        start_row,
        end_row,
        items_count: count,
        has_separator,
        has_header,
      });
      items_count += count;
      total_rows = end_row;
    }
    self.rows = Rows {
      sections: Rc::new(sections),
      items_count,
      len: total_rows,
    };

    if let Some(idx) = self.selected_idx
      && !self.rows.contains(idx)
    {
      self.selected_idx = None;
      cx.emit(ListEvent::Clear);
    }
    if self
      .last_selected_idx
      .is_some_and(|idx| !self.rows.contains(idx))
    {
      self.last_selected_idx = None;
    }
    if self
      .confirmed_idx
      .is_some_and(|idx| !self.rows.contains(idx))
    {
      self.confirmed_idx = None;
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
    div().relative().w_full().overflow_hidden().children(
      self.adapter.render_item(
        idx,
        ListItemState {
          selected: self.selected_idx == Some(idx),
          confirmed: self.confirmed_idx == Some(idx),
        },
        window,
        cx,
      ),
    )
  }

  fn render_items(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let rows = self.rows.clone();
    let items_count = rows.items_count;
    let entities_count = rows.len;

    div()
      .size_full()
      .min_h(0.)
      .flex()
      .flex_col()
      .flex_grow(1.)
      .relative()
      .when(items_count == 0, |this| {
        self.scroll_handle.set_offset(0);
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
                  return Empty.into_any_element();
                };

                match row_entry {
                  RowEntry::Entry(idx) => Some(
                    state.render_list_item(idx, window, cx).into_any_element(),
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
                    div().self_stretch().mx(2.).border_t().into_any_element(),
                  ),
                }
                .unwrap_or_else(|| Empty.into_any_element())
              })
              .collect::<SmallVec<[_; 16]>>()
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
  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn prev(&mut self, _: &Prev, _: &mut Window, cx: &mut Context<Self>) {
    if self.rows.len == 0 {
      return;
    }

    if let Some(prev_idx) = self
      .rows
      .prev(self.selected_idx.or_else(|| self.last_selected_idx.take()))
    {
      self.set_selected_idx(prev_idx, cx);
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn next(&mut self, _: &Next, _: &mut Window, cx: &mut Context<Self>) {
    if self.rows.len == 0 {
      return;
    }

    if let Some(next_idx) = self
      .rows
      .next(self.selected_idx.or_else(|| self.last_selected_idx.take()))
    {
      self.set_selected_idx(next_idx, cx);
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn cancel(
    &mut self,
    _: &Cancel,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.clear_selected(cx);
    self.adapter.cancel(window, cx);
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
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

    self.confirmed_idx = Some(idx);
    self.adapter.confirm(idx, window, cx);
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

  fn confirm(
    &mut self,
    idx: IndexPath,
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
    item_state: ListItemState,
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

#[derive(Clone, Copy)]
struct SectionRows {
  start_row: usize,
  end_row: usize,
  items_count: usize,
  has_separator: bool,
  has_header: bool,
}

#[derive(Clone)]
#[derive(Default)]
struct Rows {
  sections: Rc<Vec<SectionRows>>,
  items_count: usize,
  len: usize,
}
impl Rows {
  fn get(&self, idx: usize) -> Option<RowEntry> {
    let pos = self
      .sections
      .partition_point(|section| section.end_row <= idx);
    let section = self.sections.get(pos)?;

    let mut offset = idx - section.start_row;
    if section.has_separator {
      if offset == 0 {
        return Some(RowEntry::Separator);
      }
      offset -= 1;
    }
    if section.has_header {
      if offset == 0 {
        return Some(RowEntry::Header(pos));
      }
      offset -= 1;
    }

    if offset < section.items_count {
      return Some(RowEntry::Entry(IndexPath {
        section: pos,
        row: offset,
        col: 0,
      }));
    }

    Some(RowEntry::Footer(pos))
  }

  fn position_of(&self, idx: IndexPath) -> Option<usize> {
    if idx.col != 0 {
      return None;
    }

    let section = self.sections.get(idx.section)?;
    if idx.row >= section.items_count {
      return None;
    }
    Some(
      section.start_row
        + usize::from(section.has_separator)
        + usize::from(section.has_header)
        + idx.row,
    )
  }

  fn first_entry(&self) -> Option<IndexPath> {
    self.sections.iter().enumerate().find_map(|(pos, section)| {
      (section.items_count > 0).then_some(IndexPath {
        section: pos,
        row: 0,
        col: 0,
      })
    })
  }
  fn last_entry(&self) -> Option<IndexPath> {
    self
      .sections
      .iter()
      .enumerate()
      .rev()
      .find_map(|(pos, section)| {
        (section.items_count > 0).then(|| IndexPath {
          section: pos,
          row: section.items_count - 1,
          col: 0,
        })
      })
  }

  fn prev(&self, path: Option<IndexPath>) -> Option<IndexPath> {
    let Some(path) = path.filter(|path| self.contains(*path)) else {
      return self.last_entry();
    };
    if path.row > 0 {
      return Some(IndexPath {
        section: path.section,
        row: path.row - 1,
        col: 0,
      });
    }
    self.sections[..path.section]
      .iter()
      .enumerate()
      .rev()
      .find_map(|(pos, section)| {
        (section.items_count > 0).then(|| IndexPath {
          section: pos,
          row: section.items_count - 1,
          col: 0,
        })
      })
      .or_else(|| self.last_entry())
  }
  fn next(&self, path: Option<IndexPath>) -> Option<IndexPath> {
    let Some(path) = path.filter(|&p| self.contains(p)) else {
      return self.first_entry();
    };
    if path.row + 1 < self.sections[path.section].items_count {
      return Some(IndexPath {
        section: path.section,
        row: path.row + 1,
        col: 0,
      });
    }
    self.sections[path.section + 1..]
      .iter()
      .enumerate()
      .find(|(_, sec)| sec.items_count > 0)
      .map(|(offset, _)| IndexPath {
        section: path.section + 1 + offset,
        row: 0,
        col: 0,
      })
      .or_else(|| self.first_entry())
  }

  fn contains(&self, idx: IndexPath) -> bool {
    idx.col == 0
      && self
        .sections
        .get(idx.section)
        .is_some_and(|section| idx.row < section.items_count)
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

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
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
