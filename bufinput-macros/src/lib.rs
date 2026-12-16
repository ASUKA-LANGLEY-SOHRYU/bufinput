mod parser;

use bufinput_pattern_core::{Automaton, Transition};
use parser::Rule;
use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use quote::quote;
use syn::{Error, Ident, parse_macro_input};

/// Compiles a byte pattern into a static transition table.
#[proc_macro]
pub fn pattern(input: TokenStream) -> TokenStream {
    let rule = parse_macro_input!(input as Rule);
    let bufinput = match crate_name("bufinput") {
        Ok(FoundCrate::Itself) => quote!(::bufinput),
        Ok(FoundCrate::Name(name)) => {
            let name = Ident::new_raw(&name, proc_macro::Span::call_site().into());
            quote!(::#name)
        }
        Err(error) => {
            return Error::new(proc_macro::Span::call_site().into(), error)
                .to_compile_error()
                .into();
        }
    };

    let Automaton {
        states,
        start,
        accept,
    } = Automaton::compile(&rule);
    let transition = quote!(#bufinput::pattern::Transition);
    let rows = states.iter().map(|state| {
        let edges = state.iter().map(|edge| match edge {
            Transition::Epsilon { to } => quote!(#transition::Epsilon { to: #to }),
            Transition::Byte { byte, to } => quote!(#transition::Byte { byte: #byte, to: #to }),
            Transition::Class { accepts, to } => {
                let accepts = accepts.as_ref();
                quote!(#transition::Class { accepts: #accepts, to: #to })
            }
        });
        quote!(&[#(#edges),*])
    });

    quote! {
        const {
            #bufinput::pattern::Pattern::from_static(&[#(#rows),*], #start, #accept)
        }
    }
    .into()
}
