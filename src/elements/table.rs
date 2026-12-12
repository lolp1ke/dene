// SPDX-License-Identifier: Apache-2.0

use std::{ops::Range, sync::Arc};

use smallvec::SmallVec;

use crate::{
  AnyElement, App, Axis, Context, Div, ElementExt as _, Empty, Entity,
  EventDispatcher, FocusHandle, Focusable, InteractiveElement as _,
  IntoElement, Keybind, Keystroke, Modifiers, ParentElement as _, RenderOnce,
  ScrollAlignment, ScrollHandle, StyleRefinement, StyleableElement, TextAlign,
  UniformListScrollHandle, Window, actions, div, uniform_list,
};

const DEFAULT_COLUMN_WIDTH: u16 = 16;
const HORIZONTAL_SCROLL_STEP: i32 = 3;
const KEY_CONTEXT: &str = "table";

actions! {
  "table",
  [
    Left,
    Right,
    Up,
    Down,
    Cancel,
    Submit,
  ]
}

#[derive(IntoElement)]
pub struct Table<A>
where
  A: TableAdapter,
{
  state: Entity<TableState<A>>,
  style: StyleRefinement,
}
impl<A> Table<A>
where
  A: TableAdapter,
{
  #[must_use]
  pub fn new(state: &Entity<TableState<A>>) -> Self {
    Self {
      state: state.clone(),
      style: StyleRefinement::default(),
    }
  }
}
impl<A> StyleableElement for Table<A>
where
  A: TableAdapter,
{
  fn style(&mut self) -> &mut StyleRefinement {
    &mut self.style
  }
}
impl<A> RenderOnce for Table<A>
where
  A: 'static + TableAdapter,
{
  fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
    self.state.update(cx, |state, cx| {
      let loading = state.adapter.loading(cx);

      let base = div()
        .key_context(KEY_CONTEXT)
        .tab_stop(true)
        .track_focus(&state.focus_handle)
        .size_full()
        .min_h(0.)
        .flex()
        .flex_col()
        .overflow_hidden()
        .refine_style(&self.style);

      if loading {
        let loading_view = state.adapter.render_loading(window, cx);
        return base.child(loading_view);
      }

      state.prepare_columns(cx);
      state.clamp_horizontal_scroll();

      let rows_count = state.adapter.rows_count(cx);
      if state.selected_row.is_some_and(|row| row >= rows_count) {
        state.selected_row = None;
      }

      let horizontal_scroll = state.horizontal_scroll_handle.clone();
      let header = state.render_header_row(window, cx);
      let body = state.render_body(rows_count, window, cx);

      base
        .on_scroll_wheel(move |event, window, cx| {
          let is_horizontal = event.axis == Axis::Horizontal
            || (event.axis == Axis::Vertical
              && event.modifiers.contains(Modifiers::SHIFT));
          if is_horizontal
            && scroll_horizontal(&horizontal_scroll, event.scroll_delta)
          {
            window.dirty = true;
            cx.propagate_event = false;
          }
        })
        .on_action(window.listener(&self.state, TableState::scroll_left))
        .on_action(window.listener(&self.state, TableState::scroll_right))
        .on_action(window.listener(&self.state, TableState::select_prev_row))
        .on_action(window.listener(&self.state, TableState::select_next_row))
        .on_action(window.listener(&self.state, TableState::cancel))
        .child(header)
        .child(body)
    })
  }
}

#[expect(unused_variables, reason = "default trait methods")]
pub trait TableAdapter: Sized {
  fn columns_count(&self, cx: &App) -> usize;
  fn rows_count(&self, cx: &App) -> usize;

  fn column(&self, col_idx: usize, cx: &App) -> Column;

  fn loading(&self, cx: &App) -> bool {
    false
  }
  fn render_loading(
    &mut self,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    Empty
  }

  fn render_empty(
    &mut self,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    Empty
  }

  fn render_th(
    &mut self,
    col_idx: usize,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    self.column(col_idx, cx).name
  }
  fn render_td(
    &mut self,
    row_idx: usize,
    col_idx: usize,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement;
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum TableEvent {
  SelectedRow(usize),
  SelectedColumn(usize),
  SelectedCell(usize, usize),
  ClearSelection,
}

#[derive(Debug)]
pub struct TableState<A>
where
  A: TableAdapter,
{
  focus_handle: FocusHandle,
  vertical_scroll_handle: UniformListScrollHandle,
  horizontal_scroll_handle: ScrollHandle,
  adapter: A,
  columns: PreparedColumns,

  selected_row: Option<usize>,
  selection_mode: SelectionMode,

  visible_range: TableVisibleRange,
}
impl<A> TableState<A>
where
  A: TableAdapter,
{
  pub fn new(adapter: A, _: &mut Window, cx: &mut Context<Self>) -> Self {
    Self {
      focus_handle: cx.focus_handle(),
      vertical_scroll_handle: UniformListScrollHandle::new(),
      horizontal_scroll_handle: ScrollHandle::new([
        taffy::Overflow::Scroll,
        taffy::Overflow::Hidden,
      ]),
      adapter,
      columns: PreparedColumns::default(),

      selected_row: None,
      selection_mode: SelectionMode::Row,
      visible_range: TableVisibleRange::default(),
    }
  }

  pub fn adapter(&self) -> &A {
    &self.adapter
  }
  pub fn adapter_mut(&mut self) -> &mut A {
    &mut self.adapter
  }

  #[must_use]
  pub const fn selected_row(&self) -> Option<usize> {
    self.selected_row
  }
  #[must_use]
  pub const fn selection_mode(&self) -> SelectionMode {
    self.selection_mode
  }
  pub fn set_selection_mode(&mut self, selection_mode: SelectionMode) {
    self.selection_mode = selection_mode;
  }

  #[must_use]
  pub fn visible_rows(&self) -> Range<usize> {
    self.vertical_scroll_handle.visible_range()
  }
  #[must_use]
  pub fn visible_columns(&self) -> Range<usize> {
    let inner = self.horizontal_scroll_handle.0.borrow();
    let viewport_width = inner.bounds.width;
    if viewport_width == 0 || self.columns.scrollable.is_empty() {
      return self.visible_range.columns.clone();
    }
    let start_x = inner.offset.borrow().x;
    let end_x = start_x.saturating_add(viewport_width);
    let start = self
      .columns
      .scrollable_offsets
      .partition_point(|&offset| offset < start_x);
    let first = start
      .checked_sub(1)
      .filter(|&idx| {
        let col_idx = self.columns.scrollable[idx];
        self.columns.scrollable_offsets[idx]
          .saturating_add(self.columns.widths[col_idx])
          > start_x
      })
      .unwrap_or(start);
    let end = self
      .columns
      .scrollable_offsets
      .partition_point(|&offset| offset < end_x);
    first..end
  }
}
impl<A> TableState<A>
where
  A: 'static + TableAdapter,
{
  pub fn set_selected_row(
    &mut self,
    row: Option<usize>,
    cx: &mut Context<Self>,
  ) {
    if self.selected_row == row {
      return;
    }
    match row {
      Some(row) if row < self.adapter.rows_count(cx) => {
        self.selected_row = Some(row);
        self
          .vertical_scroll_handle
          .scroll_to_item(row, ScrollAlignment::Nearest);
        cx.emit(TableEvent::SelectedRow(row));
        cx.notify();
      }
      Some(_) => {}
      None => {
        self.selected_row = None;
        cx.emit(TableEvent::ClearSelection);
        cx.notify();
      }
    }
  }

  fn prepare_columns(&mut self, cx: &App) {
    let cols_count = self.adapter.columns_count(cx);
    self.columns.clear();
    self.columns.columns.reserve(cols_count);
    self.columns.widths.reserve(cols_count);

    for col_idx in 0..cols_count {
      let col = self.adapter.column(col_idx, cx);
      let width = effective_column_width(&col);

      match col.fixed {
        Some(ColumnFixed::Left) => self.columns.left_fixed.push(col_idx),
        Some(ColumnFixed::Right) => self.columns.right_fixed.push(col_idx),
        None => {
          self
            .columns
            .scrollable_offsets
            .push(self.columns.scrollable_width);
          self.columns.scrollable.push(col_idx);
          self.columns.scrollable_width =
            self.columns.scrollable_width.saturating_add(width);
        }
      }

      self.columns.columns.push(col);
      self.columns.widths.push(width);
    }

    self.visible_range.rows = self.vertical_scroll_handle.visible_range();
    self.visible_range.columns = 0..self.columns.scrollable.len();
  }

  fn clamp_horizontal_scroll(&self) {
    let inner = self.horizontal_scroll_handle.0.borrow();
    if inner.bounds.width == 0 {
      return;
    }
    let max_x = self
      .columns
      .scrollable_width
      .saturating_sub(inner.bounds.width);
    let mut offset = inner.offset.borrow_mut();
    if offset.x > max_x {
      offset.x = max_x;
    }
  }

  fn render_header_row(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let columns = &self.columns;
    let horizontal_scroll = &self.horizontal_scroll_handle;

    render_row_layout(columns, horizontal_scroll, |col_idx| {
      self
        .adapter
        .render_th(col_idx, window, cx)
        .into_any_element()
    })
    .flex_shrink(0.)
  }

  fn render_row(
    &mut self,
    row_idx: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let columns = &self.columns;
    let horizontal_scroll = &self.horizontal_scroll_handle;

    render_row_layout(columns, horizontal_scroll, |col_idx| {
      self
        .adapter
        .render_td(row_idx, col_idx, window, cx)
        .into_any_element()
    })
  }

  fn render_body(
    &mut self,
    rows_count: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let body = div()
      .flex()
      .flex_col()
      .w_full()
      .flex_grow(1.)
      .flex_basis(0.)
      .min_h(0.)
      .overflow_hidden();

    if rows_count == 0 {
      self.vertical_scroll_handle.set_offset(0);
      return body.child(self.adapter.render_empty(window, cx));
    }

    body.child(uniform_list(
      &cx.entity(),
      rows_count,
      &self.vertical_scroll_handle,
      |state, range, window, cx| {
        range
          .map(|row_idx| {
            state.render_row(row_idx, window, cx).into_any_element()
          })
          .collect::<SmallVec<[_; 16]>>()
      },
    ))
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn scroll_left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
    if scroll_horizontal(&self.horizontal_scroll_handle, -1) {
      cx.notify();
    }
  }
  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn scroll_right(
    &mut self,
    _: &Right,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    if scroll_horizontal(&self.horizontal_scroll_handle, 1) {
      cx.notify();
    }
  }
  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn select_prev_row(
    &mut self,
    _: &Up,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let rows_count = self.adapter.rows_count(cx);
    if rows_count == 0 {
      return;
    }
    let next_row = match self.selected_row {
      Some(0) | None => rows_count - 1,
      Some(row) => row.min(rows_count) - 1,
    };
    self.set_selected_row(Some(next_row), cx);
  }
  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn select_next_row(
    &mut self,
    _: &Down,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let rows_count = self.adapter.rows_count(cx);
    if rows_count == 0 {
      return;
    }
    let next_row = match self.selected_row {
      Some(row) if row + 1 < rows_count => row + 1,
      _ => 0,
    };
    self.set_selected_row(Some(next_row), cx);
  }
  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
    self.set_selected_row(None, cx);
  }
}
impl<A> EventDispatcher<TableEvent> for TableState<A> where A: TableAdapter {}
impl<A> Focusable for TableState<A>
where
  A: 'static + TableAdapter,
{
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}

#[derive(Debug)]
#[derive(Default)]
struct PreparedColumns {
  columns: Vec<Column>,
  widths: Vec<u16>,
  left_fixed: Vec<usize>,
  scrollable: Vec<usize>,
  right_fixed: Vec<usize>,
  scrollable_offsets: Vec<u16>,
  scrollable_width: u16,
}
impl PreparedColumns {
  fn clear(&mut self) {
    self.columns.clear();
    self.widths.clear();
    self.left_fixed.clear();
    self.scrollable.clear();
    self.right_fixed.clear();
    self.scrollable_offsets.clear();
    self.scrollable_width = 0;
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
pub enum SelectionMode {
  #[default]
  Row,
  Column,
  Cell,
}

#[derive(Debug)]
#[derive(Default)]
struct TableVisibleRange {
  rows: Range<usize>,
  columns: Range<usize>,
}

#[derive(Debug)]
#[derive(Default)]
pub struct Column {
  pub(crate) key: Arc<str>,
  pub(crate) name: Arc<str>,
  pub(crate) width: u16,
  pub(crate) min_width: u16,
  pub(crate) max_width: u16,
  pub(crate) align: TextAlign,
  pub(crate) sort: Option<ColumnSort>,
  pub(crate) fixed: Option<ColumnFixed>,
  pub(crate) selectable: bool,
}
impl Column {
  pub fn new<S1, S2>(key: S1, name: S2) -> Self
  where
    S1: Into<Arc<str>>,
    S2: Into<Arc<str>>,
  {
    Self {
      key: key.into(),
      name: name.into(),
      ..Default::default()
    }
  }

  #[must_use]
  pub fn key(&self) -> &str {
    &self.key
  }
  #[must_use]
  pub fn name(&self) -> &str {
    &self.name
  }

  #[must_use]
  pub const fn width(mut self, width: u16) -> Self {
    self.width = width;
    self
  }
  #[must_use]
  pub const fn min_width(mut self, min_width: u16) -> Self {
    self.min_width = min_width;
    self
  }
  #[must_use]
  pub const fn max_width(mut self, max_width: u16) -> Self {
    self.max_width = max_width;
    self
  }
  #[must_use]
  pub const fn align(mut self, align: TextAlign) -> Self {
    self.align = align;
    self
  }
  #[must_use]
  pub const fn sort(mut self, sort: ColumnSort) -> Self {
    self.sort = Some(sort);
    self
  }
  #[must_use]
  pub const fn fixed(mut self, fixed: ColumnFixed) -> Self {
    self.fixed = Some(fixed);
    self
  }
  #[must_use]
  pub const fn selectable(mut self, selectable: bool) -> Self {
    self.selectable = selectable;
    self
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum ColumnSort {
  Default,
  Ascending,
  Descending,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum ColumnFixed {
  Left,
  Right,
}

#[derive(Debug)]
pub struct ColumnGroup {
  pub(crate) label: Arc<str>,
  pub(crate) span: usize,
}
impl ColumnGroup {
  pub fn new<S>(label: S, span: usize) -> Self
  where
    S: Into<Arc<str>>,
  {
    Self {
      label: label.into(),
      span,
    }
  }

  #[must_use]
  pub fn label(&self) -> &str {
    &self.label
  }
  #[must_use]
  pub const fn span(&self) -> usize {
    self.span
  }
}

fn effective_column_width(col: &Column) -> u16 {
  let mut width = if col.width > 0 {
    col.width
  } else {
    DEFAULT_COLUMN_WIDTH
  };
  if col.min_width > 0 {
    width = width.max(col.min_width);
  }
  if col.max_width > 0 {
    width = width.min(col.max_width);
  }
  width.max(1)
}

fn scroll_horizontal(scroll_handle: &ScrollHandle, delta: i32) -> bool {
  let inner = scroll_handle.0.borrow();
  let max_x = inner.content_size.width.saturating_sub(inner.bounds.width);
  let mut offset = inner.offset.borrow_mut();
  let next_x = (i32::from(offset.x)
    + delta.saturating_mul(HORIZONTAL_SCROLL_STEP))
  .clamp(0, i32::from(max_x)) as u16;
  if next_x == offset.x {
    return false;
  }
  offset.x = next_x;
  true
}

fn render_cell(col: &Column, width: u16, content: AnyElement) -> Div {
  let mut cell = div()
    .flex()
    .items_center()
    .flex_shrink(0.)
    .overflow_hidden()
    .when(col.align == TextAlign::Center, Div::justify_center)
    .when(col.align == TextAlign::Right, Div::justify_end)
    .child(content);
  cell.style().size.width = Some(taffy::Dimension::length(f32::from(width)));
  cell.style().min_size.width =
    Some(taffy::Dimension::length(f32::from(width)));
  cell
}

fn render_row_layout<F, R>(
  columns: &PreparedColumns,
  horizontal_scroll: &ScrollHandle,
  mut render_col: F,
) -> Div
where
  F: FnMut(usize) -> R,
  R: IntoElement,
{
  let left_cells = columns
    .left_fixed
    .iter()
    .map(|&col_idx| {
      render_cell(
        &columns.columns[col_idx],
        columns.widths[col_idx],
        render_col(col_idx).into_any_element(),
      )
    })
    .collect::<SmallVec<[_; 4]>>();

  let scrollable_cells = columns
    .scrollable
    .iter()
    .map(|&col_idx| {
      render_cell(
        &columns.columns[col_idx],
        columns.widths[col_idx],
        render_col(col_idx).into_any_element(),
      )
    })
    .collect::<SmallVec<[_; 16]>>();

  let right_cells = columns
    .right_fixed
    .iter()
    .map(|&col_idx| {
      render_cell(
        &columns.columns[col_idx],
        columns.widths[col_idx],
        render_col(col_idx).into_any_element(),
      )
    })
    .collect::<SmallVec<[_; 4]>>();

  let mut scrollable_inner = div()
    .flex()
    .flex_row()
    .flex_shrink(0.)
    .children(scrollable_cells);
  scrollable_inner.style().size.width = Some(taffy::Dimension::length(
    f32::from(columns.scrollable_width),
  ));
  scrollable_inner.style().min_size.width = Some(taffy::Dimension::length(
    f32::from(columns.scrollable_width),
  ));

  div()
    .flex()
    .flex_row()
    .w_full()
    .min_w(0.)
    .when(!left_cells.is_empty(), |this| {
      this.child(div().flex().flex_row().flex_shrink(0.).children(left_cells))
    })
    .child(
      div()
        .flex()
        .flex_row()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .overflow_hidden()
        .track_scroll(horizontal_scroll)
        .child(scrollable_inner),
    )
    .when(!right_cells.is_empty(), |this| {
      this.child(
        div()
          .flex()
          .flex_row()
          .flex_shrink(0.)
          .children(right_cells),
      )
    })
}

pub(crate) fn init(cx: &mut App) {
  let key_context = Some(KEY_CONTEXT);
  cx.bind_keys([
    Keybind::new(Left, [Keystroke::parse("left")], key_context),
    Keybind::new(Right, [Keystroke::parse("right")], key_context),
    Keybind::new(Up, [Keystroke::parse("up")], key_context),
    Keybind::new(Down, [Keystroke::parse("down")], key_context),
    Keybind::new(Cancel, [Keystroke::parse("esc")], key_context),
  ]);
}
