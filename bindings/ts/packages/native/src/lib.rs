use fastmd_core::{Options, Preset, SecurityProfile};
use fastmd_highlight::DefaultHighlighter;
use fastmd_html::{HtmlRenderOptions, HtmlSession, render_to_html_with_options};
use fastmd_term::{TermTheme, render_to_ansi};
use fastmd_wire::encode_html_batch;
use napi::bindgen_prelude::*;
use napi_derive::napi;

fn make_opts(preset: Option<u8>, security: Option<u8>) -> Options {
    let mut opts = match preset.unwrap_or(2) {
        0 => Options::from_preset(Preset::CommonMark),
        1 => Options::from_preset(Preset::Gfm),
        _ => Options::from_preset(Preset::Ai),
    };
    if let Some(sec) = security {
        opts.security = match sec {
            0 => SecurityProfile::StrictAi,
            1 => SecurityProfile::StandardSafe,
            2 => SecurityProfile::UnsafeRaw,
            _ => opts.security,
        };
    }
    opts
}

#[napi]
pub struct NativeHtmlSession {
    session: HtmlSession,
    wire_buf: Vec<u8>,
}

#[napi]
impl NativeHtmlSession {
    #[napi(constructor)]
    pub fn new(
        preset: Option<u8>,
        security: Option<u8>,
        highlight: Option<bool>,
        mathml: Option<bool>,
    ) -> Self {
        let opts = make_opts(preset, security);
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

    /// Push a UTF-8 Buffer/Uint8Array chunk and return an FMD1 binary patch Buffer.
    #[napi]
    pub fn push(&mut self, chunk: Buffer) -> Buffer {
        let batch = self.session.push(chunk.as_ref());
        encode_html_batch(&batch, &mut self.wire_buf);
        Buffer::from(self.wire_buf.as_slice())
    }

    /// Finalize the session and return the final FMD1 binary patch Buffer.
    #[napi]
    pub fn finish(&mut self) -> Buffer {
        let batch = self.session.finish();
        encode_html_batch(&batch, &mut self.wire_buf);
        Buffer::from(self.wire_buf.as_slice())
    }
}

#[napi]
pub fn render_html(
    markdown: String,
    preset: Option<u8>,
    security: Option<u8>,
    highlight: Option<bool>,
    mathml: Option<bool>,
) -> String {
    let opts = make_opts(preset, security);
    let mut html_opts = HtmlRenderOptions::default();
    html_opts.highlight_code = highlight.unwrap_or(true);
    html_opts.render_mathml = mathml.unwrap_or(false);
    render_to_html_with_options(&markdown, &opts, &html_opts)
}

#[napi]
pub fn render_ansi(markdown: String, width: Option<u32>) -> String {
    let opts = Options::from_preset(Preset::Ai);
    render_to_ansi(
        &markdown,
        &opts,
        width.unwrap_or(90) as usize,
        &TermTheme::dark(),
    )
}
