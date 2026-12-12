// SPDX-License-Identifier: Apache-2.0

use std::{
  io::{IsTerminal as _, Stdout, Write as _, stdin, stdout},
  sync::{
    OnceLock,
    atomic::{self, AtomicBool},
  },
};

use crossterm::{cursor, event, execute, queue, style, terminal};
use parking_lot::RwLock;
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr as _};

use crate::{Color, Rect, Rgb};

pub(crate) static TERMINAL: OnceLock<RwLock<Terminal>> = OnceLock::new();
static GRAPHEME_CLUSTERING: AtomicBool = AtomicBool::new(false);

const ENABLE_GRAPHEME_CLUSTERING: &str = "\x1b[?2027h";
const DISABLE_GRAPHEME_CLUSTERING: &str = "\x1b[?2027l";
const GRAPHEME_CLUSTER_PROBE: &str =
  "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}";

#[inline]
pub(crate) fn get_terminal() -> &'static RwLock<Terminal> {
  TERMINAL.get().expect("call `Terminal::new()` first")
}

/// display width in terminal cells for a single grapheme cluster.
#[inline]
pub(crate) fn grapheme_width(grapheme: &str) -> usize {
  if grapheme.is_empty() {
    return 0;
  }
  if grapheme.len() == 1 {
    return 1;
  }
  if grapheme.chars().any(char::is_control) {
    return 1;
  }
  if GRAPHEME_CLUSTERING.load(atomic::Ordering::Relaxed) {
    grapheme.width()
  } else {
    // terminals without mode 2027 advance per codepoint rather than collapsing
    // ZWJ / modifier sequences into a single 2-cell glyph.
    grapheme.chars().filter_map(UnicodeWidthChar::width).sum()
  }
}

/// display width in terminal cells for a string.
#[inline]
pub(crate) fn str_width(text: &str) -> usize {
  if is_plain_ascii(text) {
    return text.len();
  }
  text.graphemes(true).map(grapheme_width).sum()
}

bitflags::bitflags! {
  #[derive(Debug)]
  #[derive(Clone, Copy)]
  #[derive(PartialEq, Eq)]
  #[derive(Default)]
  pub(crate) struct CellAttrs: u8 {
    const DIM = 1 << 0;
    const UNDERLINE = 1 << 1;
    const REVERSE = 1 << 2;
  }
}

#[derive(Debug)]
pub(crate) struct Terminal {
  pub(crate) stdout: Stdout,
  width: u16,
  height: u16,

  pub(crate) clip_rect_stack: Vec<Rect>,
  pub(crate) draw_offset: (i64, i64),
  fg_stack: Vec<Color>,

  front: Buffer,
  back: Buffer,
}
impl Terminal {
  pub(crate) fn new() -> Self {
    let mut stdout = stdout();
    _ = terminal::enable_raw_mode();
    _ = execute!(
      stdout,
      terminal::EnterAlternateScreen,
      style::ResetColor,
      style::SetAttribute(style::Attribute::Reset),
      terminal::Clear(terminal::ClearType::All),
      cursor::Hide,
    );
    let (width, height) = Self::size();
    let grapheme_clustering = detect_grapheme_clustering(&mut stdout, width);
    GRAPHEME_CLUSTERING.store(grapheme_clustering, atomic::Ordering::Relaxed);

    _ = execute!(
      stdout,
      event::PushKeyboardEnhancementFlags(
        event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
          | event::KeyboardEnhancementFlags::REPORT_EVENT_TYPES
          | event::KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
          | event::KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
      ),
      event::EnableMouseCapture,
    );

    Self::with_size(stdout, width, height)
  }

  fn with_size(stdout: Stdout, width: u16, height: u16) -> Self {
    let buf_len = width as usize * height as usize;

    Self {
      stdout,
      width,
      height,
      clip_rect_stack: Vec::new(),
      draw_offset: (0, 0),
      fg_stack: Vec::new(),
      front: Buffer::new(buf_len),
      back: Buffer::new(buf_len),
    }
  }

  pub(crate) fn resize(&mut self, width: u16, height: u16) {
    self.width = width;
    self.height = height;
    let len = usize::from(width) * usize::from(height);
    self.front = Buffer::new(len);
    for cell in &mut self.front.cells {
      cell.symbol = "\0".into();
    }
    self.back = Buffer::new(len);
    self.clip_rect_stack.clear();
    self.draw_offset = (0, 0);
    self.fg_stack.clear();
  }

  pub(crate) fn visible_bounds(&self, bounds: Rect) -> Rect {
    let x = self.draw_offset.0.saturating_add(i64::from(bounds.x));
    let y = self.draw_offset.1.saturating_add(i64::from(bounds.y));
    let mut left = x.clamp(0, i64::from(self.width));
    let mut top = y.clamp(0, i64::from(self.height));
    let mut right = x
      .saturating_add(i64::from(bounds.width))
      .clamp(0, i64::from(self.width));
    let mut bottom = y
      .saturating_add(i64::from(bounds.height))
      .clamp(0, i64::from(self.height));
    for clip in &self.clip_rect_stack {
      left = left.max(i64::from(clip.x).min(i64::from(self.width)));
      top = top.max(i64::from(clip.y).min(i64::from(self.height)));
      right = right.min(i64::from(clip.x) + i64::from(clip.width));
      bottom = bottom.min(i64::from(clip.y) + i64::from(clip.height));
    }
    Rect {
      x: left as u16,
      y: top as u16,
      width: (right - left).max(0) as u16,
      height: (bottom - top).max(0) as u16,
    }
  }

  pub(crate) fn push_clip(&mut self, bounds: Rect) {
    self.push_clip_axes(bounds, true, true);
  }

  pub(crate) fn push_clip_axes(&mut self, bounds: Rect, x: bool, y: bool) {
    let mut clip = self.visible_bounds(bounds);
    if !x {
      clip.x = 0;
      clip.width = self.width;
    }
    if !y {
      clip.y = 0;
      clip.height = self.height;
    }
    self.clip_rect_stack.push(clip);
  }

  pub(crate) fn push_fg(&mut self, color: Color) {
    self.fg_stack.push(color);
  }

  pub(crate) fn pop_fg(&mut self) {
    self.fg_stack.pop();
  }

  fn current_fg(&self) -> Color {
    self.fg_stack.last().copied().unwrap_or(Color::Reset)
  }

  pub(crate) fn clear(&mut self) {
    self.fg_stack.clear();
    self.back.clear();
  }
  pub(crate) fn render(&mut self) {
    let cols = usize::from(self.width);
    let rows = usize::from(self.height);
    if cols == 0 || rows == 0 {
      return;
    }

    let mut cur_fg = Color::Reset;
    let mut cur_bg = Color::Reset;
    let mut cur_attrs = CellAttrs::empty();
    let mut changed = false;
    let mut text = String::with_capacity(64);

    for row in 0..rows {
      let row_start = row * cols;
      let row_end = row_start + cols;
      let y = row as u16;
      let mut idx = row_start;

      while idx < row_end {
        if self.back.cells[idx] == self.front.cells[idx] {
          idx += 1;
          continue;
        }

        // never start printing at a continuation cell; back up to the head cell
        // so the full wide grapheme is repainted intact.
        let trigger = idx;
        while idx > row_start && self.back.cells[idx].width == 0 {
          idx -= 1;
        }

        changed = true;
        let x = (idx - row_start) as u16;
        let fg = self.back.cells[idx].fg;
        let bg = self.back.cells[idx].bg;
        let attrs = self.back.cells[idx].attrs;
        text.clear();

        while idx < row_end {
          let cell = &self.back.cells[idx];
          let width = usize::from(cell.width).max(1);
          let cell_end = (idx + width).min(row_end);

          if cell.fg != fg || cell.bg != bg || cell.attrs != attrs {
            break;
          }
          let cell_changed = (idx..cell_end)
            .any(|pos| self.back.cells[pos] != self.front.cells[pos]);
          if !cell_changed {
            break;
          }

          let needs_resync = width > 1
            || (cell.symbol.len() > 1 && cell.symbol.chars().nth(1).is_some());
          text.push_str(&cell.symbol);
          idx = cell_end.max(trigger + 1);

          // force a fresh cursor::MoveTo after wide or multi-codepoint
          // graphemes so any remaining terminal width disagreement cannot shift
          // later cells or borders on the same row.
          if needs_resync {
            break;
          }
        }

        _ = queue!(self.stdout, cursor::MoveTo(x, y));
        if attrs != cur_attrs {
          queue_attr_diff(&mut self.stdout, cur_attrs, attrs);
          cur_attrs = attrs;
        }
        if fg != cur_fg {
          _ = queue!(self.stdout, style::SetForegroundColor(fg.into()));
          cur_fg = fg;
        }
        if bg != cur_bg {
          _ = queue!(self.stdout, style::SetBackgroundColor(bg.into()));
          cur_bg = bg;
        }

        _ = queue!(self.stdout, style::Print(&text));
      }
    }
    if changed {
      _ = queue!(self.stdout, style::ResetColor);
      _ = queue!(self.stdout, style::SetAttribute(style::Attribute::Reset));
    }

    _ = self.stdout.flush();
    std::mem::swap(&mut self.front, &mut self.back);
  }
  pub(crate) fn restore(&mut self) {
    if GRAPHEME_CLUSTERING.swap(false, atomic::Ordering::Relaxed) {
      _ = self
        .stdout
        .write_all(DISABLE_GRAPHEME_CLUSTERING.as_bytes());
    }
    _ = terminal::disable_raw_mode();
    _ = execute!(
      self.stdout,
      style::ResetColor,
      style::SetAttribute(style::Attribute::Reset),
      cursor::MoveTo(0, 0),
      terminal::Clear(terminal::ClearType::All),
      event::DisableMouseCapture,
      event::PopKeyboardEnhancementFlags,
    );
    _ = execute!(self.stdout, cursor::Show, terminal::LeaveAlternateScreen,);
  }
  pub(crate) fn size() -> (u16, u16) {
    terminal::size().unwrap_or((0, 0))
  }

  pub(crate) fn write_at<S>(&mut self, x: u16, y: u16, buf: S)
  where
    S: AsRef<str>,
  {
    self.write_styled_at(x, y, buf.as_ref(), CellAttrs::empty());
  }

  pub(crate) fn write_styled_at(
    &mut self,
    x: u16,
    y: u16,
    text: &str,
    attrs: CellAttrs,
  ) {
    let y = self.draw_offset.1.saturating_add(i64::from(y));
    let Some((clip_left, clip_right)) = self.clip_row_bounds(y) else {
      return;
    };
    let mut x = self.draw_offset.0.saturating_add(i64::from(x));
    if x >= clip_right {
      return;
    }

    let fg = self.current_fg();
    let stride = usize::from(self.width);
    let row_start = y as usize * stride;
    let row_end = row_start + stride;

    if is_plain_ascii(text) {
      let skip = if x < clip_left {
        usize::try_from(clip_left.saturating_sub(x)).unwrap_or(usize::MAX)
      } else {
        0
      };
      if skip >= text.len() {
        return;
      }
      x += skip as i64;
      let max_count = (clip_right - x) as usize;
      let count = (text.len() - skip).min(max_count);
      let visible = &text[skip..skip + count];
      let base_idx = row_start + x as usize;
      for offset in 0..count {
        self.back.write(
          base_idx + offset,
          &visible[offset..=offset],
          1,
          attrs,
          fg,
          row_start,
          row_end,
        );
      }
      return;
    }

    for grapheme in text.graphemes(true) {
      if x >= clip_right {
        break;
      }
      let grapheme = if grapheme.chars().any(char::is_control) {
        " "
      } else {
        grapheme
      };
      let width = grapheme_width(grapheme);
      if width == 0 {
        continue;
      }
      let next_x = x.saturating_add(width as i64);
      // a grapheme is indivisible: never paint half a wide character.
      if x >= clip_left && next_x <= clip_right {
        let index = row_start + x as usize;
        self
          .back
          .write(index, grapheme, width, attrs, fg, row_start, row_end);
      }
      x = next_x;
    }
  }

  pub(crate) fn write_grapheme_at(
    &mut self,
    x: u16,
    y: u16,
    grapheme: &str,
    width: usize,
    attrs: CellAttrs,
  ) {
    if width == 0 {
      return;
    }
    let y = self.draw_offset.1.saturating_add(i64::from(y));
    let Some((clip_left, clip_right)) = self.clip_row_bounds(y) else {
      return;
    };
    let x = self.draw_offset.0.saturating_add(i64::from(x));
    let next_x = x.saturating_add(width as i64);
    if x < clip_left || next_x > clip_right {
      return;
    }
    let fg = self.current_fg();
    let stride = usize::from(self.width);
    let row_start = y as usize * stride;
    let row_end = row_start + stride;
    let index = row_start + x as usize;
    self
      .back
      .write(index, grapheme, width, attrs, fg, row_start, row_end);
  }

  pub(crate) fn add_attrs_at(&mut self, x: u16, y: u16, attrs: CellAttrs) {
    let y = self.draw_offset.1.saturating_add(i64::from(y));
    let Some((clip_left, clip_right)) = self.clip_row_bounds(y) else {
      return;
    };
    let x = self.draw_offset.0.saturating_add(i64::from(x));
    if x < clip_left || x >= clip_right {
      return;
    }

    let fg = self.current_fg();
    let stride = usize::from(self.width);
    let row_start = y as usize * stride;
    let row_end = row_start + stride;
    let mut idx = row_start + x as usize;
    while idx > row_start && self.back.cells[idx].width == 0 {
      idx -= 1;
    }
    let width = usize::from(self.back.cells[idx].width).max(1);
    let end = (idx + width).min(row_end);
    for cell in &mut self.back.cells[idx..end] {
      cell.attrs |= attrs;
      if cell.fg == Color::Reset && fg != Color::Reset {
        cell.fg = fg;
      }
    }
  }

  pub(crate) fn replace_cell_with_bar(
    &mut self,
    x: u16,
    y: u16,
    attrs: CellAttrs,
  ) {
    let y = self.draw_offset.1.saturating_add(i64::from(y));
    let Some((clip_left, clip_right)) = self.clip_row_bounds(y) else {
      return;
    };
    let x = self.draw_offset.0.saturating_add(i64::from(x));
    if x < clip_left || x >= clip_right {
      return;
    }

    let fg = self.current_fg();
    let stride = usize::from(self.width);
    let row_start = y as usize * stride;
    let row_end = row_start + stride;
    let idx = row_start + x as usize;
    let span_width = usize::from(self.back.cells[idx].width).max(1);
    let span_end = (idx + span_width).min(row_start + clip_right as usize);
    self
      .back
      .write(idx, "\u{258f}", 1, attrs, fg, row_start, row_end);
    if !attrs.is_empty() {
      for cell in &mut self.back.cells[idx + 1..span_end] {
        cell.attrs = attrs;
        cell.fg = fg;
      }
    }
  }

  pub(crate) fn fill_background(&mut self, bounds: Rect, color: Rgb) {
    let fg = self.current_fg();
    let visible = self.visible_bounds(bounds);

    let stride = usize::from(self.width);
    let left = usize::from(visible.x);
    let top = usize::from(visible.y);
    let height = usize::from(visible.height);
    let width = usize::from(visible.width);

    for y in top..(top + height) {
      let row_start = y * stride;
      let row_end = row_start + stride;
      for x in left..(left + width) {
        let idx = row_start + x;
        self.back.write(
          idx,
          " ",
          1,
          CellAttrs::empty(),
          fg,
          row_start,
          row_end,
        );
        self.back.cells[idx].bg = Color::Rgb(color);
      }
    }
  }

  fn clip_row_bounds(&self, y: i64) -> Option<(i64, i64)> {
    if y < 0 || y >= i64::from(self.height) {
      return None;
    }
    let mut left = 0i64;
    let mut right = i64::from(self.width);
    for rect in &self.clip_rect_stack {
      let rect_top = i64::from(rect.y);
      let rect_bottom = rect_top + i64::from(rect.height);
      if y < rect_top || y >= rect_bottom {
        return None;
      }
      left = left.max(i64::from(rect.x));
      right = right.min(i64::from(rect.x) + i64::from(rect.width));
    }
    (left < right).then_some((left, right))
  }
}

#[derive(Debug)]
struct Buffer {
  cells: Vec<Cell>,
}
impl Buffer {
  fn new(len: usize) -> Self {
    Self {
      cells: vec![
        Cell {
          symbol: " ".into(),
          width: 1,
          attrs: CellAttrs::empty(),
          fg: Color::Reset,
          bg: Color::Reset,
        };
        len
      ],
    }
  }

  fn clear(&mut self) {
    for cell in &mut self.cells {
      cell.clear_all();
    }
  }

  #[expect(
    clippy::too_many_arguments,
    reason = "internal cell buffer write helper"
  )]
  fn write(
    &mut self,
    idx: usize,
    symbol: &str,
    width: usize,
    attrs: CellAttrs,
    fg: Color,
    row_start: usize,
    row_end: usize,
  ) {
    if width == 1 && self.cells[idx].width == 1 {
      let cell = &mut self.cells[idx];
      cell.symbol.clear();
      cell.symbol.push_str(symbol);
      cell.attrs = attrs;
      cell.fg = fg;
      return;
    }

    let background = self.cells[idx].bg;
    let write_end = (idx + width).min(row_end);

    for occupied in idx..write_end {
      let mut start = occupied;
      while self.cells[start].width == 0 && start > row_start {
        start -= 1;
      }
      let end =
        (start + usize::from(self.cells[start].width).max(1)).min(row_end);
      for cell in &mut self.cells[start..end] {
        cell.clear_symbol();
      }
    }
    self.cells[idx].symbol.clear();
    self.cells[idx].symbol.push_str(symbol);
    self.cells[idx].width = (write_end - idx) as u16;
    self.cells[idx].attrs = attrs;
    self.cells[idx].fg = fg;
    for cell in &mut self.cells[idx + 1..write_end] {
      cell.symbol.clear();
      cell.width = 0;
      cell.attrs = attrs;
      cell.fg = fg;
      cell.bg = background;
    }
  }
}
#[derive(Debug)]
#[derive(Clone)]
#[derive(PartialEq)]
struct Cell {
  symbol: String,
  width: u16,
  attrs: CellAttrs,
  fg: Color,
  bg: Color,
}
impl Cell {
  fn clear_all(&mut self) {
    self.clear_symbol();
    self.bg = Color::Reset;
  }

  fn clear_symbol(&mut self) {
    self.symbol.clear();
    self.symbol.push(' ');
    self.width = 1;
    self.attrs = CellAttrs::empty();
    self.fg = Color::Reset;
  }
}

#[inline]
fn is_plain_ascii(text: &str) -> bool {
  text.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

fn queue_attr_diff(stdout: &mut Stdout, prev: CellAttrs, next: CellAttrs) {
  let removed = prev.difference(next);
  let added = next.difference(prev);
  if removed.contains(CellAttrs::DIM) {
    _ = queue!(
      stdout,
      style::SetAttribute(style::Attribute::NormalIntensity)
    );
  }
  if removed.contains(CellAttrs::UNDERLINE) {
    _ = queue!(stdout, style::SetAttribute(style::Attribute::NoUnderline));
  }
  if removed.contains(CellAttrs::REVERSE) {
    _ = queue!(stdout, style::SetAttribute(style::Attribute::NoReverse));
  }
  if added.contains(CellAttrs::DIM) {
    _ = queue!(stdout, style::SetAttribute(style::Attribute::Dim));
  }
  if added.contains(CellAttrs::UNDERLINE) {
    _ = queue!(stdout, style::SetAttribute(style::Attribute::Underlined));
  }
  if added.contains(CellAttrs::REVERSE) {
    _ = queue!(stdout, style::SetAttribute(style::Attribute::Reverse));
  }
}

fn detect_grapheme_clustering(stdout: &mut Stdout, width: u16) -> bool {
  if width < 10 || !stdout.is_terminal() || !stdin().is_terminal() {
    return false;
  }

  // request DEC mode 2027 (grapheme clustering) and measure how far the
  // terminal actually advances on a ZWJ sequence; terminals that ignore mode
  // 2027 advance 8 cells instead of 2.
  _ = stdout.write_all(ENABLE_GRAPHEME_CLUSTERING.as_bytes());
  _ = execute!(
    stdout,
    cursor::MoveTo(0, 0),
    style::Print(GRAPHEME_CLUSTER_PROBE),
  );
  let supported = matches!(cursor::position(), Ok((2, 0)));
  if !supported {
    _ = stdout.write_all(DISABLE_GRAPHEME_CLUSTERING.as_bytes());
  }
  _ = execute!(
    stdout,
    cursor::MoveTo(0, 0),
    terminal::Clear(terminal::ClearType::CurrentLine),
  );
  supported
}
