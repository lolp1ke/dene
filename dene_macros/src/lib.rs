// SPDX-License-Identifier: Apache-2.0

use proc_macro::TokenStream;

mod into_element;
mod refine;

#[proc_macro_derive(Refine, attributes(refine))]
pub fn refine(input: TokenStream) -> TokenStream {
  refine::refine(input)
}

#[proc_macro_derive(IntoElement)]
pub fn into_element(input: TokenStream) -> TokenStream {
  into_element::into_element(input)
}
