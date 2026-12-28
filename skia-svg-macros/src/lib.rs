#![allow(dead_code)]

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use std::fmt::Write;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::{Expr, Ident, LitStr, Token, Type, braced, bracketed, parenthesized, token};

/// The getter or the setter of an attribute, which converts between its native and its Rust type.
///
/// `(ident) => body` or `(ident: ty) => body`.
struct Property {
    ident: Ident,
    /// The type of the setter's parameter. `None` if it is the type of the attribute.
    ty: Option<Type>,
    body: Expr,
}

impl Parse for Property {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let content;
        parenthesized!(content in input);
        let ident = content.parse()?;
        let ty = if content.peek(Token![:]) {
            content.parse::<Token![:]>()?;
            Some(content.parse()?)
        } else {
            None
        };
        input.parse::<Token![=>]>()?;
        let body = input.parse()?;

        Ok(Self { ident, ty, body })
    }
}

struct AttrName {
    value: Ident,
    alias: Option<LitStr>,
}

impl Parse for AttrName {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        Ok(if input.peek(LitStr) {
            Self {
                alias: input.parse()?,
                value: {
                    input.parse::<Token![as]>()?;

                    input.parse()?
                },
            }
        } else {
            Self {
                value: input.parse()?,
                alias: None,
            }
        })
    }
}

struct Attr {
    name: AttrName,
    optional: Option<Token![?]>,
    colon_token: Token![:],
    ty: Type,
    bracket_token: token::Bracket,
    getter: Property,
    comma_token: Token![,],
    setter: Property,
}

impl Parse for Attr {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let content;

        Ok(Self {
            name: input.parse()?,
            optional: input.parse()?,
            colon_token: input.parse()?,
            ty: input.parse()?,
            bracket_token: bracketed!(content in input),
            getter: {
                let get = content.parse::<Ident>()?;

                if get != "get" {
                    return Err(syn::Error::new(
                        get.span(),
                        format!("expected `get`, found `{get}`"),
                    ));
                }

                content.parse()?
            },
            comma_token: content.parse()?,
            setter: {
                let set = content.parse::<Ident>()?;

                if set != "set" {
                    return Err(syn::Error::new(
                        set.span(),
                        format!("expected `set`, found `{set}`"),
                    ));
                }

                content.parse()?
            },
        })
    }
}

struct Data {
    name: Ident,
    fat_arrow_token: Token![=>],
    brace_token: token::Brace,
    attrs: Punctuated<Attr, Token![,]>,
}

impl Parse for Data {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let brace_content;

        Ok(Self {
            name: input.parse()?,
            fat_arrow_token: input.parse()?,
            brace_token: braced!(brace_content in input),
            attrs: Punctuated::parse_separated_nonempty(&brace_content)?,
        })
    }
}

fn attrs2(input: TokenStream) -> TokenStream2 {
    let Data { name, attrs, .. } = match Data::parse.parse(input) {
        Ok(data) => data,
        Err(error) => return error.into_compile_error(),
    };

    let attrs = attrs
        .into_iter()
        .map(
            |Attr {
                 name: AttrName {
                    value: attr,
                    alias,
                },
                 optional,
                 ty,
                 getter:
                     Property {
                         ident: getter_name,
                         body: getter_body,
                         ..
                     },
                 setter:
                     Property {
                         ident: setter_name,
                         ty: setter_ty,
                         body: setter_body,
                     },
                 ..
             }| {
                let attr_name = alias.map(|alias| alias.value()).unwrap_or_else(|| attr.to_string());
                let native_name = Ident::new(
                    &attr_name
                        .split('_')
                        .fold(String::new(), |mut data, word| {
                            write!(data, "{}{}", word[0..1].to_uppercase(), &word[1..]).unwrap();

                            data
                        }),
                    Span::call_site(),
                );

                let native_has_name = Ident::new(
                    &format!("C_{name}_has{native_name}"),
                    Span::call_site(),
                );

                let get_name = Ident::new(&format!("{attr}"), Span::call_site());
                let native_get_name = Ident::new(
                    &format!("C_{name}_get{native_name}"),
                    Span::call_site(),
                );
                let set_name = Ident::new(&format!("set_{attr}"), Span::call_site());
                let native_set_name = Ident::new(
                    &format!("C_{name}_set{native_name}"),
                    Span::call_site(),
                );

                let setter_ty = setter_ty.unwrap_or_else(|| ty.clone());

                let getter_doc = format!("Returns a copy of the `{attr_name}` attribute.");
                let optional_getter_doc = format!(
                    "Returns a copy of the `{attr_name}` attribute, or `None` if it is not set.",
                );
                let setter_doc = format!("Sets the `{attr_name}` attribute.");

                // Other handles can change the node, so a reference into it must not leave the
                // getter.
                let getter = if optional.is_some() {
                    quote! {
                        #[doc = #optional_getter_doc]
                        pub fn #get_name(&self) -> Option<#ty> {
                            unsafe {
                                if !sb::#native_has_name(self.native()) {
                                    return None;
                                }

                                let #getter_name = sb::#native_get_name(self.native()).as_ref();
                                let value_in_node = #getter_body;

                                value_in_node.map(::std::borrow::ToOwned::to_owned)
                            }
                        }
                    }
                } else {
                    quote! {
                        #[doc = #getter_doc]
                        pub fn #get_name(&self) -> #ty {
                            unsafe {
                                let #getter_name = sb::#native_get_name(self.native()).as_ref().unwrap_unchecked();
                                let value_in_node = #getter_body;

                                ::std::borrow::ToOwned::to_owned(value_in_node)
                            }
                        }
                    }
                };

                quote! {
                    #getter

                    #[doc = #setter_doc]
                    ///
                    /// The change is visible through all handles to this node.
                    ///
                    /// Must not be called by a resource provider while this node is rendered. The
                    /// process aborts if it is.
                    pub fn #set_name(&self, #setter_name: #setter_ty) {
                        self.assert_not_being_rendered();
                        unsafe {
                            sb::#native_set_name(self.native_mut_force(), #setter_body)
                        }
                    }
                }
            },
        )
        .collect::<Vec<_>>();

    quote! {
        #(#attrs)*
    }
}

/// Generates a getter and a setter for each attribute of an SVG node.
///
/// An attribute has the form `name: Type [get(value) => .., set(value) => ..]`. A `?` after the
/// name marks an optional one, and `"nativeName" as name` renames one.
///
/// The body of `get` turns a reference to the native value into a reference to the Rust value, or
/// an `Option` of one into an `Option` of the other. The getter returns a copy of it. The body of
/// `set` returns a reference to the native value. `set(value: OtherType)` changes its parameter.
#[proc_macro]
pub fn attrs(input: TokenStream) -> TokenStream {
    attrs2(input).into()
}
