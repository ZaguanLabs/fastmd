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
  fmd_wasm_session_push(sess: number, ptr: number, len: number): bigint;
  fmd_wasm_session_finish(sess: number): bigint;
  fmd_wasm_session_free(sess: number): void;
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
  return flags >>> 0;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8");

export class FastMdWasm {
  readonly exports: FastMdWasmExports;
  private scratchPtr = 0;
  private scratchCap = 0;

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
    const [inPtr, inLen] = this.writeChunk(markdown);
    const preset = opts.preset ?? Preset.Ai;
    const security = opts.security ?? SecurityProfile.PresetDefault;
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
