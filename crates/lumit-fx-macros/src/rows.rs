use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{spanned::Spanned, Data, DeriveInput, Fields};

pub(crate) enum Piece {
    Row(TokenStream2),
    Rows(syn::Type),
}

pub(crate) fn is_rows(field: &syn::Field) -> bool {
    field.attrs.iter().any(|a| a.path().is_ident("rows"))
}

pub(crate) fn row(param: &crate::Param) -> TokenStream2 {
    let crate::Param {
        id,
        label,
        kind,
        unit,
        ..
    } = param;
    quote! {
        ::lumit_core::fx::schema::ParamSchema {
            id: #id,
            label: #label,
            kind: #kind,
            unit: #unit,
        }
    }
}

pub(crate) fn params(pieces: &[Piece]) -> TokenStream2 {
    if pieces.iter().all(|p| matches!(p, Piece::Row(_))) {
        let rows = pieces.iter().filter_map(|p| match p {
            Piece::Row(r) => Some(r),
            Piece::Rows(_) => None,
        });
        return quote! { &[#(#rows),*] };
    }
    let lens = pieces.iter().map(|p| match p {
        Piece::Row(_) => quote! { 1 },
        Piece::Rows(ty) => quote! { <#ty>::ROWS.len() },
    });
    let copies = pieces.iter().map(|p| match p {
        Piece::Row(r) => quote! {
            out[k] = #r;
            k += 1;
        },
        Piece::Rows(ty) => quote! {
            let mut i = 0;
            while i < <#ty>::ROWS.len() {
                out[k] = <#ty>::ROWS[i];
                k += 1;
                i += 1;
            }
        },
    });
    quote! {{
        const N: usize = 0 #(+ #lens)*;
        const ALL: [::lumit_core::fx::schema::ParamSchema; N] = {
            let mut out = [::lumit_core::fx::schema::ParamSchema {
                id: "",
                label: "",
                kind: ::lumit_core::fx::schema::ParamKind::Seed,
                unit: ::lumit_core::fx::params::Unit::Raw,
            }; N];
            let mut k = 0;
            #(#copies)*
            let _ = k;
            out
        };
        &ALL
    }}
}

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    let ty = &input.ident;
    let fields = match &input.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(f) => f.named.iter().collect::<Vec<_>>(),
            _ => {
                return Err(syn::Error::new(
                    input.span(),
                    "a run of rows must be named fields",
                ))
            }
        },
        _ => {
            return Err(syn::Error::new(
                input.span(),
                "#[derive(Rows)] applies to a struct of parameters",
            ))
        }
    };

    let mut schemas = Vec::new();
    let mut ids = Vec::new();
    let mut id_consts = Vec::new();
    let mut readers = Vec::new();
    for field in fields {
        let Some(name) = field.ident.clone() else {
            continue;
        };
        let param = crate::parse_param(field, &name)?;
        if [crate::MIX_PARAM, crate::BLEND_PARAM, crate::MATTE_PARAM].contains(&param.id.as_str()) {
            return Err(syn::Error::new(
                field.span(),
                format!("`{}` belongs on the effect itself", param.id),
            ));
        }
        schemas.push(row(&param));
        let id = &param.id;
        let const_name = format_ident!("{}", name.to_string().to_uppercase());
        id_consts.push(quote! {
            pub const #const_name: ::lumit_core::fx::params::ParamId =
                ::lumit_core::fx::params::ParamId::new(#id);
        });
        let read = &param.read;
        readers.push(quote! { #name: #read });
        ids.push(param.id);
    }
    let n = schemas.len();

    Ok(quote! {
        impl #ty {
            #(#id_consts)*

            pub const ROWS: [::lumit_core::fx::schema::ParamSchema; #n] = [#(#schemas),*];
            pub const IDS: [&'static str; #n] = [#(#ids),*];

            pub fn read(p: ::lumit_core::fx::params::Params<'_>) -> Self {
                let _ = &p;
                Self { #(#readers),* }
            }
        }
    })
}
