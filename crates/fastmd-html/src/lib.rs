#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use fastmd_core::inline::try_plain_inline_fast_path;
use fastmd_core::security::{
    ImageDecision, escape_html_text, evaluate_image_url, is_safe_url, write_sanitized_raw_html,
};
use fastmd_core::util::percent_encode_url;
use fastmd_core::{
    AlertKind, Alignment, BlockData, BlockDelta, BlockEngine, BlockId, BlockKind, BlockNode,
    Extensions, FenceKind, Inline, InlineContext, ListKind, Options, RefIndex, SecurityProfile,
    StreamSession, StreamingPolicy, extract_plain_text, parse_document, parse_inlines,
};

#[cfg(feature = "highlight")]
use fastmd_highlight::{HighlightState, Highlighter, LangId, Token, TokenKind};

/// Fine-grained patch operation kind for streaming web UIs.
#[repr(u8)]
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum HtmlPatchOpKind {
    AppendBlock = 0,
    ReplaceBlock = 1,
    AppendBlockContent = 2,
    ReplaceBlockTail = 3,
    RemoveBlock = 4,
    SealBlock = 5,
}

/// Target slot inside an open container block for `AppendBlockContent` / `ReplaceBlockTail`.
#[repr(u8)]
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum PatchSlot {
    None = 0,
    CodeBody = 1,
    TableBody = 2,
    ListItems = 3,
    SemanticBody = 4,
}

/// Single incremental HTML patch operation referencing a slice in `HtmlPatchBatch::payload`.
#[derive(Clone, Eq, PartialEq, Debug)]
pub struct HtmlPatchOp {
    pub kind: HtmlPatchOpKind,
    pub block_id: BlockId,
    pub block_kind: BlockKind,
    pub slot: PatchSlot,
    pub provisional: bool,
    pub html_range: Range<u32>,
}

/// One push/finish batch of HTML patches backed by a single contiguous payload buffer.
#[derive(Clone, Eq, PartialEq, Debug, Default)]
pub struct HtmlPatchBatch {
    pub ops: Vec<HtmlPatchOp>,
    pub payload: String,
}

impl HtmlPatchBatch {
    #[inline]
    pub fn html_for(&self, op: &HtmlPatchOp) -> &str {
        &self.payload[op.html_range.start as usize..op.html_range.end as usize]
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    fn push_op(
        &mut self,
        kind: HtmlPatchOpKind,
        block_id: BlockId,
        block_kind: BlockKind,
        slot: PatchSlot,
        provisional: bool,
        html: &str,
    ) {
        let start = self.payload.len() as u32;
        self.payload.push_str(html);
        let end = self.payload.len() as u32;
        self.ops.push(HtmlPatchOp {
            kind,
            block_id,
            block_kind,
            slot,
            provisional,
            html_range: start..end,
        });
    }
}

/// Rendering configuration for `fastmd-html`.
#[derive(Clone, Debug)]
pub struct HtmlRenderOptions {
    /// Emit `data-fmd-id` and `data-fmd-provisional` attributes on top-level blocks (for DOM patching).
    pub emit_block_ids: bool,
    /// Enable syntax highlighting on fenced code blocks when a highlighter is supplied.
    pub highlight_code: bool,
    /// Use built-in `fastmd-math` TeX->MathML renderer when `math` feature is enabled.
    pub render_mathml: bool,
    /// Add `rel="noopener noreferrer"` on external links in `StrictAi` profile.
    pub external_link_rel: bool,
    /// Render single soft line breaks (`\n`) as `<br />\n` (chat mode) instead of CommonMark reflow.
    pub soft_break_as_br: bool,
    /// Auto-generate deduplicated GitHub-style `id="..."` anchor attributes on headings (`h1`..`h6`).
    pub heading_ids: bool,
}

impl Default for HtmlRenderOptions {
    fn default() -> Self {
        Self {
            emit_block_ids: false,
            highlight_code: false,
            render_mathml: false,
            external_link_rel: false,
            soft_break_as_br: false,
            heading_ids: false,
        }
    }
}

/// Deterministic GitHub-style heading slug tracker with per-`BlockId` stability across streaming updates.
#[derive(Clone, Debug, Default)]
pub struct HeadingSlugger {
    by_block: BTreeMap<BlockId, (String, String)>, // BlockId -> (base_slug, assigned_slug)
}

impl HeadingSlugger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn remove(&mut self, id: BlockId) {
        self.by_block.remove(&id);
    }

    /// Assign or return the deduplicated slug for `block_id` given its plain heading text.
    /// In static mode pass unique sequential `BlockId`s; in streaming mode pass the block's stable `BlockId`.
    pub fn slug_for(&mut self, block_id: BlockId, heading_plain_text: &str) -> String {
        let base = github_slug(heading_plain_text);
        if let Some((prev_base, prev_assigned)) = self.by_block.get(&block_id) {
            if prev_base == &base {
                return prev_assigned.clone();
            }
        }
        // Remove previous entry for this block_id before checking collisions
        self.by_block.remove(&block_id);
        let mut candidate = base.clone();
        let mut suffix = 1u32;
        while self
            .by_block
            .values()
            .any(|(_, assigned)| assigned == &candidate)
        {
            candidate = format!("{base}-{suffix}");
            suffix += 1;
        }
        self.by_block
            .insert(block_id, (base, candidate.clone()));
        candidate
    }
}

/// Convert heading plain text into a GitHub-style anchor slug.
pub fn github_slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.trim().chars() {
        if ch == ' ' || ch == '-' {
            out.push('-');
        } else if ch == '_' {
            out.push('_');
        } else if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
    }
    if out.is_empty() {
        String::from("section")
    } else {
        out
    }
}

/// Render a complete Markdown string directly to HTML (static fast path).
pub fn render_to_html(input: &str, options: &Options) -> String {
    render_to_html_with_options(input, options, &HtmlRenderOptions::default())
}

/// Render a complete Markdown string to HTML with custom HTML render options.
pub fn render_to_html_with_options(
    input: &str,
    options: &Options,
    html_opts: &HtmlRenderOptions,
) -> String {
    let mut engine = parse_document(input, options.clone());
    let mut out = String::with_capacity(input.len() + (input.len() >> 2) + 64);
    render_engine_into(&mut engine, html_opts, &mut out);
    out
}

/// Render an already-parsed `BlockEngine` to HTML.
pub fn render_engine_to_html(engine: &mut BlockEngine, html_opts: &HtmlRenderOptions) -> String {
    let mut out = String::with_capacity(512);
    render_engine_into(engine, html_opts, &mut out);
    out
}

fn render_engine_into(engine: &mut BlockEngine, html_opts: &HtmlRenderOptions, out: &mut String) {
    let blocks = &engine.blocks;
    let options = &engine.options;
    let refs = &mut engine.refs;
    let footnote_defs = &engine.footnote_defs;
    let mut slugger = HeadingSlugger::new();
    for &blk_idx in &blocks[0].children {
        render_block_ref(
            blocks,
            options,
            refs,
            footnote_defs,
            blk_idx,
            false,
            false,
            false,
            html_opts,
            &mut slugger,
            out,
        );
    }
}

#[cfg(feature = "highlight")]
struct CodeBlockStreamState {
    lang: LangId,
    highlight_state: HighlightState,
    emitted_lines: usize,
}

#[cfg(not(feature = "highlight"))]
struct CodeBlockStreamState {
    emitted_lines: usize,
}

struct TrackedBlock {
    emitted: bool,
    sealed: bool,
    code_stream: Option<CodeBlockStreamState>,
    table_emitted_rows: usize,
}

/// Stateful incremental HTML streaming session emitting fine-grained 6-op `HtmlPatchBatch`es.
pub struct HtmlSession {
    pub stream: StreamSession,
    pub html_opts: HtmlRenderOptions,
    tracked: BTreeMap<BlockId, TrackedBlock>,
    /// Mapping from `BlockId` -> arena index for top-level blocks (supports `StrictEventual` back-patches).
    id_to_idx: BTreeMap<BlockId, usize>,
    /// Deduplicated heading anchor tracker persistent across streaming patches.
    slugger: HeadingSlugger,
    /// Currently displayed provisional tail block ID (if partial line creates a synthetic block).
    provisional_tail_id: Option<BlockId>,
    #[cfg(feature = "highlight")]
    highlighter: Option<alloc::boxed::Box<dyn Highlighter>>,
}

impl HtmlSession {
    pub fn new(options: Options) -> Self {
        let mut html_opts = HtmlRenderOptions::default();
        html_opts.emit_block_ids = true;
        Self::with_html_options(options, html_opts)
    }

    pub fn with_html_options(options: Options, html_opts: HtmlRenderOptions) -> Self {
        Self {
            stream: StreamSession::new(options),
            html_opts,
            tracked: BTreeMap::new(),
            id_to_idx: BTreeMap::new(),
            slugger: HeadingSlugger::new(),
            provisional_tail_id: None,
            #[cfg(feature = "highlight")]
            highlighter: None,
        }
    }

    #[cfg(feature = "highlight")]
    pub fn with_highlighter(mut self, hl: alloc::boxed::Box<dyn Highlighter>) -> Self {
        self.html_opts.highlight_code = true;
        self.highlighter = Some(hl);
        self
    }

    /// Push a chunk of UTF-8/raw bytes and return incremental HTML patch operations.
    pub fn push(&mut self, chunk: &[u8]) -> HtmlPatchBatch {
        let deltas = self.stream.push(chunk);
        let mut batch = HtmlPatchBatch::default();
        self.apply_deltas(&deltas, &mut batch);
        self.emit_partial_line_preview(&mut batch);
        batch
    }

    #[inline]
    pub fn push_str(&mut self, chunk: &str) -> HtmlPatchBatch {
        self.push(chunk.as_bytes())
    }

    /// Finalize the stream, flush any remaining partial line, resolve strict CommonMark rules,
    /// seal all blocks, and return the final patch batch.
    pub fn finish(&mut self) -> HtmlPatchBatch {
        let mut batch = HtmlPatchBatch::default();
        if let Some(tid) = self.provisional_tail_id.take() {
            batch.push_op(
                HtmlPatchOpKind::RemoveBlock,
                tid,
                BlockKind::Paragraph,
                PatchSlot::None,
                false,
                "",
            );
        }
        let deltas = self.stream.finish();
        self.apply_deltas(&deltas, &mut batch);
        batch
    }

    /// Render the complete current document state as a single HTML string (useful for verification).
    pub fn render_full_html(&mut self) -> String {
        render_engine_to_html(&mut self.stream.engine, &self.html_opts)
    }

    fn apply_deltas(&mut self, deltas: &[BlockDelta], batch: &mut HtmlPatchBatch) {
        if deltas.is_empty() {
            return;
        }
        // Remove synthetic partial-line block before committing real blocks
        if let Some(tid) = self.provisional_tail_id.take() {
            batch.push_op(
                HtmlPatchOpKind::RemoveBlock,
                tid,
                BlockKind::Paragraph,
                PatchSlot::None,
                false,
                "",
            );
        }

        let strict_eventual =
            self.stream.engine.options.streaming_policy == StreamingPolicy::StrictEventual;

        // Track blocks needing full re-render vs incremental line/row append in this batch
        let mut dirty_full: Vec<usize> = Vec::new();
        let mut removed: Vec<(BlockId, BlockKind)> = Vec::new();
        let mut sealed: Vec<usize> = Vec::new();
        let mut code_appends: Vec<(usize, usize)> = Vec::new();
        let mut table_appends: Vec<(usize, usize)> = Vec::new();

        for d in deltas {
            match *d {
                BlockDelta::Created(idx) | BlockDelta::Modified(idx) => {
                    if !dirty_full.contains(&idx) {
                        dirty_full.push(idx);
                    }
                }
                BlockDelta::CodeLineAppended { top_idx, line_idx } => {
                    code_appends.push((top_idx, line_idx));
                }
                BlockDelta::TableRowAppended { top_idx, row_idx } => {
                    table_appends.push((top_idx, row_idx));
                }
                BlockDelta::Removed(idx) => {
                    let id = self.stream.engine.blocks[idx].stable_id;
                    let bk = block_kind_of(&self.stream.engine.blocks[idx].data);
                    dirty_full.retain(|&x| x != idx);
                    sealed.retain(|&x| x != idx);
                    if self.tracked.remove(&id).is_some_and(|t| t.emitted) {
                        removed.push((id, bk));
                    }
                    self.id_to_idx.remove(&id);
                }
                BlockDelta::Sealed(idx) => {
                    if !sealed.contains(&idx) {
                        sealed.push(idx);
                    }
                }
                BlockDelta::InvalidatedByRef(bid) => {
                    if strict_eventual {
                        if let Some(&idx) = self.id_to_idx.get(&bid) {
                            if !dirty_full.contains(&idx) {
                                dirty_full.push(idx);
                            }
                        }
                    }
                }
            }
        }

        // 1. Emit removals
        for (id, bk) in removed {
            self.slugger.remove(id);
            batch.push_op(HtmlPatchOpKind::RemoveBlock, id, bk, PatchSlot::None, false, "");
        }

        // 2. Emit Created / Modified / Back-patched blocks
        for idx in dirty_full {
            let id = self.stream.engine.blocks[idx].stable_id;
            let bk = block_kind_of(&self.stream.engine.blocks[idx].data);
            let is_open = self.stream.engine.blocks[idx].open;
            self.id_to_idx.insert(id, idx);

            let already_emitted = self.tracked.get(&id).is_some_and(|t| t.emitted);
            let mut html = String::new();
            let track_unres = strict_eventual;
            render_block(
                &mut self.stream.engine,
                idx,
                false,
                is_open,
                track_unres,
                &self.html_opts,
                &mut self.slugger,
                &mut html,
            );

            let op_kind = if already_emitted {
                HtmlPatchOpKind::ReplaceBlock
            } else {
                HtmlPatchOpKind::AppendBlock
            };
            batch.push_op(op_kind, id, bk, PatchSlot::None, is_open, &html);

            let code_lines_now = match &self.stream.engine.blocks[idx].data {
                BlockData::FencedCode { line_spans, .. } => Some(line_spans.len()),
                _ => None,
            };
            let table_rows_now = match &self.stream.engine.blocks[idx].data {
                BlockData::Table { rows, .. } => rows.len(),
                _ => 0,
            };

            let code_stream = code_lines_now.map(|emitted_lines| {
                #[cfg(feature = "highlight")]
                {
                    let lang_str = match &self.stream.engine.blocks[idx].data {
                        BlockData::FencedCode { lang, .. } => lang.as_str(),
                        _ => "",
                    };
                    let lang = self
                        .highlighter
                        .as_ref()
                        .map(|h| h.resolve_lang(lang_str))
                        .unwrap_or_default();
                    CodeBlockStreamState {
                        lang,
                        highlight_state: HighlightState::default(),
                        emitted_lines,
                    }
                }
                #[cfg(not(feature = "highlight"))]
                {
                    CodeBlockStreamState { emitted_lines }
                }
            });

            self.tracked.insert(
                id,
                TrackedBlock {
                    emitted: true,
                    sealed: !is_open,
                    code_stream,
                    table_emitted_rows: table_rows_now,
                },
            );
        }

        // 3. Emit O(line) AppendBlockContent for open FencedCode blocks!
        for (top_idx, line_idx) in code_appends {
            let id = self.stream.engine.blocks[top_idx].stable_id;
            let Some(tb) = self.tracked.get_mut(&id) else {
                continue;
            };
            let Some(cs) = tb.code_stream.as_mut() else {
                continue;
            };
            if line_idx < cs.emitted_lines {
                continue;
            }
            let line_str = match &self.stream.engine.blocks[top_idx].data {
                BlockData::FencedCode {
                    content,
                    line_spans,
                    ..
                } => {
                    let (s, e) = line_spans[line_idx];
                    &content[s as usize..e as usize]
                }
                _ => continue,
            };
            let mut line_html = String::with_capacity(line_str.len() + 32);
            #[cfg(feature = "highlight")]
            if self.html_opts.highlight_code {
                if let Some(hl) = self.highlighter.as_ref() {
                    let mut toks = Vec::new();
                    cs.highlight_state = hl.tokenize_line(cs.lang, cs.highlight_state, line_str, &mut toks);
                    render_highlighted_line(line_str, &toks, &mut line_html);
                    line_html.push('\n');
                } else {
                    escape_html_text(line_str, &mut line_html);
                    line_html.push('\n');
                }
            } else {
                escape_html_text(line_str, &mut line_html);
                line_html.push('\n');
            }
            #[cfg(not(feature = "highlight"))]
            {
                escape_html_text(line_str, &mut line_html);
                line_html.push('\n');
            }
            cs.emitted_lines = line_idx + 1;
            // Clear tail and append committed line
            batch.push_op(
                HtmlPatchOpKind::ReplaceBlockTail,
                id,
                BlockKind::FencedCode,
                PatchSlot::CodeBody,
                true,
                "",
            );
            batch.push_op(
                HtmlPatchOpKind::AppendBlockContent,
                id,
                BlockKind::FencedCode,
                PatchSlot::CodeBody,
                true,
                &line_html,
            );
        }

        // 4. Emit O(row) AppendBlockContent for open GFM Table blocks!
        for (top_idx, row_idx) in table_appends {
            let id = self.stream.engine.blocks[top_idx].stable_id;
            let Some(tb) = self.tracked.get_mut(&id) else {
                continue;
            };
            if row_idx < tb.table_emitted_rows {
                continue;
            }
            let mut row_html = String::new();
            let (alignments, row_cells) = match &self.stream.engine.blocks[top_idx].data {
                BlockData::Table {
                    alignments, rows, ..
                } => (alignments.clone(), rows[row_idx].clone()),
                _ => continue,
            };
            let track_unres = strict_eventual;
            render_table_row(
                &mut self.stream.engine,
                id,
                &alignments,
                &row_cells,
                false,
                false,
                track_unres,
                &self.html_opts,
                &mut row_html,
            );
            tb.table_emitted_rows = row_idx + 1;
            batch.push_op(
                HtmlPatchOpKind::AppendBlockContent,
                id,
                BlockKind::Table,
                PatchSlot::TableBody,
                true,
                &row_html,
            );
        }

        // 5. Seal finalized blocks (and re-render once if provisional healing changed on close)
        for idx in sealed {
            let id = self.stream.engine.blocks[idx].stable_id;
            let bk = block_kind_of(&self.stream.engine.blocks[idx].data);
            if let Some(tb) = self.tracked.get_mut(&id) {
                if !tb.sealed {
                    // Re-render final non-provisional HTML for non-code/table blocks (or if SmartHeal was active)
                    let needs_final_replace = !matches!(bk, BlockKind::FencedCode | BlockKind::Table)
                        || matches!(self.stream.engine.blocks[idx].data, BlockData::List { .. });
                    if needs_final_replace {
                        let mut final_html = String::new();
                        render_block(
                            &mut self.stream.engine,
                            idx,
                            false,
                            false,
                            strict_eventual,
                            &self.html_opts,
                            &mut self.slugger,
                            &mut final_html,
                        );
                        batch.push_op(
                            HtmlPatchOpKind::ReplaceBlock,
                            id,
                            bk,
                            PatchSlot::None,
                            false,
                            &final_html,
                        );
                    } else if bk == BlockKind::FencedCode {
                        // Clear any live partial line (e.g. closing fence bytes) from CodeTail
                        batch.push_op(
                            HtmlPatchOpKind::ReplaceBlockTail,
                            id,
                            bk,
                            PatchSlot::CodeBody,
                            false,
                            "",
                        );
                    }
                    batch.push_op(HtmlPatchOpKind::SealBlock, id, bk, PatchSlot::None, false, "");
                    tb.sealed = true;
                }
            }
        }
    }

    /// Emit ultra-low-latency live tail preview for the current incomplete line (`partial_line`).
    fn emit_partial_line_preview(&mut self, batch: &mut HtmlPatchBatch) {
        let partial = self.stream.partial_line();
        if partial.is_empty() || self.stream.engine.finished {
            if let Some(tid) = self.provisional_tail_id.take() {
                batch.push_op(
                    HtmlPatchOpKind::RemoveBlock,
                    tid,
                    BlockKind::Paragraph,
                    PatchSlot::None,
                    false,
                    "",
                );
            }
            return;
        }
        let tip_idx = *self.stream.engine.open_stack.last().unwrap();
        match &self.stream.engine.blocks[tip_idx].data {
            BlockData::FencedCode { fence_char, .. } if self.stream.engine.blocks[tip_idx].parent == 0 => {
                // Suppress potential closing fence prefix (e.g. `` ` `` / `~`) to avoid closing-fence flicker!
                let trimmed = partial.trim_start_matches(' ');
                if !trimmed.is_empty() && trimmed.bytes().all(|b| b == *fence_char) {
                    return;
                }
                // O(line) live tail update inside open code block!
                let top_id = self.stream.engine.blocks[tip_idx].stable_id;
                let mut tail_html = String::with_capacity(partial.len() + 16);
                #[cfg(feature = "highlight")]
                if self.html_opts.highlight_code {
                    if let (Some(hl), Some(tb)) = (self.highlighter.as_ref(), self.tracked.get(&top_id))
                    {
                        if let Some(cs) = tb.code_stream.as_ref() {
                            let mut toks = Vec::new();
                            let _ = hl.tokenize_line(cs.lang, cs.highlight_state, partial, &mut toks);
                            render_highlighted_line(partial, &toks, &mut tail_html);
                        } else {
                            escape_html_text(partial, &mut tail_html);
                        }
                    } else {
                        escape_html_text(partial, &mut tail_html);
                    }
                } else {
                    escape_html_text(partial, &mut tail_html);
                }
                #[cfg(not(feature = "highlight"))]
                {
                    escape_html_text(partial, &mut tail_html);
                }
                batch.push_op(
                    HtmlPatchOpKind::ReplaceBlockTail,
                    top_id,
                    BlockKind::FencedCode,
                    PatchSlot::CodeBody,
                    true,
                    &tail_html,
                );
            }
            BlockData::Paragraph { content } if self.stream.engine.blocks[tip_idx].parent == 0 => {
                let top_id = self.stream.engine.blocks[tip_idx].stable_id;
                let mut combined = String::with_capacity(content.len() + 1 + partial.len());
                combined.push_str(content);
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(partial.trim_start_matches([' ', '\t']));
                let mut html = String::new();
                let mut ctx = InlineContext {
                    options: &self.stream.engine.options,
                    refs: &mut self.stream.engine.refs,
                    footnote_defs: &self.stream.engine.footnote_defs,
                    block_id: top_id,
                    is_live_tail: true,
                    track_unresolved: false,
                };
                let inlines = parse_inlines(&combined, &mut ctx);
                write_open_tag(&mut html, "p", top_id, true, &self.html_opts);
                render_inlines(&inlines, &self.stream.engine.options, &self.html_opts, &mut html);
                html.push_str("</p>\n");
                batch.push_op(
                    HtmlPatchOpKind::ReplaceBlock,
                    top_id,
                    BlockKind::Paragraph,
                    PatchSlot::None,
                    true,
                    &html,
                );
            }
            BlockData::Document if !partial.trim().is_empty() => {
                // Synthetic provisional paragraph for the brand-new first line before its first `\n`
                let synth_id = BlockId(u32::MAX);
                let partial_owned = String::from(partial);
                let mut html = String::new();
                let mut ctx = InlineContext {
                    options: &self.stream.engine.options,
                    refs: &mut self.stream.engine.refs,
                    footnote_defs: &self.stream.engine.footnote_defs,
                    block_id: synth_id,
                    is_live_tail: true,
                    track_unresolved: false,
                };
                let inlines = parse_inlines(&partial_owned, &mut ctx);
                write_open_tag(&mut html, "p", synth_id, true, &self.html_opts);
                render_inlines(&inlines, &self.stream.engine.options, &self.html_opts, &mut html);
                html.push_str("</p>\n");
                let op = if self.provisional_tail_id.is_some() {
                    HtmlPatchOpKind::ReplaceBlock
                } else {
                    self.provisional_tail_id = Some(synth_id);
                    HtmlPatchOpKind::AppendBlock
                };
                batch.push_op(op, synth_id, BlockKind::Paragraph, PatchSlot::None, true, &html);
            }
            _ => {}
        }
    }
}

fn block_kind_of(data: &BlockData) -> BlockKind {
    match data {
        BlockData::Paragraph { .. } | BlockData::Document => BlockKind::Paragraph,
        BlockData::Heading { .. } => BlockKind::Heading,
        BlockData::ThematicBreak => BlockKind::ThematicBreak,
        BlockData::FencedCode { .. } => BlockKind::FencedCode,
        BlockData::IndentedCode { .. } => BlockKind::IndentedCode,
        BlockData::HtmlBlock { .. } => BlockKind::HtmlBlock,
        BlockData::BlockQuote => BlockKind::BlockQuote,
        BlockData::List { .. } => BlockKind::List,
        BlockData::ListItem { .. } => BlockKind::ListItem,
        BlockData::Table { .. } => BlockKind::Table,
        BlockData::MathBlock { .. } => BlockKind::MathBlock,
        BlockData::Alert { .. } => BlockKind::Alert,
        BlockData::SemanticBlock { .. } => BlockKind::SemanticBlock,
        BlockData::FootnoteDef { .. } => BlockKind::FootnoteDef,
    }
}

fn write_open_tag(
    out: &mut String,
    tag: &str,
    id: BlockId,
    provisional: bool,
    html_opts: &HtmlRenderOptions,
) {
    out.push('<');
    out.push_str(tag);
    if html_opts.emit_block_ids {
        out.push_str(&format!(" data-fmd-id=\"{}\"", id.0));
        if provisional {
            out.push_str(" data-fmd-provisional=\"true\"");
        }
    }
    out.push('>');
}

#[allow(clippy::too_many_arguments)]
fn render_block(
    engine: &mut BlockEngine,
    idx: usize,
    in_tight_list: bool,
    is_live_tail: bool,
    track_unresolved: bool,
    html_opts: &HtmlRenderOptions,
    slugger: &mut HeadingSlugger,
    out: &mut String,
) {
    let blocks = &engine.blocks;
    let options = &engine.options;
    let refs = &mut engine.refs;
    let footnote_defs = &engine.footnote_defs;
    render_block_ref(
        blocks,
        options,
        refs,
        footnote_defs,
        idx,
        in_tight_list,
        is_live_tail,
        track_unresolved,
        html_opts,
        slugger,
        out,
    );
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn render_inline_text_fast(
    text: &str,
    options: &Options,
    refs: &mut RefIndex,
    footnote_defs: &BTreeMap<String, usize>,
    block_id: BlockId,
    is_live_tail: bool,
    track_unresolved: bool,
    html_opts: &HtmlRenderOptions,
    out: &mut String,
) {
    if let Some(plain) = try_plain_inline_fast_path(text, options.extensions) {
        escape_html_text(plain, out);
        return;
    }
    let mut ctx = InlineContext {
        options,
        refs,
        footnote_defs,
        block_id,
        is_live_tail,
        track_unresolved,
    };
    let inlines = parse_inlines(text, &mut ctx);
    render_inlines(&inlines, options, html_opts, out);
}

/// Zero-clone recursive block renderer borrowing `&[BlockNode]` separately from `&mut RefIndex`.
#[allow(clippy::too_many_arguments)]
fn render_block_ref(
    blocks: &[BlockNode],
    options: &Options,
    refs: &mut RefIndex,
    footnote_defs: &BTreeMap<String, usize>,
    idx: usize,
    in_tight_list: bool,
    is_live_tail: bool,
    track_unresolved: bool,
    html_opts: &HtmlRenderOptions,
    slugger: &mut HeadingSlugger,
    out: &mut String,
) {
    let blk = &blocks[idx];
    let block_id = blk.stable_id;
    let is_top = blk.parent == 0;
    let emit_id = is_top && html_opts.emit_block_ids;

    match &blk.data {
        BlockData::Document => {
            for &c in &blk.children {
                render_block_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    c,
                    false,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
            }
        }
        BlockData::ThematicBreak => {
            if emit_id {
                out.push_str(&format!("<hr data-fmd-id=\"{}\" />\n", block_id.0));
            } else {
                out.push_str("<hr />\n");
            }
        }
        BlockData::Paragraph { content } => {
            if !in_tight_list {
                if emit_id {
                    write_open_tag(out, "p", block_id, is_live_tail, html_opts);
                } else {
                    out.push_str("<p>");
                }
            }
            render_inline_text_fast(
                content,
                options,
                refs,
                footnote_defs,
                block_id,
                is_live_tail,
                track_unresolved,
                html_opts,
                out,
            );
            if !in_tight_list {
                out.push_str("</p>\n");
            }
        }
        BlockData::Heading { level, content, .. } => {
            let tag = match *level {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            };
            if html_opts.heading_ids {
                let mut ctx = InlineContext {
                    options,
                    refs,
                    footnote_defs,
                    block_id,
                    is_live_tail,
                    track_unresolved,
                };
                let inlines = parse_inlines(content, &mut ctx);
                let mut plain = String::new();
                extract_plain_text(&inlines, &mut plain);
                // Use arena `idx` as unique key for nested headings, `block_id` for top-level
                let slug_key = if is_top {
                    block_id
                } else {
                    BlockId((idx as u32) | 0x8000_0000)
                };
                let slug = slugger.slug_for(slug_key, &plain);
                out.push('<');
                out.push_str(tag);
                out.push_str(" id=\"");
                escape_html_text(&slug, out);
                out.push('"');
                if emit_id {
                    out.push_str(&format!(" data-fmd-id=\"{}\"", block_id.0));
                    if is_live_tail {
                        out.push_str(" data-fmd-provisional=\"true\"");
                    }
                }
                out.push('>');
                render_inlines(&inlines, options, html_opts, out);
                out.push_str("</");
                out.push_str(tag);
                out.push_str(">\n");
                return;
            }
            if emit_id {
                write_open_tag(out, tag, block_id, is_live_tail, html_opts);
            } else {
                out.push('<');
                out.push_str(tag);
                out.push('>');
            }
            render_inline_text_fast(
                content,
                options,
                refs,
                footnote_defs,
                block_id,
                is_live_tail,
                track_unresolved,
                html_opts,
                out,
            );
            out.push_str("</");
            out.push_str(tag);
            out.push_str(">\n");
        }
        BlockData::FencedCode {
            lang,
            title,
            fence_kind,
            content,
            ..
        } => {
            if *fence_kind == FenceKind::Diagram {
                out.push_str("<div class=\"fastmd-diagram\" data-lang=\"");
                escape_html_text(lang, out);
                out.push('"');
                if emit_id {
                    out.push_str(&format!(" data-fmd-id=\"{}\"", block_id.0));
                }
                out.push('>');
                escape_html_text(content, out);
                out.push_str("</div>\n");
                return;
            }
            if emit_id {
                out.push_str(&format!("<pre data-fmd-id=\"{}\"", block_id.0));
                if let Some(t) = title {
                    out.push_str(" data-title=\"");
                    escape_html_text(t, out);
                    out.push('"');
                }
                out.push('>');
            } else {
                out.push_str("<pre>");
            }
            if !lang.is_empty() {
                out.push_str("<code class=\"language-");
                escape_html_text(lang, out);
                out.push_str("\">");
            } else {
                out.push_str("<code>");
            }
            #[cfg(feature = "highlight")]
            if html_opts.highlight_code {
                let hl = fastmd_highlight::DefaultHighlighter::new();
                let lang_id = hl.resolve_lang(lang);
                let mut state = HighlightState::default();
                let mut toks = Vec::new();
                for segment in content.split_inclusive('\n') {
                    let (line, has_nl) = match segment.strip_suffix('\n') {
                        Some(l) => (l, true),
                        None => (segment, false),
                    };
                    state = hl.tokenize_line(lang_id, state, line, &mut toks);
                    render_highlighted_line(line, &toks, out);
                    if has_nl {
                        out.push('\n');
                    }
                }
            } else {
                escape_html_text(content, out);
            }
            #[cfg(not(feature = "highlight"))]
            {
                escape_html_text(content, out);
            }
            out.push_str("</code></pre>\n");
        }
        BlockData::IndentedCode { content } => {
            if emit_id {
                out.push_str(&format!("<pre data-fmd-id=\"{}\"><code>", block_id.0));
            } else {
                out.push_str("<pre><code>");
            }
            escape_html_text(content, out);
            out.push_str("</code></pre>\n");
        }
        BlockData::HtmlBlock { content, .. } => {
            let tagfilter = options.extensions.contains(Extensions::DISALLOWED_RAW_HTML);
            write_sanitized_raw_html(content, options.security, tagfilter, out);
        }
        BlockData::BlockQuote => {
            if emit_id {
                write_open_tag(out, "blockquote", block_id, is_live_tail, html_opts);
                out.push('\n');
            } else {
                out.push_str("<blockquote>\n");
            }
            for &c in &blk.children {
                render_block_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    c,
                    false,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
            }
            out.push_str("</blockquote>\n");
        }
        BlockData::Alert { kind } => {
            let name = match *kind {
                AlertKind::Note => "note",
                AlertKind::Tip => "tip",
                AlertKind::Important => "important",
                AlertKind::Warning => "warning",
                AlertKind::Caution => "caution",
            };
            out.push_str(&format!(
                "<div class=\"fastmd-alert fastmd-alert-{name}\" data-alert=\"{name}\""
            ));
            if emit_id {
                out.push_str(&format!(" data-fmd-id=\"{}\"", block_id.0));
            }
            out.push_str(">\n");
            for &c in &blk.children {
                render_block_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    c,
                    false,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
            }
            out.push_str("</div>\n");
        }
        BlockData::List {
            kind, start, tight, ..
        } => {
            match *kind {
                ListKind::Bullet => {
                    if emit_id {
                        write_open_tag(out, "ul", block_id, is_live_tail, html_opts);
                        out.push('\n');
                    } else {
                        out.push_str("<ul>\n");
                    }
                }
                ListKind::Ordered => {
                    out.push_str("<ol");
                    if *start != 1 {
                        out.push_str(&format!(" start=\"{start}\""));
                    }
                    if emit_id {
                        out.push_str(&format!(" data-fmd-id=\"{}\"", block_id.0));
                    }
                    out.push_str(">\n");
                }
            }
            for &item_idx in &blk.children {
                render_list_item_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    item_idx,
                    *tight,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
            }
            match *kind {
                ListKind::Bullet => out.push_str("</ul>\n"),
                ListKind::Ordered => out.push_str("</ol>\n"),
            }
        }
        BlockData::ListItem { .. } => {
            render_list_item_ref(
                blocks,
                options,
                refs,
                footnote_defs,
                idx,
                in_tight_list,
                is_live_tail,
                track_unresolved,
                html_opts,
                slugger,
                out,
            );
        }
        BlockData::Table {
            alignments,
            header,
            rows,
        } => {
            if emit_id {
                write_open_tag(out, "table", block_id, is_live_tail, html_opts);
                out.push('\n');
            } else {
                out.push_str("<table>\n");
            }
            out.push_str("<thead>\n");
            render_table_row_ref(
                options,
                refs,
                footnote_defs,
                block_id,
                alignments,
                header,
                true,
                is_live_tail,
                track_unresolved,
                html_opts,
                out,
            );
            out.push_str("</thead>\n");
            if !rows.is_empty() {
                out.push_str("<tbody>\n");
                for row in rows {
                    render_table_row_ref(
                        options,
                        refs,
                        footnote_defs,
                        block_id,
                        alignments,
                        row,
                        false,
                        is_live_tail,
                        track_unresolved,
                        html_opts,
                        out,
                    );
                }
                out.push_str("</tbody>\n");
            }
            out.push_str("</table>\n");
        }
        BlockData::MathBlock { content, .. } => {
            let trimmed = content.trim();
            #[cfg(feature = "math")]
            if html_opts.render_mathml {
                out.push_str(&fastmd_math::tex_to_mathml(trimmed, true));
                out.push('\n');
                return;
            }
            out.push_str("<div class=\"fastmd-math\" data-math-style=\"display\"");
            if emit_id {
                out.push_str(&format!(" data-fmd-id=\"{}\"", block_id.0));
            }
            out.push('>');
            escape_html_text(trimmed, out);
            out.push_str("</div>\n");
        }
        BlockData::SemanticBlock {
            tag_name,
            attrs,
            raw_mode,
            content,
            ..
        } => {
            out.push_str("<div class=\"fastmd-semantic fastmd-semantic-");
            escape_html_text(tag_name, out);
            out.push_str("\" data-tag=\"");
            escape_html_text(tag_name, out);
            out.push('"');
            for (k, v) in attrs {
                out.push_str(" data-attr-");
                escape_html_text(k, out);
                out.push_str("=\"");
                escape_html_text(v, out);
                out.push('"');
            }
            if emit_id {
                out.push_str(&format!(" data-fmd-id=\"{}\"", block_id.0));
            }
            out.push_str(">\n");
            if *raw_mode {
                escape_html_text(content, out);
            } else {
                if !content.is_empty() {
                    let mut sub = parse_document(content, options.clone());
                    let inner = render_engine_to_html(&mut sub, &HtmlRenderOptions::default());
                    out.push_str(&inner);
                }
                for &c in &blk.children {
                    render_block_ref(
                        blocks,
                        options,
                        refs,
                        footnote_defs,
                        c,
                        false,
                        is_live_tail,
                        track_unresolved,
                        html_opts,
                        slugger,
                        out,
                    );
                }
            }
            out.push_str("</div>\n");
        }
        BlockData::FootnoteDef { label } => {
            out.push_str("<div class=\"fastmd-footnote-def\" id=\"fn-");
            escape_html_text(label, out);
            out.push_str("\">\n");
            for &c in &blk.children {
                render_block_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    c,
                    false,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
            }
            out.push_str("</div>\n");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_list_item_ref(
    blocks: &[BlockNode],
    options: &Options,
    refs: &mut RefIndex,
    footnote_defs: &BTreeMap<String, usize>,
    item_idx: usize,
    tight: bool,
    is_live_tail: bool,
    track_unresolved: bool,
    html_opts: &HtmlRenderOptions,
    slugger: &mut HeadingSlugger,
    out: &mut String,
) {
    let task_checked = match &blocks[item_idx].data {
        BlockData::ListItem { task_checked, .. } => *task_checked,
        _ => None,
    };
    let children = &blocks[item_idx].children;
    if children.is_empty() {
        out.push_str("<li></li>\n");
        return;
    }

    let first_is_para = matches!(blocks[children[0]].data, BlockData::Paragraph { .. });
    out.push_str("<li>");
    if !tight || !first_is_para {
        out.push('\n');
    }

    for (i, &c_idx) in children.iter().enumerate() {
        let child_is_para = matches!(blocks[c_idx].data, BlockData::Paragraph { .. });
        if i == 0 && task_checked.is_some() {
            let checkbox = if task_checked == Some(true) {
                "<input checked=\"\" disabled=\"\" type=\"checkbox\"> "
            } else {
                "<input disabled=\"\" type=\"checkbox\"> "
            };
            if tight && child_is_para {
                out.push_str(checkbox);
                render_block_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    c_idx,
                    true,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
            } else if child_is_para {
                out.push_str("<p>");
                out.push_str(checkbox);
                render_block_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    c_idx,
                    true,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
                out.push_str("</p>\n");
            } else {
                out.push_str(checkbox);
                render_block_ref(
                    blocks,
                    options,
                    refs,
                    footnote_defs,
                    c_idx,
                    tight,
                    is_live_tail,
                    track_unresolved,
                    html_opts,
                    slugger,
                    out,
                );
            }
        } else {
            if tight && i > 0 && matches!(blocks[children[i - 1]].data, BlockData::Paragraph { .. })
            {
                out.push('\n');
            }
            render_block_ref(
                blocks,
                options,
                refs,
                footnote_defs,
                c_idx,
                tight && child_is_para,
                is_live_tail,
                track_unresolved,
                html_opts,
                slugger,
                out,
            );
        }
    }

    out.push_str("</li>\n");
}

#[allow(clippy::too_many_arguments)]
fn render_table_row(
    engine: &mut BlockEngine,
    block_id: BlockId,
    alignments: &[Alignment],
    cells: &[String],
    is_header: bool,
    is_live_tail: bool,
    track_unresolved: bool,
    html_opts: &HtmlRenderOptions,
    out: &mut String,
) {
    render_table_row_ref(
        &engine.options,
        &mut engine.refs,
        &engine.footnote_defs,
        block_id,
        alignments,
        cells,
        is_header,
        is_live_tail,
        track_unresolved,
        html_opts,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_table_row_ref(
    options: &Options,
    refs: &mut RefIndex,
    footnote_defs: &BTreeMap<String, usize>,
    block_id: BlockId,
    alignments: &[Alignment],
    cells: &[String],
    is_header: bool,
    is_live_tail: bool,
    track_unresolved: bool,
    html_opts: &HtmlRenderOptions,
    out: &mut String,
) {
    let tag = if is_header { "th" } else { "td" };
    out.push_str("<tr>\n");
    for (i, cell) in cells.iter().enumerate() {
        out.push('<');
        out.push_str(tag);
        match alignments.get(i).copied().unwrap_or(Alignment::None) {
            Alignment::Left => out.push_str(" align=\"left\""),
            Alignment::Center => out.push_str(" align=\"center\""),
            Alignment::Right => out.push_str(" align=\"right\""),
            Alignment::None => {}
        }
        out.push('>');
        render_inline_text_fast(
            cell,
            options,
            refs,
            footnote_defs,
            block_id,
            is_live_tail,
            track_unresolved,
            html_opts,
            out,
        );
        out.push_str("</");
        out.push_str(tag);
        out.push_str(">\n");
    }
    out.push_str("</tr>\n");
}

fn render_inlines(
    inlines: &[Inline<'_>],
    options: &Options,
    html_opts: &HtmlRenderOptions,
    out: &mut String,
) {
    let tagfilter = options.extensions.contains(Extensions::DISALLOWED_RAW_HTML);

    for node in inlines {
        match node {
            Inline::Text(s) => escape_html_text(s, out),
            Inline::SoftBreak => {
                if html_opts.soft_break_as_br {
                    out.push_str("<br />\n");
                } else {
                    out.push('\n');
                }
            }
            Inline::HardBreak => out.push_str("<br />\n"),
            Inline::CodeSpan { code, provisional } => {
                if *provisional && html_opts.emit_block_ids {
                    out.push_str("<code data-fmd-provisional=\"true\">");
                } else {
                    out.push_str("<code>");
                }
                escape_html_text(code, out);
                out.push_str("</code>");
            }
            Inline::Emph {
                children,
                provisional,
            } => {
                if *provisional && html_opts.emit_block_ids {
                    out.push_str("<em data-fmd-provisional=\"true\">");
                } else {
                    out.push_str("<em>");
                }
                render_inlines(children, options, html_opts, out);
                out.push_str("</em>");
            }
            Inline::Strong {
                children,
                provisional,
            } => {
                if *provisional && html_opts.emit_block_ids {
                    out.push_str("<strong data-fmd-provisional=\"true\">");
                } else {
                    out.push_str("<strong>");
                }
                render_inlines(children, options, html_opts, out);
                out.push_str("</strong>");
            }
            Inline::Strikethrough {
                children,
                provisional,
            } => {
                if *provisional && html_opts.emit_block_ids {
                    out.push_str("<del data-fmd-provisional=\"true\">");
                } else {
                    out.push_str("<del>");
                }
                render_inlines(children, options, html_opts, out);
                out.push_str("</del>");
            }
            Inline::Link {
                url,
                title,
                children,
                provisional,
            } => {
                if *provisional {
                    out.push_str("<span class=\"fastmd-link-provisional\" data-fmd-provisional=\"true\">");
                    render_inlines(children, options, html_opts, out);
                    out.push_str("</span>");
                    continue;
                }
                let safe_href = if is_safe_url(url, options.security) {
                    let mut encoded = String::with_capacity(url.len());
                    percent_encode_url(url, &mut encoded);
                    encoded
                } else {
                    String::new()
                };
                out.push_str("<a href=\"");
                escape_html_text(&safe_href, out);
                out.push('"');
                if let Some(t) = title {
                    out.push_str(" title=\"");
                    escape_html_text(t, out);
                    out.push('"');
                }
                if html_opts.external_link_rel && options.security == SecurityProfile::StrictAi {
                    out.push_str(" rel=\"noopener noreferrer\"");
                }
                out.push('>');
                render_inlines(children, options, html_opts, out);
                out.push_str("</a>");
            }
            Inline::Image {
                url,
                title,
                alt_children,
                provisional,
            } => {
                let mut alt = String::new();
                extract_plain_text(alt_children, &mut alt);
                if *provisional {
                    out.push_str("<span class=\"fastmd-img-provisional\" data-fmd-provisional=\"true\">");
                    escape_html_text(&alt, out);
                    out.push_str("</span>");
                    continue;
                }
                match evaluate_image_url(url, options.security, &options.image_policy) {
                    ImageDecision::Allow(final_url) => {
                        let mut encoded = String::with_capacity(final_url.len());
                        percent_encode_url(&final_url, &mut encoded);
                        out.push_str("<img src=\"");
                        escape_html_text(&encoded, out);
                        out.push_str("\" alt=\"");
                        escape_html_text(&alt, out);
                        out.push('"');
                        if let Some(t) = title {
                            out.push_str(" title=\"");
                            escape_html_text(t, out);
                            out.push('"');
                        }
                        out.push_str(" />");
                    }
                    ImageDecision::Block => {
                        out.push_str("<span class=\"fastmd-img-blocked\" data-blocked=\"true\">");
                        escape_html_text(&alt, out);
                        out.push_str("</span>");
                    }
                }
            }
            Inline::HtmlInline(raw) => {
                write_sanitized_raw_html(raw, options.security, tagfilter, out);
            }
            Inline::InlineMath { tex, provisional } => {
                #[cfg(feature = "math")]
                if html_opts.render_mathml && !provisional {
                    out.push_str(&fastmd_math::tex_to_mathml(tex, false));
                    continue;
                }
                out.push_str("<span class=\"fastmd-math\" data-math-style=\"inline\"");
                if *provisional {
                    out.push_str(" data-fmd-provisional=\"true\"");
                }
                out.push('>');
                escape_html_text(tex, out);
                out.push_str("</span>");
            }
            Inline::DisplayMath { tex, provisional } => {
                #[cfg(feature = "math")]
                if html_opts.render_mathml && !provisional {
                    out.push_str(&fastmd_math::tex_to_mathml(tex, true));
                    continue;
                }
                out.push_str("<span class=\"fastmd-math\" data-math-style=\"display\"");
                if *provisional {
                    out.push_str(" data-fmd-provisional=\"true\"");
                }
                out.push('>');
                escape_html_text(tex, out);
                out.push_str("</span>");
            }
            Inline::FootnoteRef { label } => {
                out.push_str("<sup class=\"fastmd-footnote-ref\"><a href=\"#fn-");
                escape_html_text(label, out);
                out.push_str("\">");
                escape_html_text(label, out);
                out.push_str("</a></sup>");
            }
            Inline::Citation { text } => {
                out.push_str("<sup class=\"fastmd-citation\" data-citation=\"");
                escape_html_text(text, out);
                out.push_str("\">[");
                escape_html_text(text, out);
                out.push_str("]</sup>");
            }
        }
    }
}

#[cfg(feature = "highlight")]
fn render_highlighted_line(line: &str, tokens: &[Token], out: &mut String) {
    let mut pos = 0usize;
    for tok in tokens {
        let start = tok.start as usize;
        let end = tok.end as usize;
        if start > pos {
            escape_html_text(&line[pos..start], out);
        }
        if tok.kind == TokenKind::Plain {
            escape_html_text(&line[start..end], out);
        } else {
            out.push_str("<span class=\"fmd-");
            out.push_str(token_css_class(tok.kind));
            out.push_str("\">");
            escape_html_text(&line[start..end], out);
            out.push_str("</span>");
        }
        pos = end;
    }
    if pos < line.len() {
        escape_html_text(&line[pos..], out);
    }
}

#[cfg(feature = "highlight")]
fn token_css_class(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Plain => "pl",
        TokenKind::Keyword => "kw",
        TokenKind::ControlFlow => "cf",
        TokenKind::Type => "ty",
        TokenKind::Function => "fn",
        TokenKind::Macro => "mc",
        TokenKind::String => "st",
        TokenKind::Escape => "es",
        TokenKind::Number => "nu",
        TokenKind::Constant => "co",
        TokenKind::Comment => "cm",
        TokenKind::DocComment => "dc",
        TokenKind::Operator => "op",
        TokenKind::Punctuation => "pu",
        TokenKind::Attribute => "at",
        TokenKind::Tag => "tg",
        TokenKind::Property => "pr",
        TokenKind::DiffAdd => "da",
        TokenKind::DiffDel => "dd",
        TokenKind::DiffHeader => "dh",
    }
}
