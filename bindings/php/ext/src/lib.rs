use ext_php_rs::binary::Binary;
use ext_php_rs::prelude::*;
use fastmd_core::{Options, Preset, SecurityProfile};
use fastmd_highlight::DefaultHighlighter;
use fastmd_html::{HtmlRenderOptions, HtmlSession, render_to_html_with_options};
use fastmd_term::{TermTheme, render_to_ansi};
use fastmd_wire::encode_html_batch;

fn build_opts(preset: i64, security: i64) -> Options {
    let mut opts = match preset {
        0 => Options::from_preset(Preset::CommonMark),
        1 => Options::from_preset(Preset::Gfm),
        _ => Options::from_preset(Preset::Ai),
    };
    opts.security = match security {
        0 => SecurityProfile::StrictAi,
        1 => SecurityProfile::StandardSafe,
        2 => SecurityProfile::UnsafeRaw,
        _ => opts.security,
    };
    opts
}

#[php_class(name = "FastMd\\Native\\HtmlSession")]
pub struct PhpHtmlSession {
    session: HtmlSession,
    wire_buf: Vec<u8>,
}

#[php_impl]
impl PhpHtmlSession {
    pub fn __construct(
        preset: Option<i64>,
        security: Option<i64>,
        highlight: Option<bool>,
        mathml: Option<bool>,
    ) -> Self {
        let opts = build_opts(preset.unwrap_or(2), security.unwrap_or(255));
        let mut html_opts = HtmlRenderOptions::default();
        html_opts.emit_block_ids = true;
        html_opts.highlight_code = highlight.unwrap_or(true);
        html_opts.render_mathml = mathml.unwrap_or(false);
        let mut session = HtmlSession::with_html_options(opts, html_opts);
        if highlight.unwrap_or(true) {
            session = session.with_highlighter(Box::new(DefaultHighlighter::new()));
        }
        Self {
            session,
            wire_buf: Vec::with_capacity(4096),
        }
    }

    /// Push raw UTF-8 chunk bytes; returns raw FMD1 binary frame as PHP binary string.
    pub fn push_wire(&mut self, chunk: &str) -> Binary<u8> {
        let batch = self.session.push(chunk.as_bytes());
        encode_html_batch(&batch, &mut self.wire_buf);
        Binary::from(self.wire_buf.clone())
    }

    /// Finalize stream; returns final FMD1 binary frame as PHP binary string.
    pub fn finish_wire(&mut self) -> Binary<u8> {
        let batch = self.session.finish();
        encode_html_batch(&batch, &mut self.wire_buf);
        Binary::from(self.wire_buf.clone())
    }
}

#[php_function]
pub fn fastmd_render_html(
    markdown: &str,
    preset: Option<i64>,
    security: Option<i64>,
    highlight: Option<bool>,
    mathml: Option<bool>,
) -> String {
    let opts = build_opts(preset.unwrap_or(2), security.unwrap_or(255));
    let mut html_opts = HtmlRenderOptions::default();
    html_opts.highlight_code = highlight.unwrap_or(true);
    html_opts.render_mathml = mathml.unwrap_or(false);
    render_to_html_with_options(markdown, &opts, &html_opts)
}

#[php_function]
pub fn fastmd_render_ansi(markdown: &str, width: Option<i64>) -> String {
    let opts = Options::from_preset(Preset::Ai);
    render_to_ansi(
        markdown,
        &opts,
        width.unwrap_or(90).max(20) as usize,
        &TermTheme::dark(),
    )
}

#[php_module]
pub fn get_module(module: ModuleBuilder) -> ModuleBuilder {
    module
        .class::<PhpHtmlSession>()
        .function(wrap_function!(fastmd_render_html))
        .function(wrap_function!(fastmd_render_ansi))
}
