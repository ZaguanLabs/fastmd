# `fastmd`

**The fastest, streaming-first, AI-era Markdown engine — written from scratch in Rust with zero external runtime dependencies and native bindings across Rust, TypeScript/JS, Python, C, PHP, and Go.**

[![Spec](https://img.shields.io/badge/CommonMark%200.31.2-652%2F652%20(100%25)-brightgreen)](#conformance)
[![GFM](https://img.shields.io/badge/GFM%200.29-24%2F24%20(100%25)-brightgreen)](#conformance)
[![Streaming](https://img.shields.io/badge/Streaming%20Equivalence-2704%2F2704%20(100%25)-brightgreen)](#conformance)
[![License](https://img.shields.io/badge/License-MIT-blue)](LICENSE)

---

## Why `fastmd`?

Traditional Markdown parsers (`pulldown-cmark`, `comrak`, `marked`, `markdown-it`, `goldmark`) assume a static document. Streaming LLM tokens at 50–200 chunks/sec turns naive UIs into **$O(N^2)$** re-parsing, re-highlighting, and full DOM/TUI redraws.

`fastmd` solves this from first principles:
- **True incremental streaming ($O(\Delta)$ per chunk, $O(N)$ total):** Sealed blocks above the fold take **0 CPU cycles**; open code blocks stream line-by-line ($O(\text{line})$) and open tables stream row-by-row ($O(\text{row})$).
- **100% CommonMark 0.31.2 + GFM 0.29 conformance:** Including `StreamingPolicy::StrictEventual` reverse-dependency back-patching so `stream(any_byte_split(doc)) == parse_static(doc)` bit-for-bit.
- **Zero-flicker `ProvisionalMode::SmartHeal`:** Speculatively closes open `**bold`, `` `code ``, `$math`, fences, and hides partial link/image URLs mid-stream (`[Docs](https://exa`) without flickering raw delimiters or requesting truncated image URLs.
- **AI-Era Extensions & Security:** Currency-safe `$`/`$$` and `\(`/`\[` math (+ optional `TeX → MathML` & `TeX → Unicode`), GitHub Alerts, footnotes, `<thinking>`/`<artifact>` semantic XML blocks (preserved safely under `StrictAi` while raw `<script>`/`javascript:` is neutralized), fence metadata/Mermaid hooks, inline citations, and anti-exfiltration `ImagePolicy` (`BlockExternal`, `Allowlist`, `Proxy`).
- **Built-in 505 MB/s line-stateful highlighter (`fastmd-highlight`):** Zero-alloc `u64` `HighlightState` across 28 languages + generic fallback.
- **Dual-mode Terminal/TUI engine (`fastmd-term`):** Block-cached `StyledLine` diffs (`TermDocument`) + delta-encoded SGR ANSI (`TrueColor`/`256`/`16`/`Mono`, box-drawing tables, OSC-8 links).
- **Zero-copy `FMD1` binary wire protocol (`fastmd-wire`):** One flat buffer across FFI/WASM per chunk — no JSON or per-node GC churn.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the complete specification.

---

## Benchmarks (`cargo run --release -p fastmd-cli -- bench`)

Measured on AMD Ryzen 7 5800H (single core):

| Workload | Result |
| :--- | :--- |
| **Streaming HTML + Highlight + `FMD1` Wire** (49 KB LLM stream, 3,165 × 16B chunks) | **`11.53 ms` total** \| **p50 `2.30 µs`** \| **p95 `3.42 µs`** \| **p99 `4.75 µs`** (**45–55× faster** than naive $O(N^2)$ re-parse) |
| **Incremental TUI Streaming (`fastmd-term`)** (49 KB, 1,720 styled rows) | **`26.41 ms` total** \| **p50 `4.82 µs`** \| **p99 `19.98 µs`** |
| **Line-stateful Syntax Highlighting (`fastmd-highlight`, Rust)** | **`505.11 MB/s`** (**`0.27 µs/line`**) |
| **Static Batch Parse + HTML (GFM, dense 1 MB corpus)** | **`150.30 MB/s`** |
| **Go CGO Streaming (`BenchmarkStreamingGo`, 22-line highlighted code block)** | **`20.19 µs/doc`** (**`~0.88 µs/chunk`** incl. CGO + highlight + `FMD1` decode) |

---

## Repository Layout

```text
crates/
├── fastmd-core       # no_std+alloc: SIMD scanners, incremental engine, AI extensions, SecurityProfile
├── fastmd-highlight  # no_std+alloc: 505 MB/s line-stateful lexer (28 langs + generic + trait)
├── fastmd-html       # no_std+alloc: Zero-clone SIMD-escaped HTML + 6-op Streaming Patch Protocol
├── fastmd-math       # no_std+alloc: Lightweight TeX -> MathML Core & TeX -> Unicode
├── fastmd-term       # Dual-mode incremental TUI styled-line buffer + streaming ANSI renderer
├── fastmd-wire       # no_std+alloc: Zero-copy FMD1 little-endian binary wire protocol
├── fastmd-wasm       # Lean extern "C" WASM core (slim & full builds over linear memory)
├── fastmd-ffi        # Opaque-handle C ABI (cdylib + staticlib)
└── fastmd-cli        # Reference CLI (`fastmd render`, `fastmd stream-wire`, `fastmd bench`)

bindings/
├── ts/               # @fastmd/wire, @fastmd/dom (<2KB), @fastmd/wasm, @fastmd/react, @fastmd/native (NAPI-RS)
├── python/           # PyO3/maturin ABI3 crate + fastmd package (sync/async iterators + FFI fallback)
├── c/                # fastmd.h (C99/C++11), fastmd.pc.in, native C11 test suite
├── php/              # ext-php-rs native Zend extension + zaguan/fastmd Composer package (FFI fallback)
└── go/               # CGO native binding + CGO_ENABLED=0 pure-Go WASM/wazero fallback
```

---

## Quick Verification Across All Languages

```bash
# 1. Rust conformance (652 CommonMark + 24 GFM + 2,704 streaming equivalence + AI/security + unit tests)
cargo test --workspace

# 2. Verify no_std builds
cargo check -p fastmd-core --no-default-features
cargo check -p fastmd-highlight --no-default-features
cargo check -p fastmd-html --no-default-features
cargo check -p fastmd-math --no-default-features
cargo check -p fastmd-wire --no-default-features
cargo check -p fastmd-wasm --no-default-features

# 3. Release build + benchmarks
cargo build --release -p fastmd-cli -p fastmd-ffi
./target/release/fastmd bench

# 4. TypeScript / Node.js E2E tests
node --test bindings/ts/test/e2e.test.ts

# 5. Python 3 tests
PYTHONPATH=bindings/python/python python3 -m unittest discover -v -s bindings/python/tests

# 6. C11 FFI test
gcc -Wall -Wextra -Werror -std=c11 -Ibindings/c/include bindings/c/tests/test_ffi.c \
  -Ltarget/release -Wl,-rpath,"$(pwd)/target/release" -lfastmd_ffi -o /tmp/test_ffi && /tmp/test_ffi

# 7. Go CGO tests + pure-Go (CGO_ENABLED=0) build check
(cd bindings/go && go test -v -bench=. && CGO_ENABLED=0 go build ./...)
```

## License

MIT — Copyright (c) 2026 ZaguanAI
