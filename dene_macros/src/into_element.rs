// SPDX-License-Identifier: Apache-2.0

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, parse_macro_input, parse_quote};

pub(crate) fn into_element(
  input: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
  let input = parse_macro_input!(input as DeriveInput);

  match expand(input) {
    Ok(tokens) => tokens.into(),
    Err(err) => err.into_compile_error().into(),
  }
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
  let DeriveInput {
    ident,
    mut generics,
    ..
  } = input;

  if !generics.params.is_empty() {
    generics
      .make_where_clause()
      .predicates
      .push(parse_quote! { Self: ::dene::element::RenderOnce });
  }
  let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

  Ok(quote! {
    impl #impl_generics ::dene::element::IntoElement for #ident #ty_generics
      #where_clause
    {
      type Element = ::dene::element::Component<Self>;

      fn into_element(self) -> Self::Element {
        ::dene::element::Component::new(self)
      }
    }
  })
}
