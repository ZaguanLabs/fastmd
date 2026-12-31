use fastmd_core::{Options, Preset, SecurityProfile};
use fastmd_highlight::DefaultHighlighter;
use fastmd_html::{HtmlRenderOptions, HtmlSession, render_to_html_with_options};
use fastmd_term::{TermTheme, render_to_ansi};
use fastmd_wire::encode_html_batch;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

fn build_opts(preset: u8, security: u8) -> Options {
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

#[pyclass(name = "NativeHtmlSession")]
struct PyHtmlSession {
    session: HtmlSession,
    wire_buf: Vec<u8>,
}

#[pymethods]
impl PyHtmlSession {
    #[new]
    #[pyo3(signature = (preset=2, security=255, highlight=true, mathml=false))]
    fn new(preset: u8, security: u8, highlight: bool, mathml: bool) -> Self {
        let opts = build_opts(preset, security);
        let mut html_opts = HtmlRenderOptions::default();
        html_opts.emit_block_ids = true;
        html_opts.highlight_code = highlight;
        html_opts.render_mathml = mathml;
        let mut session = HtmlSession::with_html_options(opts, html_opts);
        if highlight {
            session = session.with_highlighter(Box::new(DefaultHighlighter::new()));
        }
        Self {
            session,
            wire_buf: Vec::with_capacity(4096),
        }
    }

    /// Push raw UTF-8 bytes into the session (releases the GIL) and return an FMD1 binary patch frame.
    fn push<'py>(&mut self, py: Python<'py>, chunk: &[u8]) -> Bound<'py, PyBytes> {
        let bytes = chunk.to_vec();
        let out = py.allow_threads(|| {
            let batch = self.session.push(&bytes);
            encode_html_batch(&batch, &mut self.wire_buf);
            self.wire_buf.clone()
        });
        PyBytes::new(py, &out)
    }

    /// Finalize the session (releases the GIL) and return the final FMD1 binary patch frame.
    fn finish<'py>(&mut self, py: Python<'py>) -> Bound<'py, PyBytes> {
        let out = py.allow_threads(|| {
            let batch = self.session.finish();
            encode_html_batch(&batch, &mut self.wire_buf);
            self.wire_buf.clone()
        });
        PyBytes::new(py, &out)
    }
}

#[pyfunction]
#[pyo3(signature = (markdown, preset=2, security=255, highlight=true, mathml=false))]
fn render_html(
    py: Python<'_>,
    markdown: &str,
    preset: u8,
    security: u8,
    highlight: bool,
    mathml: bool,
) -> String {
    let md = markdown.to_owned();
    py.allow_threads(move || {
        let opts = build_opts(preset, security);
        let mut html_opts = HtmlRenderOptions::default();
        html_opts.highlight_code = highlight;
        html_opts.render_mathml = mathml;
        render_to_html_with_options(&md, &opts, &html_opts)
    })
}

#[pyfunction]
#[pyo3(signature = (markdown, width=90))]
fn render_ansi(py: Python<'_>, markdown: &str, width: usize) -> String {
    let md = markdown.to_owned();
    py.allow_threads(move || {
        let opts = Options::from_preset(Preset::Ai);
        render_to_ansi(&md, &opts, width, &TermTheme::dark())
    })
}

#[pymodule]
fn _fastmd_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyHtmlSession>()?;
    m.add_function(wrap_pyfunction!(render_html, m)?)?;
    m.add_function(wrap_pyfunction!(render_ansi, m)?)?;
    Ok(())
}
