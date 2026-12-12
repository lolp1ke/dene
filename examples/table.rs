// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use dene::{
  actions,
  app::{App, AppContext as _, Application, Context},
  color::{Rgb, rgb},
  dispatch::DispatchPhase,
  element::{
    ElementExt as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StyleableElement as _,
  },
  elements::{
    Div, div,
    table::{
      Column, ColumnFixed, ColumnGroup, ColumnSort, ColumnWidth, SelectionMode,
      Table, TableAdapter, TableCellState, TableEvent, TableHeaderState,
      TableSelection, TableState,
    },
  },
  entity::Entity,
  focus::{FocusHandle, Focusable},
  keybind::{Keybind, Keystroke},
  style::TextAlign,
  window::{Window, WindowOptions},
};

actions! {
  [
    Quit,
  ]
}

const BG_APP: u32 = 0x11141c;
const BG_TABLE: u32 = 0x181c26;
const BG_BUTTON: u32 = 0x262d3d;
const BG_BUTTON_ACTIVE: u32 = 0x9e3b4f;
const BG_HEADER_FIXED: u32 = 0x2a3142;
const BG_HEADER_SCROLL: u32 = 0x212736;
const BG_HEADER_ACTIVE: u32 = 0x33415c;
const BG_HEADER_SELECTED: u32 = 0x3b6e8c;
const BG_SELECTED: u32 = 0x2d6a4f;
const BG_CONFIRMED: u32 = 0x5c3d6e;
const BG_CROSSHAIR: u32 = 0x232a3b;

const FG_TEXT: u32 = 0xe6edf3;
const FG_MUTED: u32 = 0x8b949e;
const FG_ACCENT: u32 = 0x79c0ff;
const FG_BORDER: u32 = 0x3b4459;
const FG_SELECTED: u32 = 0xffffff;

const CATALOG_SEEDS: &[CatalogSeed] = &[
  CatalogSeed {
    title: "one piece",
    kind: MediaKind::Manga,
    creator: "eiichiro oda",
    year: 1997,
    episodes: 1172,
    genre: "adventure",
    studio: "shueisha",
    region: "jp",
    notes: "long-running grand line saga with huge worldbuilding",
    rating: 10.0,
  },
  CatalogSeed {
    title: "breaking bad",
    kind: MediaKind::Series,
    creator: "vince gilligan",
    year: 2008,
    episodes: 62,
    genre: "crime drama",
    studio: "sony pictures",
    region: "us",
    notes: "chemistry teacher turns high-stakes empire builder",
    rating: 9.5,
  },
  CatalogSeed {
    title: "berserk",
    kind: MediaKind::Manga,
    creator: "kentaro miura",
    year: 1989,
    episodes: 376,
    genre: "dark fantasy",
    studio: "hakusensha",
    region: "jp",
    notes: "relentless ink detail and golden age character arc",
    rating: 9.5,
  },
  CatalogSeed {
    title: "the wire",
    kind: MediaKind::Series,
    creator: "david simon",
    year: 2002,
    episodes: 60,
    genre: "crime drama",
    studio: "hbo",
    region: "us",
    notes: "baltimore institutions examined season by season",
    rating: 9.3,
  },
  CatalogSeed {
    title: "vagabond",
    kind: MediaKind::Manga,
    creator: "takehiko inoue",
    year: 1998,
    episodes: 327,
    genre: "historical",
    studio: "kodansha",
    region: "jp",
    notes: "contemplative brush artwork following musashi",
    rating: 9.2,
  },
  CatalogSeed {
    title: "monster",
    kind: MediaKind::Anime,
    creator: "naoki urasawa",
    year: 2004,
    episodes: 74,
    genre: "thriller",
    studio: "madhouse",
    region: "jp",
    notes: "post-cold-war medical mystery across central europe",
    rating: 9.1,
  },
  CatalogSeed {
    title: "vinland saga",
    kind: MediaKind::Anime,
    creator: "makoto yukimura",
    year: 2019,
    episodes: 48,
    genre: "historical",
    studio: "wit / mappa",
    region: "jp",
    notes: "revenge epic that evolves into quiet redemption",
    rating: 9.0,
  },
  CatalogSeed {
    title: "severance",
    kind: MediaKind::Series,
    creator: "dan erickson",
    year: 2022,
    episodes: 19,
    genre: "sci-fi",
    studio: "red hour",
    region: "us",
    notes: "clean minimalist corridors hiding corporate mystery",
    rating: 8.7,
  },
  CatalogSeed {
    title: "andor",
    kind: MediaKind::Series,
    creator: "tony gilroy",
    year: 2022,
    episodes: 24,
    genre: "sci-fi",
    studio: "lucasfilm",
    region: "uk",
    notes: "grounded espionage thriller built on tension",
    rating: 8.6,
  },
  CatalogSeed {
    title: "spirited away",
    kind: MediaKind::Film,
    creator: "hayao miyazaki",
    year: 2001,
    episodes: 1,
    genre: "fantasy",
    studio: "studio ghibli",
    region: "jp",
    notes: "hand-drawn bathhouse spirits and coming of age",
    rating: 8.6,
  },
  CatalogSeed {
    title: "parasite",
    kind: MediaKind::Film,
    creator: "bong joon-ho",
    year: 2019,
    episodes: 1,
    genre: "thriller",
    studio: "barunson e&a",
    region: "kr",
    notes: "razor-sharp class satire with escalating twists",
    rating: 8.5,
  },
  CatalogSeed {
    title: "dune: part two",
    kind: MediaKind::Film,
    creator: "denis villeneuve",
    year: 2024,
    episodes: 1,
    genre: "sci-fi",
    studio: "legendary",
    region: "ca",
    notes: "monumental desert cinematography and sound design",
    rating: 8.5,
  },
  CatalogSeed {
    title: "frieren",
    kind: MediaKind::Anime,
    creator: "kanehito yamada",
    year: 2023,
    episodes: 28,
    genre: "fantasy",
    studio: "madhouse",
    region: "jp",
    notes: "reflective journey after the hero party disbands",
    rating: 9.1,
  },
  CatalogSeed {
    title: "blade runner 2049",
    kind: MediaKind::Film,
    creator: "denis villeneuve",
    year: 2017,
    episodes: 1,
    genre: "neo-noir",
    studio: "alcon",
    region: "us",
    notes: "rain-soaked synth atmosphere and memory questions",
    rating: 8.0,
  },
  CatalogSeed {
    title: "cowboy bebop",
    kind: MediaKind::Anime,
    creator: "shinichiro watanabe",
    year: 1998,
    episodes: 26,
    genre: "space western",
    studio: "sunrise",
    region: "jp",
    notes: "jazz-fueled bounty hunter vignettes in orbit",
    rating: 8.9,
  },
];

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
      cx.new_entity(|cx| TableExample::new(window, cx))
    });
  });
}

struct TableExample {
  table_state: Entity<TableState<CatalogAdapter>>,
  status: Arc<str>,
}
impl TableExample {
  fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let this = cx.entity();
    let table_state = cx.new_entity(|cx| {
      TableState::new(CatalogAdapter::new(), window, cx)
        .with_selection_mode(SelectionMode::Row)
    });

    cx.on_event(&table_state, {
      let this = this.clone();
      move |_, event: &TableEvent, cx| {
        let last_event: Arc<str> = match *event {
          TableEvent::SelectedRow(row) => {
            format!("event: selected row {}", row).into()
          }
          TableEvent::SelectedColumn(col) => {
            format!("event: selected col {}", col).into()
          }
          TableEvent::SelectedCell(row, col) => {
            format!("event: selected cell ({}, {})", row, col).into()
          }
          TableEvent::Submit(idx) => {
            format!("event: submitted ({}, {})", idx.row, idx.col).into()
          }
          TableEvent::ClearSelection => "event: clear selection".into(),
        };

        this.update(cx, |this, cx| {
          this.status = last_event;
          cx.notify();
        });
        true
      }
    });

    window.focus(&table_state.focus_handle(cx));

    Self {
      table_state,
      status: "event: none".into(),
    }
  }

  fn render_toolbar(&self, cx: &Context<Self>) -> Div {
    let state = self.table_state.read(cx);
    let adapter = state.adapter();
    let is_loading = adapter.is_loading;
    let is_empty = adapter.is_empty;
    let selection_mode = state.selection_mode();
    let sort_label = adapter.active_sort_label();
    let rows_count = adapter.rows_count(cx);

    let table = self.table_state.clone();
    let loading_btn = toolbar_button(
      format!("loading: {}", if is_loading { "on" } else { "off" }),
      is_loading,
      move |cx| {
        table.update(cx, |state, cx| {
          let next = !state.adapter().is_loading;
          state.adapter_mut().is_loading = next;
          cx.notify();
        });
      },
    );

    let table = self.table_state.clone();
    let empty_btn = toolbar_button(
      format!("empty: {}", if is_empty { "on" } else { "off" }),
      is_empty,
      move |cx| {
        table.update(cx, |state, cx| {
          let next = !state.adapter().is_empty;
          state.adapter_mut().is_empty = next;
          cx.notify();
        });
      },
    );

    let table = self.table_state.clone();
    let mode_btn = toolbar_button(
      format!("mode: {}", selection_mode_label(selection_mode)),
      false,
      move |cx| {
        table.update(cx, |state, cx| {
          let next = match state.selection_mode() {
            SelectionMode::Row => SelectionMode::Column,
            SelectionMode::Column => SelectionMode::Cell,
            SelectionMode::Cell => SelectionMode::Row,
          };
          state.set_selection_mode(next, cx);
        });
      },
    );

    let table = self.table_state.clone();
    let sort_btn =
      toolbar_button(format!("sort: {}", sort_label), false, move |cx| {
        table.update(cx, |state, cx| {
          state.adapter_mut().cycle_rating_sort();
          cx.notify();
        });
      });

    let selection_buttons = (rows_count > 0
      || selection_mode == SelectionMode::Column)
      .then(|| self.render_selection_buttons());

    div()
      .w_full()
      .flex()
      .flex_row()
      .flex_shrink(0.)
      .gap_x(1.)
      .px(1.)
      .child(loading_btn)
      .child(empty_btn)
      .child(mode_btn)
      .child(sort_btn)
      .children(selection_buttons)
  }

  fn render_selection_buttons(&self) -> Div {
    let table = self.table_state.clone();
    let first_btn = toolbar_button("select first", false, move |cx| {
      table.update(cx, |state, cx| match state.selection_mode() {
        SelectionMode::Row => state.set_selected_row(Some(0), cx),
        SelectionMode::Column => {
          if let Some(col) = state.adapter().first_selectable_col() {
            state.set_selected_column(Some(col), cx);
          }
        }
        SelectionMode::Cell => {
          if let Some(col) = state.adapter().first_selectable_col() {
            state.set_selected_cell(Some((0, col)), cx);
          }
        }
      });
    });

    let table = self.table_state.clone();
    let last_btn = toolbar_button("select last", false, move |cx| {
      table.update(cx, |state, cx| match state.selection_mode() {
        SelectionMode::Row => {
          let count = state.adapter().rows_count(cx);
          if let Some(last) = count.checked_sub(1) {
            state.set_selected_row(Some(last), cx);
          }
        }
        SelectionMode::Column => {
          if let Some(col) = state.adapter().last_selectable_col() {
            state.set_selected_column(Some(col), cx);
          }
        }
        SelectionMode::Cell => {
          let count = state.adapter().rows_count(cx);
          if let Some(last_row) = count.checked_sub(1)
            && let Some(col) = state.adapter().last_selectable_col()
          {
            state.set_selected_cell(Some((last_row, col)), cx);
          }
        }
      });
    });

    let table = self.table_state.clone();
    let clear_btn = toolbar_button("clear", false, move |cx| {
      table.update(cx, |state, cx| {
        state.clear_selection(cx);
      });
    });

    div()
      .flex()
      .flex_row()
      .gap_x(1.)
      .child(first_btn)
      .child(last_btn)
      .child(clear_btn)
  }

  fn render_column_groups(&self, cx: &Context<Self>) -> Div {
    let groups = &self.table_state.read(cx).adapter().groups;
    let total_span: usize = groups.iter().map(ColumnGroup::span).sum();

    div()
      .w_full()
      .flex()
      .flex_row()
      .flex_shrink(0.)
      .gap_x(2.)
      .px(1.)
      .fg(rgb(FG_MUTED))
      .child(format!("groups ({} cols):", total_span))
      .children(
        groups
          .iter()
          .map(|group| format!("{}[{}]", group.label(), group.span())),
      )
  }

  fn render_status_bar(&self, cx: &Context<Self>) -> Div {
    let state = self.table_state.read(cx);
    let adapter = state.adapter();
    let rows_count = adapter.rows_count(cx);
    let cols_count = adapter.columns_count(cx);
    let selected = match state.selection() {
      Some(TableSelection::Row(row)) => format!("row #{}", row + 1),
      Some(TableSelection::Column(col)) => format!(
        "col {}",
        adapter.columns.get(col).map_or("?", |spec| spec.name)
      ),
      Some(TableSelection::Cell { row, col }) => format!(
        "cell (#{}, {})",
        row + 1,
        adapter.columns.get(col).map_or("?", |spec| spec.name)
      ),
      None => "none".to_string(),
    };
    let mode = selection_mode_label(state.selection_mode());
    let visible_rows = state.visible_rows();
    let visible_cols = state.visible_columns();

    div()
      .w_full()
      .flex()
      .flex_row()
      .flex_shrink(0.)
      .justify_between()
      .px(1.)
      .fg(rgb(FG_ACCENT))
      .child(self.status.clone())
      .child(div().fg(rgb(FG_MUTED)).child(format!(
        "sel: {} | mode: {} | rows: {}..{}/{} | scroll cols: {}..{} (total {})",
        selected,
        mode,
        visible_rows.start,
        visible_rows.end,
        rows_count,
        visible_cols.start,
        visible_cols.end,
        cols_count,
      )))
  }
}
impl Render for TableExample {
  fn render(
    &mut self,
    _: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let toolbar = self.render_toolbar(cx);
    let group_bar = self.render_column_groups(cx);
    let status_bar = self.render_status_bar(cx);

    div()
      .size_full()
      .flex()
      .flex_col()
      .bg(rgb(BG_APP))
      .fg(rgb(FG_TEXT))
      .child(toolbar)
      .child(group_bar)
      .child(
        div()
          .flex_grow(1.)
          .flex_basis(0.)
          .min_h(0.)
          .w_full()
          .border()
          .fg(rgb(FG_BORDER))
          .child(
            Table::new(&self.table_state)
              .bg(rgb(BG_TABLE))
              .fg(rgb(FG_TEXT)),
          ),
      )
      .child(status_bar)
  }
}
impl Focusable for TableExample {
  fn focus_handle(&self, cx: &App) -> FocusHandle {
    self.table_state.focus_handle(cx)
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum MediaKind {
  Anime,
  Film,
  Manga,
  Series,
}
impl MediaKind {
  const fn as_str(self) -> &'static str {
    match self {
      Self::Anime => "anime",
      Self::Film => "film",
      Self::Manga => "manga",
      Self::Series => "series",
    }
  }
}

struct CatalogSeed {
  title: &'static str,
  kind: MediaKind,
  creator: &'static str,
  year: u16,
  episodes: u32,
  genre: &'static str,
  studio: &'static str,
  region: &'static str,
  notes: &'static str,
  rating: f32,
}

#[derive(Debug)]
#[derive(Clone)]
struct CatalogRow {
  id: usize,
  title: Arc<str>,
  kind: MediaKind,
  creator: Arc<str>,
  year: u16,
  episodes: u32,
  genre: Arc<str>,
  studio: Arc<str>,
  region: Arc<str>,
  notes: Arc<str>,
  rating: f32,
}

#[derive(Debug)]
#[derive(Clone)]
struct ColumnSpec {
  key: &'static str,
  name: &'static str,
  width: ColumnWidth,
  min_width: u16,
  max_width: u16,
  align: TextAlign,
  fixed: Option<ColumnFixed>,
  sort: Option<ColumnSort>,
  is_selectable: bool,
}
impl ColumnSpec {
  const fn new(key: &'static str, name: &'static str) -> Self {
    Self {
      key,
      name,
      width: ColumnWidth::Auto,
      min_width: 0,
      max_width: 0,
      align: TextAlign::Left,
      fixed: None,
      sort: None,
      is_selectable: true,
    }
  }

  const fn width(mut self, width: ColumnWidth) -> Self {
    self.width = width;
    self
  }

  const fn min_width(mut self, min_width: u16) -> Self {
    self.min_width = min_width;
    self
  }

  const fn max_width(mut self, max_width: u16) -> Self {
    self.max_width = max_width;
    self
  }

  const fn align(mut self, align: TextAlign) -> Self {
    self.align = align;
    self
  }

  const fn fixed(mut self, fixed: ColumnFixed) -> Self {
    self.fixed = Some(fixed);
    self
  }

  const fn sort(mut self, sort: ColumnSort) -> Self {
    self.sort = Some(sort);
    self
  }

  const fn selectable(mut self, is_selectable: bool) -> Self {
    self.is_selectable = is_selectable;
    self
  }

  fn to_column(&self) -> Column {
    let mut column = Column::new(self.key, self.name)
      .width(self.width)
      .align(self.align)
      .selectable(self.is_selectable);

    if self.min_width > 0 {
      column = column.min_width(self.min_width);
    }
    if self.max_width > 0 {
      column = column.max_width(self.max_width);
    }
    if let Some(fixed) = self.fixed {
      column = column.fixed(fixed);
    }
    if let Some(sort) = self.sort {
      column = column.sort(sort);
    }

    column
  }
}

struct CatalogAdapter {
  columns: Vec<ColumnSpec>,
  groups: Vec<ColumnGroup>,
  rows: Vec<CatalogRow>,
  is_loading: bool,
  is_empty: bool,
}
impl CatalogAdapter {
  fn new() -> Self {
    Self {
      columns: build_column_specs(),
      groups: vec![
        ColumnGroup::new("pinned-left", 2),
        ColumnGroup::new("metadata", 5),
        ColumnGroup::new("production", 3),
        ColumnGroup::new("pinned-right", 1),
      ],
      rows: build_catalog_rows(),
      is_loading: false,
      is_empty: false,
    }
  }

  fn first_selectable_col(&self) -> Option<usize> {
    self.columns.iter().position(|col| col.is_selectable)
  }

  fn last_selectable_col(&self) -> Option<usize> {
    self.columns.iter().rposition(|col| col.is_selectable)
  }

  fn active_sort_label(&self) -> String {
    let active: Vec<String> = self
      .columns
      .iter()
      .filter_map(|col| {
        let sort = col.sort?;
        (sort != ColumnSort::Default)
          .then(|| format!("{} {}", col.name, sort_glyph(sort)))
      })
      .collect();

    if active.is_empty() {
      "default".to_string()
    } else {
      active.join(", ")
    }
  }

  fn cycle_rating_sort(&mut self) {
    if let Some(col_idx) =
      self.columns.iter().position(|col| col.key == "rating")
    {
      self.cycle_column_sort(col_idx);
    }
  }

  fn cycle_column_sort(&mut self, col_idx: usize) {
    let Some(current_sort) = self.columns.get(col_idx).and_then(|col| col.sort)
    else {
      return;
    };

    let next_sort = match current_sort {
      ColumnSort::Default => ColumnSort::Ascending,
      ColumnSort::Ascending => ColumnSort::Descending,
      ColumnSort::Descending => ColumnSort::Default,
    };

    for (idx, col) in self.columns.iter_mut().enumerate() {
      if col.sort.is_some() {
        col.sort = Some(if idx == col_idx {
          next_sort
        } else {
          ColumnSort::Default
        });
      }
    }

    let key = self.columns[col_idx].key;
    self.apply_sort(key, next_sort);
  }

  fn apply_sort(&mut self, key: &str, sort: ColumnSort) {
    if sort == ColumnSort::Default {
      self.rows.sort_by_key(|row| row.id);
      return;
    }

    self.rows.sort_by(|lhs, rhs| {
      let ord = match key {
        "title" => lhs.title.cmp(&rhs.title),
        "kind" => lhs.kind.cmp(&rhs.kind),
        "year" => lhs.year.cmp(&rhs.year),
        "episodes" => lhs.episodes.cmp(&rhs.episodes),
        "rating" => lhs.rating.total_cmp(&rhs.rating),
        _ => lhs.id.cmp(&rhs.id),
      };

      match sort {
        ColumnSort::Descending => ord.reverse(),
        ColumnSort::Default | ColumnSort::Ascending => ord,
      }
      .then_with(|| lhs.id.cmp(&rhs.id))
    });
  }
}
impl TableAdapter for CatalogAdapter {
  fn columns_count(&self, _: &App) -> usize {
    self.columns.len()
  }

  fn rows_count(&self, _: &App) -> usize {
    if self.is_empty { 0 } else { self.rows.len() }
  }

  fn column(&self, col_idx: usize, _: &App) -> Column {
    self
      .columns
      .get(col_idx)
      .map_or_else(|| Column::new("unknown", "unknown"), ColumnSpec::to_column)
  }

  fn loading(&self, _: &App) -> bool {
    self.is_loading
  }

  fn render_loading(
    &mut self,
    _: &mut Window,
    _: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    div()
      .size_full()
      .flex()
      .items_center()
      .justify_center()
      .fg(rgb(FG_ACCENT))
      .child("loading catalog table...")
  }

  fn render_empty(
    &mut self,
    _: &mut Window,
    _: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    div()
      .size_full()
      .flex()
      .items_center()
      .justify_center()
      .fg(rgb(FG_MUTED))
      .child("no catalog rows (click empty to restore)")
  }

  fn render_th(
    &mut self,
    col_idx: usize,
    header_state: TableHeaderState,
    _: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    let Some(spec) = self.columns.get(col_idx) else {
      return div().px(1.).child("---");
    };
    let align = spec.align;
    let sort = spec.sort;
    let is_fixed = spec.fixed.is_some();
    let is_selectable = spec.is_selectable;
    let bg = if header_state.is_selected {
      rgb(BG_HEADER_SELECTED)
    } else if header_state.is_confirmed {
      rgb(BG_CONFIRMED)
    } else if header_state.has_selected_cell {
      rgb(BG_HEADER_ACTIVE)
    } else if is_fixed {
      rgb(BG_HEADER_FIXED)
    } else {
      rgb(BG_HEADER_SCROLL)
    };
    let fg = if header_state.is_selected || header_state.is_confirmed {
      rgb(FG_SELECTED)
    } else if !is_selectable {
      rgb(FG_MUTED)
    } else {
      rgb(FG_ACCENT)
    };

    let label = match sort {
      Some(sort) => format!("{} {}", spec.name, sort_glyph(sort)),
      None => spec.name.to_string(),
    };

    let table = cx.entity();
    on_left_click(
      div()
        .w_full()
        .flex()
        .when(align == TextAlign::Center, Div::justify_center)
        .when(align == TextAlign::Right, Div::justify_end)
        .px(1.)
        .bg(bg)
        .fg(fg)
        .child(label),
      move |cx| {
        table.update(cx, |state, cx| {
          if state.selection_mode() == SelectionMode::Column {
            state.set_selected_column(Some(col_idx), cx);
          } else if sort.is_some() {
            state.adapter_mut().cycle_column_sort(col_idx);
            cx.notify();
          }
        });
      },
    )
  }

  fn render_td(
    &mut self,
    row_idx: usize,
    col_idx: usize,
    cell_state: TableCellState,
    _: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    let Some(row) = self.rows.get(row_idx) else {
      return div().px(1.).child("---");
    };
    let Some(spec) = self.columns.get(col_idx) else {
      return div().px(1.).child("---");
    };

    let align = spec.align;
    let is_selectable = spec.is_selectable;
    let is_crosshair = !cell_state.is_selected
      && (cell_state.is_row_selected || cell_state.is_column_selected);

    let value = match spec.key {
      "id" => {
        if cell_state.is_row_selected {
          format!(">{}", row.id)
        } else {
          format!("{}", row.id)
        }
      }
      "title" => row.title.to_string(),
      "kind" => row.kind.as_str().to_string(),
      "creator" => row.creator.to_string(),
      "year" => format!("{}", row.year),
      "episodes" => format!("{}", row.episodes),
      "genre" => row.genre.to_string(),
      "studio" => row.studio.to_string(),
      "region" => row.region.to_string(),
      "notes" => row.notes.to_string(),
      "rating" => format!("{:.1}", row.rating),
      _ => "---".to_string(),
    };

    let table = cx.entity();
    let cell = div()
      .w_full()
      .flex()
      .when(align == TextAlign::Center, Div::justify_center)
      .when(align == TextAlign::Right, Div::justify_end)
      .px(1.)
      .when(
        !is_selectable && !cell_state.is_selected && !cell_state.is_confirmed,
        |this| this.fg(rgb(FG_MUTED)),
      )
      .when(is_crosshair, |this| this.bg(rgb(BG_CROSSHAIR)))
      .when(cell_state.is_confirmed && !cell_state.is_selected, |this| {
        this.bg(rgb(BG_CONFIRMED)).fg(rgb(FG_SELECTED))
      })
      .when(cell_state.is_selected, |this| {
        this.bg(rgb(BG_SELECTED)).fg(rgb(FG_SELECTED))
      })
      .child(value);

    on_left_click(cell, move |cx| {
      table.update(cx, |state, cx| match state.selection_mode() {
        SelectionMode::Row => state.set_selected_row(Some(row_idx), cx),
        SelectionMode::Column => state.set_selected_column(Some(col_idx), cx),
        SelectionMode::Cell => {
          state.set_selected_cell(Some((row_idx, col_idx)), cx);
        }
      });
    })
  }
}

#[expect(
  clippy::default_trait_access,
  reason = "MouseButton is not publicly re-exported by dene"
)]
fn on_left_click<F>(element: Div, on_click: F) -> Div
where
  F: 'static + Fn(&mut App),
{
  element.on_mouse_button_down(Default::default(), move |_, _, cx| {
    on_click(cx);
  })
}

fn toolbar_button<S, F>(label: S, is_active: bool, on_click: F) -> Div
where
  S: IntoElement,
  F: 'static + Fn(&mut App),
{
  let bg: Rgb = if is_active {
    rgb(BG_BUTTON_ACTIVE)
  } else {
    rgb(BG_BUTTON)
  };

  on_left_click(
    div().px(1.).bg(bg).fg(rgb(FG_SELECTED)).child(label),
    move |cx| {
      cx.prevent_default();
      on_click(cx);
    },
  )
}

const fn selection_mode_label(mode: SelectionMode) -> &'static str {
  match mode {
    SelectionMode::Row => "row",
    SelectionMode::Column => "column",
    SelectionMode::Cell => "cell",
  }
}

const fn sort_glyph(sort: ColumnSort) -> &'static str {
  match sort {
    ColumnSort::Default => "-",
    ColumnSort::Ascending => "^",
    ColumnSort::Descending => "v",
  }
}

fn build_column_specs() -> Vec<ColumnSpec> {
  vec![
    ColumnSpec::new("id", "#")
      .width(ColumnWidth::Fixed(6))
      .align(TextAlign::Right)
      .fixed(ColumnFixed::Left)
      .selectable(false),
    // percent width clamped between min_width and max_width.
    ColumnSpec::new("title", "title")
      .width(ColumnWidth::Percent(0.22))
      .min_width(18)
      .max_width(32)
      .align(TextAlign::Left)
      .fixed(ColumnFixed::Left)
      .sort(ColumnSort::Default),
    // fixed width < min_width exercises column min_width clamping.
    ColumnSpec::new("kind", "kind")
      .width(ColumnWidth::Fixed(4))
      .min_width(10)
      .align(TextAlign::Center)
      .sort(ColumnSort::Default),
    // auto width exercises default column width fallback.
    ColumnSpec::new("creator", "creator").align(TextAlign::Left),
    ColumnSpec::new("year", "year")
      .width(ColumnWidth::Fixed(8))
      .align(TextAlign::Center)
      .sort(ColumnSort::Descending),
    ColumnSpec::new("episodes", "eps")
      .width(ColumnWidth::Fixed(8))
      .align(TextAlign::Right)
      .sort(ColumnSort::Default),
    ColumnSpec::new("genre", "genre")
      .width(ColumnWidth::Flex(1.0))
      .min_width(12)
      .max_width(22)
      .align(TextAlign::Left),
    ColumnSpec::new("studio", "studio")
      .width(ColumnWidth::Flex(1.0))
      .min_width(14)
      .max_width(24)
      .align(TextAlign::Left),
    ColumnSpec::new("region", "region")
      .width(ColumnWidth::Fixed(8))
      .align(TextAlign::Center),
    // flex column with higher weight that expands into remaining width.
    ColumnSpec::new("notes", "notes")
      .width(ColumnWidth::Flex(2.0))
      .min_width(24)
      .align(TextAlign::Left)
      .selectable(false),
    ColumnSpec::new("rating", "rating")
      .width(ColumnWidth::Fixed(11))
      .align(TextAlign::Right)
      .fixed(ColumnFixed::Right)
      .sort(ColumnSort::Ascending),
  ]
}

fn build_catalog_rows() -> Vec<CatalogRow> {
  let editions = ["", " [arc ii]", " [director cut]", " [remaster]"];
  let mut rows = Vec::with_capacity(CATALOG_SEEDS.len() * editions.len());

  for (edition_idx, suffix) in editions.iter().enumerate() {
    for seed in CATALOG_SEEDS {
      let id = rows.len() + 1;
      let year_offset = edition_idx as u16;
      let rating_step = (edition_idx as f32) * 0.1;
      let title: Arc<str> = if suffix.is_empty() {
        seed.title.into()
      } else {
        format!("{}{}", seed.title, suffix).into()
      };

      rows.push(CatalogRow {
        id,
        title,
        kind: seed.kind,
        creator: seed.creator.into(),
        year: seed.year + year_offset,
        episodes: seed.episodes + (edition_idx as u32) * 4,
        genre: seed.genre.into(),
        studio: seed.studio.into(),
        region: seed.region.into(),
        notes: seed.notes.into(),
        rating: (seed.rating - rating_step).max(1.0),
      });
    }
  }

  rows
}
