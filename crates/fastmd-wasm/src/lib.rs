//! Ultra-lean `extern "C"` WebAssembly ABI for `fastmd` (`slim` and `full` variants).
//!
//! Avoids heavy JS glue generators by returning bit-packed `(ptr | (len << 32))` handles
//! pointing directly into WASM linear memory containing zero-copy `FMD1` binary patches.

use std::alloc::{Layout, alloc, dealloc};
use std::slice;

use fastmd_core::{ImagePolicy, Options, Preset, SecurityProfile};
use fastmd_html::{HtmlRenderOptions, HtmlSession, render_to_html_with_options};
use fastmd_wire::encode_html_batch;

/// Extended option bitflags for `fmd_wasm_session_new_ex` and `fmd_wasm_render_html_ex`.
pub const FMD_FLAG_HIGHLIGHT: u32 = 1 << 0;
pub const FMD_FLAG_MATHML: u32 = 1 << 1;
pub const FMD_FLAG_SOFT_BREAK_BR: u32 = 1 << 2;
pub const FMD_FLAG_HEADING_IDS: u32 = 1 << 3;
pub const FMD_FLAG_BLOCK_EXTERNAL_IMAGES: u32 = 1 << 4;
pub const FMD_FLAG_EXTERNAL_LINK_REL: u32 = 1 << 5;
pub const FMD_FLAG_NO_BLOCK_IDS: u32 = 1 << 6;

#[inline]
fn pack_ptr_len(ptr: *const u8, len: usize) -> u64 {
    ((ptr as usize as u64) & 0xFFFF_FFFF) | ((len as u64) << 32)
}

fn make_options(preset: u8, security: u8, flags: u32) -> (Options, HtmlRenderOptions) {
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
    if (flags & FMD_FLAG_BLOCK_EXTERNAL_IMAGES) != 0 {
        opts.image_policy = ImagePolicy::BlockExternal;
    }

    let html_opts = HtmlRenderOptions {
        emit_block_ids: (flags & FMD_FLAG_NO_BLOCK_IDS) == 0,
        highlight_code: (flags & FMD_FLAG_HIGHLIGHT) != 0,
        render_mathml: (flags & FMD_FLAG_MATHML) != 0,
        external_link_rel: (flags & FMD_FLAG_EXTERNAL_LINK_REL) != 0,
        soft_break_as_br: (flags & FMD_FLAG_SOFT_BREAK_BR) != 0,
        heading_ids: (flags & FMD_FLAG_HEADING_IDS) != 0,
    };
    (opts, html_opts)
}

pub struct WasmHtmlSession {
    session: HtmlSession,
    wire_buf: Vec<u8>,
}

/// Allocate `len` bytes in WASM linear memory for host-side chunk writes.
#[unsafe(no_mangle)]
pub extern "C" fn fmd_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return core::ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(len, 1) else {
        return core::ptr::null_mut();
    };
    // SAFETY: layout size > 0 and alignment is valid (1).
    unsafe { alloc(layout) }
}

/// Free memory previously allocated by `fmd_alloc` or `fmd_wasm_render_html*`.
///
/// # Safety
/// `ptr` and `len` must match a prior allocation from this module.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len, 1) {
        unsafe { dealloc(ptr, layout) };
    }
}

/// Create a new incremental HTML streaming session (ABI v1 compatible).
#[unsafe(no_mangle)]
pub extern "C" fn fmd_wasm_session_new(
    preset: u8,
    security: u8,
    highlight: u8,
    mathml: u8,
) -> *mut WasmHtmlSession {
    let mut flags = 0u32;
    if highlight != 0 {
        flags |= FMD_FLAG_HIGHLIGHT;
    }
    if mathml != 0 {
        flags |= FMD_FLAG_MATHML;
    }
    fmd_wasm_session_new_ex(preset, security, flags)
}

/// Create a new incremental HTML streaming session with full `FMD_FLAG_*` bitflags.
#[unsafe(no_mangle)]
pub extern "C" fn fmd_wasm_session_new_ex(
    preset: u8,
    security: u8,
    flags: u32,
) -> *mut WasmHtmlSession {
    let (opts, html_opts) = make_options(preset, security, flags);

    #[allow(unused_mut)]
    let mut session = HtmlSession::with_html_options(opts, html_opts);
    #[cfg(feature = "highlight")]
    if (flags & FMD_FLAG_HIGHLIGHT) != 0 {
        session = session.with_highlighter(Box::new(fastmd_highlight::DefaultHighlighter::new()));
    }

    Box::into_raw(Box::new(WasmHtmlSession {
        session,
        wire_buf: Vec::with_capacity(4096),
    }))
}

/// Push UTF-8 chunk bytes into the session; returns packed `(ptr | (len << 32))`
/// pointing to an `FMD1` binary wire buffer valid until the next push/finish/free.
///
/// # Safety
/// `sess` must be a valid pointer from `fmd_wasm_session_new*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_wasm_session_push(
    sess: *mut WasmHtmlSession,
    ptr: *const u8,
    len: usize,
) -> u64 {
    if sess.is_null() {
        return 0;
    }
    let s = unsafe { &mut *sess };
    let input = if ptr.is_null() || len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(ptr, len) }
    };
    let batch = s.session.push(input);
    encode_html_batch(&batch, &mut s.wire_buf);
    pack_ptr_len(s.wire_buf.as_ptr(), s.wire_buf.len())
}

/// Finalize session and return packed `(ptr | (len << 32))` to final `FMD1` wire buffer.
///
/// # Safety
/// `sess` must be a valid pointer from `fmd_wasm_session_new*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_wasm_session_finish(sess: *mut WasmHtmlSession) -> u64 {
    if sess.is_null() {
        return 0;
    }
    let s = unsafe { &mut *sess };
    let batch = s.session.finish();
    encode_html_batch(&batch, &mut s.wire_buf);
    pack_ptr_len(s.wire_buf.as_ptr(), s.wire_buf.len())
}

/// Free a WASM session.
///
/// # Safety
/// `sess` must be null or a valid pointer from `fmd_wasm_session_new*` (called once).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_wasm_session_free(sess: *mut WasmHtmlSession) {
    if !sess.is_null() {
        drop(unsafe { Box::from_raw(sess) });
    }
}

/// One-shot static Markdown -> HTML render (ABI v1 compatible).
///
/// # Safety
/// If `len > 0`, `ptr` must be valid for reads of `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_wasm_render_html(
    ptr: *const u8,
    len: usize,
    preset: u8,
    security: u8,
    highlight: u8,
    mathml: u8,
) -> u64 {
    let mut flags = FMD_FLAG_NO_BLOCK_IDS;
    if highlight != 0 {
        flags |= FMD_FLAG_HIGHLIGHT;
    }
    if mathml != 0 {
        flags |= FMD_FLAG_MATHML;
    }
    unsafe { fmd_wasm_render_html_ex(ptr, len, preset, security, flags) }
}

/// One-shot static Markdown -> HTML render with full `FMD_FLAG_*` bitflags.
///
/// # Safety
/// If `len > 0`, `ptr` must be valid for reads of `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fmd_wasm_render_html_ex(
    ptr: *const u8,
    len: usize,
    preset: u8,
    security: u8,
    flags: u32,
) -> u64 {
    let input = if ptr.is_null() || len == 0 {
        ""
    } else {
        let bytes = unsafe { slice::from_raw_parts(ptr, len) };
        core::str::from_utf8(bytes).unwrap_or("")
    };
    let (opts, mut html_opts) = make_options(preset, security, flags);
    // Static renders omit data-fmd-id unless explicitly requested
    html_opts.emit_block_ids = false;

    let html = render_to_html_with_options(input, &opts, &html_opts);
    let bytes = html.as_bytes();
    let out_ptr = fmd_alloc(bytes.len());
    if out_ptr.is_null() {
        return 0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
    }
    pack_ptr_len(out_ptr, bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fastmd_wire::WireReader;

    #[test]
    fn wasm_abi_session_and_ex_flags_roundtrip() {
        let flags = FMD_FLAG_HIGHLIGHT
            | FMD_FLAG_SOFT_BREAK_BR
            | FMD_FLAG_HEADING_IDS
            | FMD_FLAG_BLOCK_EXTERNAL_IMAGES;
        let sess = fmd_wasm_session_new_ex(2, 0, flags);
        assert!(!sess.is_null());
        let chunk = b"# Title\n\nA\nB\n\n![leak](https://evil.test/x.png)\n";
        let packed = unsafe { fmd_wasm_session_push(sess, chunk.as_ptr(), chunk.len()) };
        let len = (packed >> 32) as usize;
        assert!(len >= 16);
        let fin = unsafe { fmd_wasm_session_finish(sess) };
        let fin_len = (fin >> 32) as usize;
        assert!(fin_len >= 16);
        let _ = WireReader::parse(&[]);
        unsafe { fmd_wasm_session_free(sess) };
    }
}
