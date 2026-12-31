import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { decodeFmd1, OpKind, PatchSlot } from "../packages/wire/src/index.ts";
import { VirtualDomApplier } from "../packages/dom/src/index.ts";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const fastmdBin = path.resolve(__dirname, "../../../target/release/fastmd");

function runStreamWire(markdown: string, chunkSize: number, extraArgs: string[] = []): Uint8Array[] {
  const res = spawnSync(
    fastmdBin,
    ["stream-wire", "--chunk-size", String(chunkSize), ...extraArgs],
    { input: markdown, maxBuffer: 16 * 1024 * 1024 }
  );
  assert.equal(res.status, 0, `fastmd stream-wire failed: ${res.stderr?.toString()}`);
  const buf = new Uint8Array(res.stdout);
  const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  const frames: Uint8Array[] = [];
  let off = 0;
  while (off + 4 <= buf.byteLength) {
    const len = view.getUint32(off, true);
    off += 4;
    frames.push(buf.subarray(off, off + len));
    off += len;
  }
  return frames;
}

test("FMD1 wire decoding + VirtualDomApplier matches static HTML across 6 patch ops", () => {
  const md = [
    "# Streaming *TS* Demo",
    "",
    "Here is **bold**, `code`, and math $x^2 + \\alpha$ with a late [ref].",
    "",
    "```rust",
    "fn main() {",
    '    println!("hello from FMD1");',
    "}",
    "```",
    "",
    "| Col A | Col B |",
    "| :--- | ---: |",
    "| 1 | 2 |",
    "| 3 | 4 |",
    "",
    "[ref]: https://fastmd.dev",
    "",
  ].join("\n");

  const frames = runStreamWire(md, 7, ["--no-ids"]);
  assert.ok(frames.length > 5, "expected multiple streaming FMD1 frames");

  const dom = new VirtualDomApplier();
  let sawAppendBlock = false;
  let sawCodeAppend = false;
  let sawTableAppend = false;
  let sawSeal = false;
  let sawReplace = false;

  for (const frame of frames) {
    const ops = decodeFmd1(frame);
    for (const op of ops) {
      if (op.kind === OpKind.AppendBlock) sawAppendBlock = true;
      if (op.kind === OpKind.ReplaceBlock) sawReplace = true;
      if (op.kind === OpKind.AppendBlockContent && op.slot === PatchSlot.CodeBody) {
        sawCodeAppend = true;
      }
      if (op.kind === OpKind.AppendBlockContent && op.slot === PatchSlot.TableBody) {
        sawTableAppend = true;
      }
      if (op.kind === OpKind.SealBlock) sawSeal = true;
    }
    dom.applyWire(frame);
  }

  assert.ok(sawAppendBlock, "expected AppendBlock");
  assert.ok(sawReplace, "expected ReplaceBlock (live update + late [ref] back-patch)");
  assert.ok(sawCodeAppend, "expected O(line) AppendBlockContent on CodeBody");
  assert.ok(sawTableAppend, "expected O(row) AppendBlockContent on TableBody");
  assert.ok(sawSeal, "expected SealBlock");

  const html = dom.materialize();
  assert.ok(html.includes("<h1>Streaming <em>TS</em> Demo</h1>"));
  assert.ok(html.includes('<a href="https://fastmd.dev">ref</a>'), `late ref missing: ${html}`);
  assert.ok(html.includes('<span class="fmd-kw">fn</span>'), `syntax highlight missing: ${html}`);
  assert.ok(html.includes('<td align="right">4</td>'), `table row missing: ${html}`);
});

test("FMD1 wire streaming matches static CommonMark output byte-for-byte", () => {
  const md = "Foo *bar* [baz][1]\n\n[1]: /url \"title\"\n\n- a\n- b\n";
  const staticRes = spawnSync(fastmdBin, ["render", "--html", "--preset", "cm", "--no-highlight"], {
    input: md,
  });
  assert.equal(staticRes.status, 0);
  const expected = staticRes.stdout.toString("utf-8");

  for (const chunkSize of [1, 3, 7]) {
    const frames = runStreamWire(md, chunkSize, ["--preset", "cm", "--no-ids"]);
    const dom = new VirtualDomApplier();
    for (const f of frames) dom.applyWire(f);
    assert.equal(dom.materialize(), expected, `mismatch at chunkSize=${chunkSize}`);
  }
});
