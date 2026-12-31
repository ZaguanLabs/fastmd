//! Incremental `StreamSession` and static `parse_document` entrypoints.
//!
//! Guarantees UTF-8 chunk-boundary safety, `\r\n` split normalization, NUL replacement,
//! and strict equivalence between `StreamSession(StrictEventual)` and `parse_document`.

use crate::block::{BlockDelta, BlockEngine};
use crate::config::Options;
use crate::simd::find_byte;
use alloc::string::String;
use alloc::vec::Vec;

/// Stateful incremental Markdown streaming session.
///
/// Accepts arbitrary `&[u8]` byte chunks (including mid-UTF-8 codepoint splits and
/// split `\r\n` sequences), commits completed lines once in $O(\Delta)$, and keeps
/// only the active trailing partial line in a lightweight scratch buffer.
#[derive(Clone, Debug)]
pub struct StreamSession {
    pub engine: BlockEngine,
    /// Pending incomplete UTF-8 sequence (at most 3 bytes) across chunk boundaries.
    utf8_tail: [u8; 4],
    utf8_tail_len: u8,
    /// True if the previous chunk ended on `\r` (may be followed by `\n`).
    pending_cr: bool,
    /// Current incomplete line (no `\n` received yet).
    partial_line: String,
    /// Total normalized bytes ingested so far (enforces `Limits::max_input_bytes`).
    total_bytes: u32,
}

impl StreamSession {
    pub fn new(options: Options) -> Self {
        Self {
            engine: BlockEngine::new(options),
            utf8_tail: [0; 4],
            utf8_tail_len: 0,
            pending_cr: false,
            partial_line: String::new(),
            total_bytes: 0,
        }
    }

    /// Push a chunk of raw bytes into the streaming parser.
    /// Returns the incremental `BlockDelta` events emitted by completed lines.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<BlockDelta> {
        if self.engine.finished || chunk.is_empty() {
            return Vec::new();
        }
        self.engine.deltas.clear();

        let max_bytes = self.engine.options.limits.max_input_bytes;
        let remaining_cap = max_bytes.saturating_sub(self.total_bytes) as usize;
        if remaining_cap == 0 {
            return Vec::new();
        }
        let slice = if chunk.len() > remaining_cap {
            &chunk[..remaining_cap]
        } else {
            chunk
        };
        self.total_bytes = self.total_bytes.saturating_add(slice.len() as u32);

        // If we have a pending partial UTF-8 sequence from the previous chunk,
        // complete ONLY that single character (at most 4 bytes total) so we never
        // slice across a subsequent multi-byte character in `slice`.
        let mut offset = 0usize;
        while self.utf8_tail_len > 0 && offset < slice.len() {
            let lead = self.utf8_tail[0];
            let expected = utf8_char_width(lead);
            let tlen = self.utf8_tail_len as usize;
            let need = expected.saturating_sub(tlen);
            let take = need.min(slice.len() - offset);
            self.utf8_tail[tlen..tlen + take].copy_from_slice(&slice[offset..offset + take]);
            self.utf8_tail_len = (tlen + take) as u8;
            offset += take;

            if (self.utf8_tail_len as usize) < expected {
                // Entire `slice` was consumed without completing the char yet
                return core::mem::take(&mut self.engine.deltas);
            }

            let buf = self.utf8_tail;
            let len = self.utf8_tail_len as usize;
            match core::str::from_utf8(&buf[..len]) {
                Ok(valid) => {
                    self.utf8_tail_len = 0;
                    self.ingest_str(valid);
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        let valid = core::str::from_utf8(&buf[..valid_up_to]).unwrap();
                        self.ingest_str(valid);
                    }
                    let err_len = err.error_len().unwrap_or(1);
                    self.ingest_str("\u{FFFD}");
                    let consumed = valid_up_to + err_len;
                    let rem = len.saturating_sub(consumed);
                    self.utf8_tail[..rem].copy_from_slice(&buf[consumed..len]);
                    self.utf8_tail_len = rem as u8;
                    // Flush any valid ASCII/complete bytes remaining in `utf8_tail`
                    if rem > 0 {
                        let b2 = self.utf8_tail;
                        if let Ok(v2) = core::str::from_utf8(&b2[..rem]) {
                            self.utf8_tail_len = 0;
                            self.ingest_str(v2);
                        }
                    }
                }
            }
        }

        // Fast-path UTF-8 validation on remaining slice
        let mut rem = &slice[offset..];
        while !rem.is_empty() {
            match core::str::from_utf8(rem) {
                Ok(s) => {
                    self.ingest_str(s);
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        let s = core::str::from_utf8(&rem[..valid_up_to]).unwrap();
                        self.ingest_str(s);
                    }
                    if let Some(err_len) = err.error_len() {
                        self.ingest_str("\u{FFFD}");
                        rem = &rem[valid_up_to + err_len..];
                    } else {
                        // Incomplete UTF-8 bytes at end of chunk: save for next `push()`
                        let tail = &rem[valid_up_to..];
                        self.utf8_tail[..tail.len()].copy_from_slice(tail);
                        self.utf8_tail_len = tail.len() as u8;
                        break;
                    }
                }
            }
        }

        core::mem::take(&mut self.engine.deltas)
    }

    /// Push a UTF-8 string chunk.
    #[inline]
    pub fn push_str(&mut self, chunk: &str) -> Vec<BlockDelta> {
        self.push(chunk.as_bytes())
    }

    /// Current un-terminated trailing line (no `\n` received yet).
    #[inline]
    pub fn partial_line(&self) -> &str {
        &self.partial_line
    }

    /// Complete the stream: flush any trailing incomplete UTF-8 or partial line and finalize all open blocks.
    pub fn finish(&mut self) -> Vec<BlockDelta> {
        if self.engine.finished {
            return Vec::new();
        }
        self.engine.deltas.clear();

        if self.utf8_tail_len > 0 {
            self.utf8_tail_len = 0;
            self.partial_line.push('\u{FFFD}');
        }
        if self.pending_cr {
            self.pending_cr = false;
            let line = core::mem::take(&mut self.partial_line);
            self.engine.feed_line(&line);
            self.partial_line = line;
            self.partial_line.clear();
        }
        if !self.partial_line.is_empty() {
            let line = core::mem::take(&mut self.partial_line);
            self.engine.feed_line(&line);
            self.partial_line = line;
            self.partial_line.clear();
        }
        self.engine.finish();
        core::mem::take(&mut self.engine.deltas)
    }

    /// Ingest validated UTF-8 text, normalizing `\r\n`, bare `\r`, and `\0` -> `U+FFFD`,
    /// and feeding each complete line to `BlockEngine::feed_line`.
    fn ingest_str(&mut self, mut s: &str) {
        if self.pending_cr {
            self.pending_cr = false;
            if let Some(rest) = s.strip_prefix('\n') {
                s = rest;
            }
            let line = core::mem::take(&mut self.partial_line);
            self.engine.feed_line(&line);
            self.partial_line = line;
            self.partial_line.clear();
        }

        let bytes = s.as_bytes();
        // Fast path: no `\r` and no `\0` (99.9% of modern UTF-8 inputs!)
        let has_cr_or_nul = find_byte(bytes, b'\r').is_some() || find_byte(bytes, 0).is_some();
        if !has_cr_or_nul {
            let mut pos = 0;
            while pos < bytes.len() {
                if let Some(rel) = find_byte(&bytes[pos..], b'\n') {
                    let nl = pos + rel;
                    if self.partial_line.is_empty() {
                        // Zero-copy direct line feed!
                        self.engine.feed_line(&s[pos..nl]);
                    } else {
                        self.partial_line.push_str(&s[pos..nl]);
                        let line = core::mem::take(&mut self.partial_line);
                        self.engine.feed_line(&line);
                        self.partial_line = line;
                        self.partial_line.clear();
                    }
                    pos = nl + 1;
                } else {
                    self.partial_line.push_str(&s[pos..]);
                    break;
                }
            }
            return;
        }

        // General path: handle `\r\n`, lone `\r`, and `\0` -> `\u{FFFD}`
        let mut i = 0;
        let mut seg_start = 0;
        while i < bytes.len() {
            match bytes[i] {
                0 => {
                    self.partial_line.push_str(&s[seg_start..i]);
                    self.partial_line.push('\u{FFFD}');
                    i += 1;
                    seg_start = i;
                }
                b'\n' => {
                    self.partial_line.push_str(&s[seg_start..i]);
                    let line = core::mem::take(&mut self.partial_line);
                    self.engine.feed_line(&line);
                    self.partial_line = line;
                    self.partial_line.clear();
                    i += 1;
                    seg_start = i;
                }
                b'\r' => {
                    self.partial_line.push_str(&s[seg_start..i]);
                    if i + 1 < bytes.len() {
                        let line = core::mem::take(&mut self.partial_line);
                        self.engine.feed_line(&line);
                        self.partial_line = line;
                        self.partial_line.clear();
                        if bytes[i + 1] == b'\n' {
                            i += 2;
                        } else {
                            i += 1;
                        }
                        seg_start = i;
                    } else {
                        // '\r' at exact end of chunk: wait for next chunk to check for '\n'
                        self.pending_cr = true;
                        i += 1;
                        seg_start = i;
                    }
                }
                _ => i += 1,
            }
        }
        if seg_start < bytes.len() {
            self.partial_line.push_str(&s[seg_start..]);
        }
    }
}

#[inline]
const fn utf8_char_width(lead: u8) -> usize {
    if lead < 0x80 {
        1
    } else if lead & 0xE0 == 0xC0 {
        2
    } else if lead & 0xF0 == 0xE0 {
        3
    } else if lead & 0xF8 == 0xF0 {
        4
    } else {
        1
    }
}

/// Static one-shot parse using the exact same incremental engine (with delta emission disabled).
pub fn parse_document(input: &str, options: Options) -> BlockEngine {
    let est_blocks = (input.len() / 48).clamp(16, 65_536);
    let mut session = StreamSession {
        engine: BlockEngine::with_capacity(options, est_blocks, false),
        utf8_tail: [0; 4],
        utf8_tail_len: 0,
        pending_cr: false,
        partial_line: String::new(),
        total_bytes: 0,
    };
    session.push_str(input);
    session.finish();
    session.engine
}
