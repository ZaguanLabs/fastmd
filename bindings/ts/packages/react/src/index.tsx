/**
 * Zero-VDOM-diff React bindings for fastmd.
 *
 * Mounts a single container ref driven directly by `@fastmd/dom` and `WasmHtmlSession`,
 * bypassing React virtual-DOM reconciliation on every streamed LLM token and supporting
 * in-place finalization (streaming -> static with zero DOM teardown).
 */

import { useEffect, useRef, type RefObject } from "react";
import { FastMdDomApplier, type DomApplierOptions } from "../../dom/src/index.ts";
import type { FastMdWasm, SessionOptions, WasmHtmlSession } from "../../wasm/src/index.ts";

export interface UseFastMdStreamOptions extends SessionOptions, DomApplierOptions {}

export interface UseFastMdStreamResult {
  containerRef: RefObject<HTMLDivElement | null>;
  push(chunk: string | Uint8Array): void;
  finish(): void;
  reset(): void;
}

export function useFastMdStream(
  wasm: FastMdWasm | null,
  options?: UseFastMdStreamOptions
): UseFastMdStreamResult {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const applierRef = useRef<FastMdDomApplier | null>(null);
  const sessionRef = useRef<WasmHtmlSession | null>(null);

  useEffect(() => {
    if (!wasm || !containerRef.current) return;
    const applier = new FastMdDomApplier(containerRef.current, {
      onBeforeInsert: options?.onBeforeInsert,
    });
    const session = wasm.createSession(options);
    applierRef.current = applier;
    sessionRef.current = session;

    return () => {
      session.free();
      applier.clear();
      sessionRef.current = null;
      applierRef.current = null;
    };
  }, [
    wasm,
    options?.preset,
    options?.security,
    options?.highlight,
    options?.mathml,
    options?.softBreakAsBr,
    options?.headingIds,
    options?.blockExternalImages,
    options?.externalLinkRel,
  ]);

  return {
    containerRef,
    push(chunk) {
      if (!sessionRef.current || !applierRef.current) return;
      const frame = sessionRef.current.pushWire(chunk);
      if (frame.byteLength > 0) applierRef.current.applyWire(frame);
    },
    finish() {
      if (!sessionRef.current || !applierRef.current) return;
      const frame = sessionRef.current.finishWire();
      if (frame.byteLength > 0) applierRef.current.applyWire(frame);
      applierRef.current.finalizeInPlace();
    },
    reset() {
      if (!wasm || !containerRef.current) return;
      sessionRef.current?.free();
      applierRef.current?.clear();
      sessionRef.current = wasm.createSession(options);
    },
  };
}
