/**
 * Zero-copy WebAssembly runtime wrapper for `fastmd-wasm` (`slim` and `full` builds).
 *
 * Writes incoming UTF-8 chunk bytes into a reusable WASM scratch slab and reads
 * `FMD1` patch frames directly from WASM linear memory without intermediate JSON/AST copies.
 * Supports both ABI v1 (`fmd_wasm_*`) and extended flags (`fmd_wasm_*_ex`).
 */

import { decodeFmd1, type WirePatchOp } from "../../wire/src/index.ts";

export const Preset = {
  CommonMark: 0,
  Gfm: 1,
  Ai: 2,
} as const;
export type Preset = (typeof Preset)[keyof typeof Preset];

export const SecurityProfile = {
  StrictAi: 0,
  StandardSafe: 1,
  UnsafeRaw: 2,
  PresetDefault: 255,
} as const;
export type SecurityProfile =
  (typeof SecurityProfile)[keyof typeof SecurityProfile];

export const Flags = {
  Highlight: 1 << 0,
  MathML: 1 << 1,
  SoftBreakBr: 1 << 2,
  HeadingIds: 1 << 3,
  BlockExternalImages: 1 << 4,
  ExternalLinkRel: 1 << 5,
  NoBlockIds: 1 << 6,
  GfmFootnotes: 1 << 7,
  MathFences: 1 << 8,
  MathmlAriaLabel: 1 << 9,
  RequireClosedMath: 1 << 10,
  SourcePositions: 1 << 11,
  CjkFriendly: 1 << 12,
  NoSingleTilde: 1 << 13,
  WindowsPaths: 1 << 14,
  AutolinkBoundaries: 1 << 15,
  LeadingWhitespace: 1 << 16,
  CodeMeta: 1 << 17,
  EscapeHtml: 1 << 18,
  SkipHtml: 1 << 19,
  TexDelims: 1 << 20,
  DisableGfmTagfilter: 1 << 21,
} as const;

export interface FastMdWasmExports {
  memory: WebAssembly.Memory;
  fmd_alloc(len: number): number;
  fmd_dealloc(ptr: number, len: number): void;
  fmd_wasm_session_new(
    preset: number,
    security: number,
    highlight: number,
    mathml: number
  ): number;
  fmd_wasm_session_new_ex?(
    preset: number,
    security: number,
    flags: number
  ): number;
  fmd_wasm_session_set_directives?(sess: number, ptr: number, len: number): void;
  fmd_wasm_session_set_leading_whitespace_indent?(sess: number, indent: number): void;
  fmd_wasm_session_open_block_start?(sess: number): number;
  fmd_wasm_session_push(sess: number, ptr: number, len: number): bigint;
  fmd_wasm_session_finish(sess: number): bigint;
  fmd_wasm_session_free(sess: number): void;
  fmd_wasm_set_static_directives?(ptr: number, len: number): void;
  fmd_wasm_set_static_leading_whitespace_indent?(indent: number): void;
  fmd_wasm_set_static_source_offset?(offset: number): void;
  fmd_wasm_render_html(
    ptr: number,
    len: number,
    preset: number,
    security: number,
    highlight: number,
    mathml: number
  ): bigint;
  fmd_wasm_render_html_ex?(
    ptr: number,
    len: number,
    preset: number,
    security: number,
    flags: number
  ): bigint;
  fmd_wasm_render_html_reuse?(
    ptr: number,
    len: number,
    preset: number,
    security: number,
    flags: number
  ): bigint;
}

export interface SessionOptions {
  preset?: Preset;
  security?: SecurityProfile;
  highlight?: boolean;
  mathml?: boolean;
  /** Render single soft newlines (`\n`) as `<br />\n` (chat mode) vs CommonMark reflow (document mode). */
  softBreakAsBr?: boolean;
  /** Auto-generate deduplicated GitHub-style `id="..."` anchor slugs on headings. */
  headingIds?: boolean;
  /** Block external remote `![alt](https://...)` images inside Rust before `<img>` tags are emitted. */
  blockExternalImages?: boolean;
  /** Add `rel="noopener noreferrer"` on external links under `StrictAi`. */
  externalLinkRel?: boolean;
  /** Emit `data-fmd-id` attributes on top-level streamed blocks (default: true for sessions). */
  emitBlockIds?: boolean;
  /** Collect cited footnotes into GFM `<section data-footnotes="">` with numbering and backrefs. */
  gfmFootnotes?: boolean;
  /** Render closed ```` ```math ```` fenced code blocks as display MathML when `mathml` is true. */
  mathFences?: boolean;
  /** Emit `role="img" aria-label="..."` with the raw TeX source on `<math>` elements. */
  mathmlAriaLabel?: boolean;
  /** Demote unclosed block math (`$$` / `\[`) back to paragraphs on finalization. */
  requireClosedMath?: boolean;
  /** Track and emit UTF-8 `data-sourcepos="<start>-<end>"` byte spans on links, images, code blocks, list items, math, and directives. */
  sourcePositions?: boolean;
  /** Base UTF-8 byte offset added to every emitted `data-sourcepos` range on static `renderHtml()` calls. */
  sourceOffset?: number;
  /** Enable CJK-friendly `*`/`~` emphasis/strikethrough flanking rules. */
  cjkFriendly?: boolean;
  /** Allow single-tilde `~x~` strikethrough (default: true; set false to require `~~x~~`). */
  singleTildeStrikethrough?: boolean;
  /** Preserve backslashes in Windows drive (`C:\...`) and UNC (`\\HOST\...`) paths & bare `%` in URLs. */
  windowsPaths?: boolean;
  /** Stop bare URLs at CJK/Arabic punctuation, support IPv6 `[::1]`, and keep unclosed trailing `_`/`~`. */
  autolinkBoundaries?: boolean;
  /** Wrap leading paragraph-line spaces in `<span data-leading-whitespace="">`. */
  leadingWhitespace?: boolean;
  /** Baseline indent columns subtracted per paragraph line when `leadingWhitespace` is true (default: 0). */
  leadingWhitespaceIndent?: number;
  /** Allowlisted remark-style directive names (`:name[label]{attrs}` / `::name[label]{attrs}`). */
  directives?: string[];
  /** Emit fenced code info text after language identifier as `data-meta="..."` on `<code>`. */
  codeMeta?: boolean;
  /** Escape raw HTML blocks and inline HTML tags as literal text. */
  escapeHtml?: boolean;
  /** Drop raw HTML blocks and inline HTML tags completely. */
  skipHtml?: boolean;
  /** Enable LaTeX `\\(...\\)` and `\\[...\\]` math delimiters independently of `$...$` (Issue #11). */
  texDelims?: boolean;
  /** Disable GFM §6.11 disallowed raw HTML tagfilter so downstream sanitizers handle tags uniformly (Issue #11). */
  disableGfmTagfilter?: boolean;
}

export function encodeSessionFlags(opts: SessionOptions = {}, isStatic = false): number {
  let flags = 0;
  if (opts.highlight !== false) flags |= Flags.Highlight;
  if (opts.mathml) flags |= Flags.MathML;
  if (opts.softBreakAsBr) flags |= Flags.SoftBreakBr;
  if (opts.headingIds) flags |= Flags.HeadingIds;
  if (opts.blockExternalImages) flags |= Flags.BlockExternalImages;
  if (opts.externalLinkRel) flags |= Flags.ExternalLinkRel;
  if (isStatic || opts.emitBlockIds === false) flags |= Flags.NoBlockIds;
  if (opts.gfmFootnotes) flags |= Flags.GfmFootnotes;
  if (opts.mathFences) flags |= Flags.MathFences;
  if (opts.mathmlAriaLabel) flags |= Flags.MathmlAriaLabel;
  if (opts.requireClosedMath) flags |= Flags.RequireClosedMath;
  if (opts.sourcePositions) flags |= Flags.SourcePositions;
  if (opts.cjkFriendly) flags |= Flags.CjkFriendly;
  if (opts.singleTildeStrikethrough === false) flags |= Flags.NoSingleTilde;
  if (opts.windowsPaths) flags |= Flags.WindowsPaths;
  if (opts.autolinkBoundaries) flags |= Flags.AutolinkBoundaries;
  if (opts.leadingWhitespace) flags |= Flags.LeadingWhitespace;
  if (opts.codeMeta) flags |= Flags.CodeMeta;
  if (opts.escapeHtml) flags |= Flags.EscapeHtml;
  if (opts.skipHtml) flags |= Flags.SkipHtml;
  if (opts.texDelims) flags |= Flags.TexDelims;
  if (opts.disableGfmTagfilter) flags |= Flags.DisableGfmTagfilter;
  return flags >>> 0;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8");

export class FastMdWasm {
  readonly exports: FastMdWasmExports;
  private scratchPtr = 0;
  private scratchCap = 0;
  private activeStaticDirectives = "";
  private activeStaticLwIndent = 0;
  private activeStaticSourceOffset = 0;

  private constructor(exports: FastMdWasmExports) {
    this.exports = exports;
  }

  static async instantiate(
    wasmSource: BufferSource | WebAssembly.Module
  ): Promise<FastMdWasm> {
    const inst =
      wasmSource instanceof WebAssembly.Module
        ? await WebAssembly.instantiate(wasmSource, {})
        : (await WebAssembly.instantiate(wasmSource, {})).instance;
    return new FastMdWasm(inst.exports as unknown as FastMdWasmExports);
  }

  /**
   * Synchronous WASM instantiation for React render paths, Node.js utilities,
   * and environments that already hold a `WebAssembly.Module` or `BufferSource` (Issue #6.1).
   */
  static instantiateSync(
    wasmSource: BufferSource | WebAssembly.Module
  ): FastMdWasm {
    const mod =
      wasmSource instanceof WebAssembly.Module
        ? wasmSource
        : new WebAssembly.Module(wasmSource);
    const inst = new WebAssembly.Instance(mod, {});
    return new FastMdWasm(inst.exports as unknown as FastMdWasmExports);
  }

  private ensureScratch(minBytes: number): number {
    if (minBytes <= this.scratchCap && this.scratchPtr !== 0) {
      return this.scratchPtr;
    }
    if (this.scratchPtr !== 0) {
      this.exports.fmd_dealloc(this.scratchPtr, this.scratchCap);
    }
    const nextCap = Math.max(4096, minBytes * 2);
    this.scratchPtr = this.exports.fmd_alloc(nextCap);
    this.scratchCap = nextCap;
    return this.scratchPtr;
  }

  /** Write UTF-8 chunk into reusable linear-memory scratch buffer; returns [ptr, byteLen]. */
  writeChunk(chunk: string | Uint8Array): [number, number] {
    if (typeof chunk === "string") {
      const maxLen = chunk.length * 3;
      const ptr = this.ensureScratch(maxLen);
      const mem = new Uint8Array(this.exports.memory.buffer, ptr, this.scratchCap);
      const { written } = encoder.encodeInto(chunk, mem);
      return [ptr, written ?? 0];
    }
    const ptr = this.ensureScratch(chunk.byteLength);
    new Uint8Array(this.exports.memory.buffer, ptr, chunk.byteLength).set(chunk);
    return [ptr, chunk.byteLength];
  }

  unpackSlice(packed: bigint): Uint8Array {
    const ptr = Number(packed & 0xffffffffn);
    const len = Number((packed >> 32n) & 0xffffffffn);
    if (ptr === 0 || len === 0) return new Uint8Array(0);
    return new Uint8Array(this.exports.memory.buffer, ptr, len);
  }

  createSession(opts: SessionOptions = {}): WasmHtmlSession {
    return new WasmHtmlSession(this, opts);
  }

  renderHtml(markdown: string, opts: SessionOptions = {}): string {
    const csv = opts.directives?.length ? opts.directives.join(",") : "";
    if (csv !== this.activeStaticDirectives && this.exports.fmd_wasm_set_static_directives) {
      if (csv.length > 0) {
        const [dPtr, dLen] = this.writeChunk(csv);
        this.exports.fmd_wasm_set_static_directives(dPtr, dLen);
      } else {
        this.exports.fmd_wasm_set_static_directives(0, 0);
      }
      this.activeStaticDirectives = csv;
    }

    const lwIndent = opts.leadingWhitespaceIndent ?? 0;
    if (
      lwIndent !== this.activeStaticLwIndent &&
      this.exports.fmd_wasm_set_static_leading_whitespace_indent
    ) {
      this.exports.fmd_wasm_set_static_leading_whitespace_indent(lwIndent >>> 0);
      this.activeStaticLwIndent = lwIndent;
    }

    const sourceOffset = opts.sourceOffset ?? 0;
    if (
      sourceOffset !== this.activeStaticSourceOffset &&
      this.exports.fmd_wasm_set_static_source_offset
    ) {
      this.exports.fmd_wasm_set_static_source_offset(sourceOffset >>> 0);
      this.activeStaticSourceOffset = sourceOffset;
    }

    const [inPtr, inLen] = this.writeChunk(markdown);
    const preset = opts.preset ?? Preset.Ai;
    const security = opts.security ?? SecurityProfile.PresetDefault;

    // Fast path (Issue #6.2): reuse internal WASM HTML buffer with 0 alloc/copy/dealloc per call.
    if (this.exports.fmd_wasm_render_html_reuse) {
      const packed = this.exports.fmd_wasm_render_html_reuse(
        inPtr,
        inLen,
        preset,
        security,
        encodeSessionFlags(opts, true)
      );
      const view = this.unpackSlice(packed);
      return view.byteLength === 0 ? "" : decoder.decode(view);
    }

    const packed = this.exports.fmd_wasm_render_html_ex
      ? this.exports.fmd_wasm_render_html_ex(
          inPtr,
          inLen,
          preset,
          security,
          encodeSessionFlags(opts, true)
        )
      : this.exports.fmd_wasm_render_html(
          inPtr,
          inLen,
          preset,
          security,
          opts.highlight === false ? 0 : 1,
          opts.mathml ? 1 : 0
        );
    const outPtr = Number(packed & 0xffffffffn);
    const outLen = Number((packed >> 32n) & 0xffffffffn);
    if (outPtr === 0 || outLen === 0) return "";
    const html = decoder.decode(
      new Uint8Array(this.exports.memory.buffer, outPtr, outLen)
    );
    this.exports.fmd_dealloc(outPtr, outLen);
    return html;
  }
}

export class WasmHtmlSession {
  private readonly wasm: FastMdWasm;
  private handle: number;

  constructor(wasm: FastMdWasm, opts: SessionOptions = {}) {
    this.wasm = wasm;
    const preset = opts.preset ?? Preset.Ai;
    const security = opts.security ?? SecurityProfile.PresetDefault;
    this.handle = wasm.exports.fmd_wasm_session_new_ex
      ? wasm.exports.fmd_wasm_session_new_ex(
          preset,
          security,
          encodeSessionFlags(opts, false)
        )
      : wasm.exports.fmd_wasm_session_new(
          preset,
          security,
          opts.highlight === false ? 0 : 1,
          opts.mathml ? 1 : 0
        );

    if (opts.directives?.length && wasm.exports.fmd_wasm_session_set_directives) {
      const [dPtr, dLen] = wasm.writeChunk(opts.directives.join(","));
      wasm.exports.fmd_wasm_session_set_directives(this.handle, dPtr, dLen);
    }
    if (
      opts.leadingWhitespaceIndent !== undefined &&
      wasm.exports.fmd_wasm_session_set_leading_whitespace_indent
    ) {
      wasm.exports.fmd_wasm_session_set_leading_whitespace_indent(
        this.handle,
        opts.leadingWhitespaceIndent >>> 0
      );
    }
  }

  /**
   * Return the UTF-8 byte offset where the current open top-level block began,
   * or `null` when no top-level block is currently open (Issue #8.3).
   */
  openBlockStart(): number | null {
    if (this.handle === 0 || !this.wasm.exports.fmd_wasm_session_open_block_start) {
      return null;
    }
    const off = this.wasm.exports.fmd_wasm_session_open_block_start(this.handle) >>> 0;
    return off === 0xffffffff ? null : off;
  }

  /** Push chunk bytes and return a zero-copy FMD1 linear-memory view (valid until next push/finish/free). */
  pushWire(chunk: string | Uint8Array): Uint8Array {
    if (this.handle === 0) throw new Error("WasmHtmlSession already freed");
    const [ptr, len] = this.wasm.writeChunk(chunk);
    const packed = this.wasm.exports.fmd_wasm_session_push(this.handle, ptr, len);
    return this.wasm.unpackSlice(packed);
  }

  push(chunk: string | Uint8Array): WirePatchOp[] {
    return decodeFmd1(this.pushWire(chunk));
  }

  finishWire(): Uint8Array {
    if (this.handle === 0) throw new Error("WasmHtmlSession already freed");
    const packed = this.wasm.exports.fmd_wasm_session_finish(this.handle);
    return this.wasm.unpackSlice(packed);
  }

  finish(): WirePatchOp[] {
    return decodeFmd1(this.finishWire());
  }

  free(): void {
    if (this.handle !== 0) {
      this.wasm.exports.fmd_wasm_session_free(this.handle);
      this.handle = 0;
    }
  }
}

let defaultWasmInstance: FastMdWasm | null = null;

/** Asynchronously initialize the default singleton `FastMdWasm` instance. */
export async function init(
  wasmSource: BufferSource | WebAssembly.Module
): Promise<FastMdWasm> {
  defaultWasmInstance = await FastMdWasm.instantiate(wasmSource);
  return defaultWasmInstance;
}

/** Synchronously initialize the default singleton `FastMdWasm` instance (Issue #6.1). */
export function initSync(
  wasmSource: BufferSource | WebAssembly.Module
): FastMdWasm {
  defaultWasmInstance = FastMdWasm.instantiateSync(wasmSource);
  return defaultWasmInstance;
}

function requireInstance(): FastMdWasm {
  if (!defaultWasmInstance) {
    throw new Error("fastmd WASM not initialized; call init() or initSync() first");
  }
  return defaultWasmInstance;
}

/** Synchronously render Markdown to HTML using the initialized singleton WASM instance. */
export function renderToHtml(markdown: string, opts: SessionOptions = {}): string {
  return requireInstance().renderHtml(markdown, opts);
}

/** Synchronously create a streaming `WasmHtmlSession` using the initialized singleton WASM instance. */
export function createHtmlSession(opts: SessionOptions = {}): WasmHtmlSession {
  return requireInstance().createSession(opts);
}
