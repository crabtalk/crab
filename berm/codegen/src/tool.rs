//! What `#[tool]` expands a function into: the function, its record in the
//! `.berm.abi` section, and the export the host calls.

use crate::{record, schema};
use berm_abi::{ABI_VERSION, TOOL_PREFIX};
use heck::ToUpperCamelCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{FnArg, ItemFn, Pat, ReturnType, Type, ext::IdentExt, meta::ParseNestedMeta};

/// JSON Schema for a tool that takes no parameters.
const DEFAULT_PARAMETERS: &str = r#"{"type":"object"}"#;

/// What `#[tool(...)]` says of the function.
#[derive(Default)]
pub(crate) struct Options {
    /// `query`: the tool may not write, emit or arm a wake.
    query: bool,
    declaration: crate::declaration::Declaration,
    /// `cron`.
    cron: bool,
    /// `webhook`.
    webhook: Option<berm_api::webhook::Scheme>,
    events: Option<String>,
    request: bool,
    /// `socket`.
    socket: bool,
}

impl Options {
    /// Read one option of `#[tool(...)]`.
    pub(crate) fn parse(&mut self, meta: ParseNestedMeta) -> syn::Result<()> {
        if meta.path.is_ident("request") {
            self.request = true;
            self.query = true;
            return Ok(());
        }
        if meta.path.is_ident("events") {
            if self.events.is_some() {
                return Err(meta.error("duplicate `events` option"));
            }
            self.events = Some(meta.value()?.parse::<syn::LitStr>()?.value());
            self.query = true;
            return Ok(());
        }
        if meta.path.is_ident("webhook") {
            if self.webhook.is_some() {
                return Err(meta.error("duplicate `webhook` option"));
            }
            self.webhook = Some(if meta.input.peek(syn::Token![=]) {
                let value = meta.value()?.parse::<syn::LitStr>()?;
                match value.value().as_str() {
                    "stripe" => berm_api::webhook::Scheme::Stripe,
                    "standard" => berm_api::webhook::Scheme::Standard,
                    _ => {
                        return Err(syn::Error::new_spanned(
                            value,
                            "webhook scheme must be `standard` or `stripe`",
                        ));
                    }
                }
            } else {
                berm_api::webhook::Scheme::Standard
            });
            return Ok(());
        }
        let flag = match &meta.path {
            path if path.is_ident("query") => &mut self.query,
            path if path.is_ident("cron") => &mut self.cron,
            path if path.is_ident("socket") => &mut self.socket,
            _ => return self.declaration.parse(meta, false),
        };
        *flag = true;
        Ok(())
    }
}

/// One tool, as its record will describe it.
struct Tool {
    ident: syn::Ident,
    name: String,
    title: String,
    description: String,
    params: Vec<Param>,
    /// The `T` of its `Result<T>`; `None` for `()`, which replies nothing.
    reply: Option<Type>,
    /// From `#[deprecated]`.
    deprecated: bool,
    options: Options,
}

/// One parameter: a property of the tool's arguments.
struct Param {
    ident: syn::Ident,
    ty: Type,
    description: String,
}

/// The tool `#[tool]` with `options` makes of `function`.
pub(crate) fn expand(options: Options, mut function: ItemFn) -> syn::Result<TokenStream> {
    let tool = Tool::read(options, &mut function)?;
    let record = tool.record()?;
    let export = tool.export();
    let descriptor = tool.descriptor(&function.vis);
    Ok(quote! {
        #function

        #record

        #export
        #descriptor
    })
}

impl Tool {
    fn descriptor(&self, visibility: &syn::Visibility) -> TokenStream {
        let name = format_ident!("{}Call", self.name.to_upper_camel_case());
        let tool = &self.name;
        let fields = self.params.iter().map(|param| {
            let ident = &param.ident;
            let ty = &param.ty;
            quote!(pub #ident: #ty,)
        });
        let output = self
            .reply
            .as_ref()
            .map_or_else(|| quote!(()), |ty| quote!(#ty));
        quote! {
            #[derive(::berm_lang::Schema)]
            #visibility struct #name { #(#fields)* }
            impl ::berm_lang::workflow::Call for #name {
                const TARGET: ::berm_lang::workflow::Target = ::berm_lang::workflow::Target::Local { tool: #tool };
                type Output = #output;
            }
        }
    }

    /// Read `function` as a tool, stripping the doc comments off its
    /// parameters, which the compiler does not take.
    fn read(mut options: Options, function: &mut ItemFn) -> syn::Result<Self> {
        let (title, description) = crate::declaration::docs(&function.attrs, &function.sig.ident)?;
        let deprecated = function
            .attrs
            .iter()
            .any(|a| a.path().is_ident("deprecated"));

        let mut params = Vec::new();
        for input in function.sig.inputs.iter_mut() {
            let FnArg::Typed(typed) = input else {
                return Err(syn::Error::new_spanned(input, "a tool is a free function"));
            };
            let Pat::Ident(pattern) = &*typed.pat else {
                return Err(syn::Error::new_spanned(
                    &typed.pat,
                    "a tool's parameter is a plain name — it is the argument's key",
                ));
            };
            let description = crate::docs(&typed.attrs);
            typed.attrs.retain(|a| !a.path().is_ident("doc"));
            params.push(Param {
                ident: pattern.ident.clone(),
                ty: (*typed.ty).clone(),
                description,
            });
        }

        let ident = &function.sig.ident;
        if [
            options.cron,
            options.webhook.is_some(),
            options.events.is_some(),
            options.request,
            options.socket,
        ]
        .into_iter()
        .filter(|set| *set)
        .count()
            > 1
        {
            return Err(syn::Error::new_spanned(
                ident,
                "a tool is at most one of `cron`, `webhook`, `events`, `request` and `socket`",
            ));
        }
        if options.socket && options.query {
            return Err(syn::Error::new_spanned(
                ident,
                "a socket tool is not a query: its events may write",
            ));
        }
        if options.socket && params.len() != 1 {
            return Err(syn::Error::new_spanned(
                &function.sig.inputs,
                "a socket tool takes one parameter, its `berm_lang::socket::Event`",
            ));
        }
        if options.cron && !params.is_empty() {
            return Err(syn::Error::new_spanned(
                &function.sig.inputs,
                "a cron tool is called with no arguments",
            ));
        }

        if options.cron || options.webhook.is_some() {
            options
                .declaration
                .0
                .entry("access".to_owned())
                .or_insert(serde_json::json!("internal"));
        }
        let mut validation = options.declaration.0.clone();
        validation.insert("name".into(), serde_json::json!(ident.unraw().to_string()));
        validation.insert("title".into(), serde_json::json!(title));
        validation.insert("description".into(), serde_json::json!(description));
        validation.insert("parameters".into(), serde_json::json!({"type":"object"}));
        validation.insert("cron".into(), serde_json::json!(options.cron));
        validation.insert("socket".into(), serde_json::json!(options.socket));
        if let Some(scheme) = options.webhook {
            validation.insert("webhook".into(), serde_json::json!(scheme));
        }
        let declaration: berm_api::ToolRecord =
            serde_json::from_value(serde_json::Value::Object(validation))
                .map_err(|error| syn::Error::new_spanned(ident, error))?;
        berm_api::ToolSpec::try_from(declaration)
            .map_err(|error| syn::Error::new_spanned(ident, error))?;
        Ok(Tool {
            title,
            ident: ident.clone(),
            name: ident.unraw().to_string(),
            description,
            params,
            reply: reply(&function.sig.output)?,
            deprecated,
            options,
        })
    }

    /// Its record in the `.berm.abi` section, naming the package it is
    /// compiled in.
    fn record(&self) -> syn::Result<TokenStream> {
        let Ok(krate) = std::env::var("CARGO_PKG_NAME") else {
            return Err(syn::Error::new_spanned(
                &self.ident,
                "#[tool] needs CARGO_PKG_NAME",
            ));
        };
        let mut out = record::Pieces::default();
        out.text(&format!(
            r#"{{"tool":{{"name":{},"description":{},"parameters":"#,
            serde_json::Value::from(self.name.as_str()),
            serde_json::Value::from(self.description.as_str()),
        ));
        match self.params.is_empty() {
            true => out.text(DEFAULT_PARAMETERS),
            false => {
                let fields = self.params.iter().map(|param| {
                    let name = param.ident.unraw().to_string();
                    let description = match param.description.is_empty() {
                        true => String::new(),
                        false => serde_json::Value::from(param.description.as_str()).to_string(),
                    };
                    let ty = &param.ty;
                    quote! {
                        ::berm_lang::schema::Field {
                            name: #name,
                            description: #description,
                            shape: &<#ty as ::berm_lang::Schema>::SHAPE,
                        }
                    }
                });
                out.shape(quote! {
                    ::berm_lang::schema::Shape::Object { title: "", fields: &[#(#fields),*] }
                });
            }
        }
        if let Some(reply) = &self.reply {
            out.text(r#","returns":"#);
            out.shape(quote!(<#reply as ::berm_lang::Schema>::SHAPE));
        }
        out.text(&format!(",\"title\":{}", serde_json::json!(self.title)));
        for (key, value) in &self.options.declaration.0 {
            out.text(&format!(",{key:?}:{value}"));
        }
        let options = &self.options;
        if let Some(name) = &options.events {
            out.text(&format!(
                r#","events":{}"#,
                serde_json::Value::from(name.as_str())
            ));
        }
        for (set, key) in [
            (options.query, "query"),
            (options.request, "request"),
            (self.deprecated, "deprecated"),
            (options.cron, "cron"),
            (options.socket, "socket"),
        ] {
            if set {
                out.text(&format!(r#","{key}":true"#));
            }
        }
        if let Some(scheme) = options.webhook {
            out.text(&format!(r#","webhook":{}"#, serde_json::json!(scheme)));
        }
        out.text(&format!(
            r#"}},"abi_version":{ABI_VERSION},"crate":{}}}"#,
            serde_json::Value::from(krate)
        ));
        Ok(out.emit())
    }

    /// The export the host calls: it reads the arguments, calls the tool and
    /// writes its reply.
    fn export(&self) -> TokenStream {
        let symbol = format_ident!("{TOOL_PREFIX}{}", self.name);
        let doc = format!("Tool `{}`. {}", self.name, self.description);
        let ident = &self.ident;
        let idents: Vec<_> = self.params.iter().map(|param| &param.ident).collect();
        let types = self.params.iter().map(|param| &param.ty);
        let read = match idents.is_empty() {
            true => quote!(let _ = args;),
            false => quote! {
                #[derive(::berm_lang::serde::Deserialize)]
                #[serde(crate = "::berm_lang::serde")]
                struct __BermArgs {
                    #(#idents: #types,)*
                }
                let __BermArgs { #(#idents),* } = ::berm_lang::dispatch::args(args)?;
            },
        };
        let call = quote!(#ident(#(#idents),*)?);
        let write = match self.reply {
            Some(_) => quote!(::berm_lang::dispatch::reply(&#call)),
            None => quote! {
                #call;
                Ok(::berm_lang::__private::Vec::new())
            },
        };
        quote! {
            const _: extern "C" fn() = #symbol;
            #[doc = #doc]
            #[allow(deprecated)]
            #[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
            pub extern "C" fn #symbol() {
                ::berm_lang::dispatch::run(
                    |args: &[u8]| -> ::berm_lang::Result<::berm_lang::__private::Vec<u8>> {
                        #read
                        #write
                    },
                )
            }
        }
    }
}

/// The `T` of a tool's `Result<T>`, or `None` for `()`.
fn reply(output: &ReturnType) -> syn::Result<Option<Type>> {
    let wrong = || {
        syn::Error::new_spanned(
            output,
            "a tool returns `berm_lang::Result<T>`, `T` being its reply",
        )
    };
    let ReturnType::Type(_, ty) = output else {
        return Err(wrong());
    };
    let Some(reply) = schema::inner(ty, "Result") else {
        return Err(wrong());
    };
    Ok(match reply {
        Type::Tuple(unit) if unit.elems.is_empty() => None,
        reply => Some(reply.clone()),
    })
}
