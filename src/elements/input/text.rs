// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;

use ropey::{Rope, RopeBuilder, RopeSlice};
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

pub(super) use crate::grapheme_width;

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum WordClass {
  Newline,
  Whitespace,
  Word,
  Punctuation,
}

pub(super) struct RopeGraphemes<'a> {
  slice: RopeSlice<'a>,
  byte_idx: usize,
  chunk: &'a str,
  chunk_byte_idx: usize,
  cursor: GraphemeCursor,
}
impl<'a> RopeGraphemes<'a> {
  pub(super) fn new(slice: RopeSlice<'a>) -> Self {
    let len = slice.len_bytes();
    let (chunk, chunk_byte_idx, _, _) = slice.chunk_at_byte(0);
    Self {
      slice,
      byte_idx: 0,
      chunk,
      chunk_byte_idx,
      cursor: GraphemeCursor::new(0, len, true),
    }
  }
}
impl<'a> Iterator for RopeGraphemes<'a> {
  type Item = (usize, usize, Cow<'a, str>);

  fn next(&mut self) -> Option<Self::Item> {
    let len = self.slice.len_bytes();
    if self.byte_idx >= len {
      return None;
    }

    loop {
      match self.cursor.next_boundary(self.chunk, self.chunk_byte_idx) {
        Ok(Some(end)) => {
          let start = self.byte_idx;
          self.byte_idx = end;
          let chunk_end = self.chunk_byte_idx + self.chunk.len();
          let grapheme = if start >= self.chunk_byte_idx && end <= chunk_end {
            Cow::Borrowed(
              &self.chunk
                [start - self.chunk_byte_idx..end - self.chunk_byte_idx],
            )
          } else {
            let sub = self.slice.byte_slice(start..end);
            sub
              .as_str()
              .map_or_else(|| Cow::Owned(sub.to_string()), Cow::Borrowed)
          };
          return Some((start, end, grapheme));
        }
        Err(GraphemeIncomplete::NextChunk) => {
          let next_byte = self.chunk_byte_idx + self.chunk.len();
          if next_byte >= len {
            return None;
          }
          (self.chunk, self.chunk_byte_idx, _, _) =
            self.slice.chunk_at_byte(next_byte);
        }
        Err(GraphemeIncomplete::PreContext(idx)) => {
          let (ctx_chunk, ctx_byte_idx, _, _) =
            self.slice.chunk_at_byte(idx.saturating_sub(1));
          self.cursor.provide_context(ctx_chunk, ctx_byte_idx);
        }
        Ok(None) | Err(_) => return None,
      }
    }
  }
}

struct GraphemeScanner<'a> {
  rope: &'a Rope,
  chunk: &'a str,
  chunk_byte_idx: usize,
  cursor: GraphemeCursor,
}
impl<'a> GraphemeScanner<'a> {
  fn new(rope: &'a Rope, byte_idx: usize) -> Self {
    let len = rope.len_bytes();
    let byte_idx = byte_idx.min(len);
    let (chunk, chunk_byte_idx, _, _) = rope.chunk_at_byte(byte_idx);
    Self {
      rope,
      chunk,
      chunk_byte_idx,
      cursor: GraphemeCursor::new(byte_idx, len, true),
    }
  }

  fn next_boundary(&mut self) -> Option<usize> {
    let len = self.rope.len_bytes();
    if self.cursor.cur_cursor() >= len {
      return None;
    }
    loop {
      match self.cursor.next_boundary(self.chunk, self.chunk_byte_idx) {
        Ok(boundary) => return boundary,
        Err(GraphemeIncomplete::NextChunk) => {
          let next_byte = self.chunk_byte_idx + self.chunk.len();
          if next_byte >= len {
            return None;
          }
          (self.chunk, self.chunk_byte_idx, _, _) =
            self.rope.chunk_at_byte(next_byte);
        }
        Err(GraphemeIncomplete::PreContext(idx)) => {
          let (ctx_chunk, ctx_byte_idx, _, _) =
            self.rope.chunk_at_byte(idx.saturating_sub(1));
          self.cursor.provide_context(ctx_chunk, ctx_byte_idx);
        }
        Err(_) => return None,
      }
    }
  }

  fn prev_boundary(&mut self) -> Option<usize> {
    if self.cursor.cur_cursor() == 0 {
      return None;
    }
    loop {
      match self.cursor.prev_boundary(self.chunk, self.chunk_byte_idx) {
        Ok(boundary) => return boundary,
        Err(GraphemeIncomplete::PrevChunk) => {
          if self.chunk_byte_idx == 0 {
            return None;
          }
          (self.chunk, self.chunk_byte_idx, _, _) =
            self.rope.chunk_at_byte(self.chunk_byte_idx - 1);
        }
        Err(GraphemeIncomplete::PreContext(idx)) => {
          let (ctx_chunk, ctx_byte_idx, _, _) =
            self.rope.chunk_at_byte(idx.saturating_sub(1));
          self.cursor.provide_context(ctx_chunk, ctx_byte_idx);
        }
        Err(_) => return None,
      }
    }
  }

  fn first_char_at(&self, byte_idx: usize) -> char {
    let chunk_end = self.chunk_byte_idx + self.chunk.len();
    if byte_idx >= self.chunk_byte_idx && byte_idx < chunk_end {
      self.chunk[byte_idx - self.chunk_byte_idx..]
        .chars()
        .next()
        .unwrap_or(' ')
    } else {
      let (chunk, chunk_start, _, _) = self.rope.chunk_at_byte(byte_idx);
      chunk[byte_idx - chunk_start..]
        .chars()
        .next()
        .unwrap_or(' ')
    }
  }
}

pub(super) fn strip_line_breaks(text: &str) -> String {
  let mut out = String::with_capacity(text.len());
  for part in text.split(['\r', '\n']) {
    out.push_str(part);
  }
  out
}

pub(super) fn strip_rope_line_breaks(rope: &Rope) -> Rope {
  let mut builder = RopeBuilder::new();
  for chunk in rope.chunks() {
    for part in chunk.split(['\r', '\n']) {
      if !part.is_empty() {
        builder.append(part);
      }
    }
  }
  builder.finish()
}

/// true when every codepoint in `slice` is a single-byte ASCII value.
#[inline]
pub(super) fn is_ascii_slice(slice: RopeSlice<'_>) -> bool {
  slice.len_bytes() == slice.len_chars()
}

pub(super) fn line_content_byte_len(line: RopeSlice<'_>) -> usize {
  let mut len = line.len_bytes();
  if len > 0 && line.byte(len - 1) == b'\n' {
    len -= 1;
    if len > 0 && line.byte(len - 1) == b'\r' {
      len -= 1;
    }
  }
  len
}

pub(super) fn line_content_slice(
  rope: &Rope,
  line_idx: usize,
) -> RopeSlice<'_> {
  let line = rope.line(line_idx);
  let len = line_content_byte_len(line);
  line.byte_slice(..len)
}

/// display width of a single-line content slice (no `\r` or `\n`).
pub(super) fn line_display_width(slice: RopeSlice<'_>) -> usize {
  if slice.len_bytes() == 0 {
    return 0;
  }
  if is_ascii_slice(slice) {
    return slice.len_bytes();
  }
  RopeGraphemes::new(slice)
    .map(|(_, _, grapheme)| grapheme_width(&grapheme))
    .sum()
}

pub(super) fn byte_offset_for_display_col(
  line_slice: RopeSlice<'_>,
  target_col: usize,
) -> usize {
  if is_ascii_slice(line_slice) {
    return target_col.min(line_slice.len_bytes());
  }

  let mut col = 0;
  for (start, _, grapheme) in RopeGraphemes::new(line_slice) {
    let width = grapheme_width(&grapheme);
    if width == 0 {
      continue;
    }
    if target_col < col + width {
      return start;
    }
    col += width;
  }
  line_slice.len_bytes()
}

pub(super) fn next_grapheme_boundary(rope: &Rope, byte_idx: usize) -> usize {
  let len = rope.len_bytes();
  if byte_idx >= len {
    return len;
  }
  if rope.len_bytes() == rope.len_chars() {
    if rope.byte(byte_idx) == b'\r'
      && byte_idx + 1 < len
      && rope.byte(byte_idx + 1) == b'\n'
    {
      return byte_idx + 2;
    }
    return byte_idx + 1;
  }
  GraphemeScanner::new(rope, byte_idx)
    .next_boundary()
    .unwrap_or(len)
}

pub(super) fn prev_grapheme_boundary(rope: &Rope, byte_idx: usize) -> usize {
  if byte_idx == 0 {
    return 0;
  }
  let len = rope.len_bytes();
  let byte_idx = byte_idx.min(len);
  if len == rope.len_chars() {
    if byte_idx >= 2
      && rope.byte(byte_idx - 1) == b'\n'
      && rope.byte(byte_idx - 2) == b'\r'
    {
      return byte_idx - 2;
    }
    return byte_idx - 1;
  }
  GraphemeScanner::new(rope, byte_idx)
    .prev_boundary()
    .unwrap_or(0)
}

pub(super) fn clamp_to_grapheme_boundary(
  rope: &Rope,
  byte_idx: usize,
) -> usize {
  let len = rope.len_bytes();
  if byte_idx == 0 {
    return 0;
  }
  if byte_idx >= len {
    return len;
  }
  if len == rope.len_chars() {
    if rope.byte(byte_idx - 1) == b'\r' && rope.byte(byte_idx) == b'\n' {
      return byte_idx - 1;
    }
    return byte_idx;
  }
  let char_aligned = rope.char_to_byte(rope.byte_to_char(byte_idx));
  if is_grapheme_boundary(rope, char_aligned) {
    char_aligned
  } else {
    prev_grapheme_boundary(rope, char_aligned)
  }
}

pub(super) fn prev_word_boundary(rope: &Rope, byte_idx: usize) -> usize {
  if byte_idx == 0 {
    return 0;
  }

  let mut cursor = byte_idx.min(rope.len_bytes());
  let mut scanner = GraphemeScanner::new(rope, cursor);
  let mut skipped_ws = false;

  while let Some(prev) = scanner.prev_boundary() {
    match classify_char(scanner.first_char_at(prev)) {
      WordClass::Whitespace => {
        skipped_ws = true;
        cursor = prev;
      }
      WordClass::Newline => {
        return if skipped_ws { cursor } else { prev };
      }
      class => {
        cursor = prev;
        while let Some(next_prev) = scanner.prev_boundary() {
          if classify_char(scanner.first_char_at(next_prev)) != class {
            break;
          }
          cursor = next_prev;
        }
        return cursor;
      }
    }
  }
  cursor
}

pub(super) fn next_word_boundary(rope: &Rope, byte_idx: usize) -> usize {
  let len = rope.len_bytes();
  if byte_idx >= len {
    return len;
  }

  let mut cursor = byte_idx;
  let mut scanner = GraphemeScanner::new(rope, cursor);
  let mut skipped_ws = false;

  while let Some(next) = scanner.next_boundary() {
    let start = cursor;
    match classify_char(scanner.first_char_at(start)) {
      WordClass::Whitespace => {
        skipped_ws = true;
        cursor = next;
      }
      WordClass::Newline => {
        return if skipped_ws { cursor } else { next };
      }
      class => {
        cursor = next;
        while let Some(next_end) = scanner.next_boundary() {
          if classify_char(scanner.first_char_at(cursor)) != class {
            break;
          }
          cursor = next_end;
        }
        return cursor;
      }
    }
  }
  cursor
}

fn is_grapheme_boundary(rope: &Rope, byte_idx: usize) -> bool {
  let len = rope.len_bytes();
  if byte_idx == 0 || byte_idx == len {
    return true;
  }
  if byte_idx > len {
    return false;
  }
  let (chunk, chunk_byte_idx, _, _) = rope.chunk_at_byte(byte_idx);
  let mut cursor = GraphemeCursor::new(byte_idx, len, true);
  loop {
    match cursor.is_boundary(chunk, chunk_byte_idx) {
      Ok(is_boundary) => return is_boundary,
      Err(GraphemeIncomplete::PreContext(idx)) => {
        let (ctx_chunk, ctx_byte_idx, _, _) =
          rope.chunk_at_byte(idx.saturating_sub(1));
        cursor.provide_context(ctx_chunk, ctx_byte_idx);
      }
      Err(_) => return false,
    }
  }
}

fn classify_char(ch: char) -> WordClass {
  if ch == '\n' || ch == '\r' {
    WordClass::Newline
  } else if ch.is_whitespace() {
    WordClass::Whitespace
  } else if ch.is_alphanumeric() || ch == '_' {
    WordClass::Word
  } else {
    WordClass::Punctuation
  }
}
