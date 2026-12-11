// SPDX-License-Identifier: Apache-2.0

mod common;
mod div;
mod empty;
mod text;
mod uniform_list;

pub mod input;
pub mod list;
pub mod table;

pub use common::*;
pub use div::*;
pub use empty::*;
pub use text::*;
pub use uniform_list::*;

use crate::App;

pub(crate) fn init(cx: &mut App) {
  input::init(cx);
  list::init(cx);
  table::init(cx);
}
