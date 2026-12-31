//! C ABI bindings for `fastmd` (Phase 3 foundation, usable directly from C/C++/Go/PHP/Zig/Swift).
//!
//! All streaming calls return a zero-copy `FmdSlice` pointing into the session's owned
//! `fastmd-wire` (`FMD1`) scratch buffer (valid until the next `push`, `finish`, or `free`).

use fastmd_core::{Extensions, Options, Preset, SecurityProfile};
use fastmd_html::{HtmlRenderOptions, HtmlSession, render_to_html};
use fastmd_term::{TermTheme, render_to_ansi};
use fastmd_wire::encode_html_batch;
use std::slice;

pub const FASTMD_ABI_VERSION: u32 = 1;

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct FmdSlice {
    pub ptr: *const u8,
    pub len: usize,
}

impl FmdSlice {
    const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };
}

pub struct FmdHtmlSession {
    session: HtmlSession,
    wire_buf: Vec<u8>,
}

fn build_options(preset: u8, security: u8) -> Options {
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

#[unsafe(no_mangle)]
pub extern "C" fn fmd_abi_version() -> u32 {
    FASTMD_ABI_VERSION
}

/// Create a new incremental HTML streaming session.
/// `preset`: 0 = CommonMark, 1 = GFM, 2 = AI.
/// `security`: 0 = StrictAi, 1 = StandardSafe, 2 = UnsafeRaw, 255 = preset default.
/// `highlight`: non-zero enables built-in line-stateful syntax highlighting.
#[unsafe(no_mangle)]
pub extern "C" fn fmd_html_session_new(
    preset: u8,
    security: u8,
    highlight: u8,
) -> *mut FmdHtmlSession {
    let opts = build_options(preset, security);
    let mut html_opts = HtmlRenderOptions::default();
    html_opts.emit_block_ids = true;
    html_opts.highlight_code = highlight != 0;
    let mut session = HtmlSession::with_html_options(opts, html_opts);
    if highlight != 0 {
        session = session.with_highlighter(Box::new(fastmd_highlight::DefaultHighlighter::new()));
    }
    Box::into_raw(Box::new(FmdHtmlSession {
        session,
        wire_buf: Vec::with_capacity(4096),
    }))
}

/// Push raw UTF-8 chunk bytes into the session; returns a borrowed `FMD1` binary wire slice.
///
/// # Safety
/// `sess` must be a valid non-null pointer returned by `fmd_html_session_new`.
/// If `len > 0`, `ptr` must be valid for reads of `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_html_session_push(
    sess: *mut FmdHtmlSession,
    ptr: *const u8,
    len: usize,
) -> FmdSlice {
    if sess.is_null() {
        return FmdSlice::EMPTY;
    }
    let s = unsafe { &mut *sess };
    let input = if ptr.is_null() || len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, len) }
    };
    let batch = s.session.push(input);
    encode_html_batch(&batch, &mut s.wire_buf);
    FmdSlice {
        ptr: s.wire_buf.as_ptr(),
        len: s.wire_buf.len(),
    }
}

/// Finalize the streaming session and return the final `FMD1` binary wire slice.
///
/// # Safety
/// `sess` must be a valid non-null pointer returned by `fmd_html_session_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_html_session_finish(sess: *mut FmdHtmlSession) -> FmdSlice {
    if sess.is_null() {
        return FmdSlice::EMPTY;
    }
    let s = unsafe { &mut *sess };
    let batch = s.session.finish();
    encode_html_batch(&batch, &mut s.wire_buf);
    FmdSlice {
        ptr: s.wire_buf.as_ptr(),
        len: s.wire_buf.len(),
    }
}

/// Free a session created by `fmd_html_session_new`.
///
/// # Safety
/// `sess` must be null or a valid pointer returned by `fmd_html_session_new` (called at most once).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_html_session_free(sess: *mut FmdHtmlSession) {
    if !sess.is_null() {
        drop(unsafe { Box::from_raw(sess) });
    }
}

/// Owned UTF-8 byte buffer returned by one-shot renderers (free with `fmd_buffer_free`).
#[repr(C)]
pub struct FmdOwnedBuffer {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_render_html(
    ptr: *const u8,
    len: usize,
    preset: u8,
    security: u8,
) -> FmdOwnedBuffer {
    let input = if ptr.is_null() || len == 0 {
        ""
    } else {
        let bytes = unsafe { slice::from_raw_parts(ptr, len) };
        std::str::from_utf8(bytes).unwrap_or("")
    };
    let mut opts = build_options(preset, security);
    if preset == 1 {
        opts.extensions = Extensions::GFM;
    }
    let mut out = render_to_html(input, &opts).into_bytes();
    let buf = FmdOwnedBuffer {
        ptr: out.as_mut_ptr(),
        len: out.len(),
        cap: out.capacity(),
    };
    std::mem::forget(out);
    buf
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_render_ansi(
    ptr: *const u8,
    len: usize,
    width: u32,
) -> FmdOwnedBuffer {
    let input = if ptr.is_null() || len == 0 {
        ""
    } else {
        let bytes = unsafe { slice::from_raw_parts(ptr, len) };
        std::str::from_utf8(bytes).unwrap_or("")
    };
    let opts = Options::from_preset(Preset::Ai);
    let mut out = render_to_ansi(input, &opts, width as usize, &TermTheme::dark()).into_bytes();
    let buf = FmdOwnedBuffer {
        ptr: out.as_mut_ptr(),
        len: out.len(),
        cap: out.capacity(),
    };
    std::mem::forget(out);
    buf
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_buffer_free(buf: FmdOwnedBuffer) {
    if !buf.ptr.is_null() && buf.cap > 0 {
        drop(unsafe { Vec::from_raw_parts(buf.ptr, buf.len, buf.cap) });
    }
}
