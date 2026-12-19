use berm_abi::ABI_SECTION;
use proc_macro2::TokenStream;
use quote::quote;

/// A record as JSON text, with each schema left to the type that owns it.
#[derive(Default)]
pub(crate) struct Pieces {
    pieces: Vec<TokenStream>,
    text: String,
}

impl Pieces {
    pub fn text(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub fn shape(&mut self, shape: TokenStream) {
        self.flush();
        self.pieces
            .push(quote!(::berm_lang::schema::Piece::Shape(&#shape)));
    }

    /// One record of the manifest; the linker joins every record in the section.
    pub fn emit(mut self) -> TokenStream {
        self.flush();
        let pieces = self.pieces;
        quote! {
            const _: () = {
                const PIECES: &[::berm_lang::schema::Piece] = &[#(#pieces),*];
                #[used]
                #[cfg_attr(target_arch = "wasm32", unsafe(link_section = #ABI_SECTION))]
                static RECORD: [u8; ::berm_lang::schema::len(PIECES)] =
                    ::berm_lang::schema::render(PIECES);
            };
        }
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            let text = std::mem::take(&mut self.text);
            self.pieces
                .push(quote!(::berm_lang::schema::Piece::Text(#text)));
        }
    }
}
