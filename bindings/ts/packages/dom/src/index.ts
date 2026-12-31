/**
 * Ultra-lean zero-dependency DOM patch applier for fastmd's 6-op FMD1 protocol.
 *
 * Applies AppendBlock, ReplaceBlock, AppendBlockContent (O(line) inside code blocks
 * and O(row) inside tables), ReplaceBlockTail, RemoveBlock, and SealBlock directly
 * to a DOM container with zero virtual-DOM diffing overhead.
 */

import {
  BlockKind,
  OpKind,
  PatchSlot,
  forEachFmd1Op,
} from "../../wire/src/index.ts";

/** Browser DOM patch applier backed by a BlockId -> Element map. */
export class FastMdDomApplier {
  private readonly container: HTMLElement;
  private readonly blocks = new Map<number, HTMLElement>();
  private readonly tails = new Map<number, HTMLElement>();
  private readonly tpl: HTMLTemplateElement;

  constructor(container: HTMLElement) {
    this.container = container;
    this.tpl = container.ownerDocument.createElement("template");
  }

  /** Apply an entire FMD1 binary frame directly from WASM linear memory or Uint8Array. */
  applyWire(frame: Uint8Array): number {
    return forEachFmd1Op(
      frame,
      (kind, slot, blockKind, provisional, blockId, html) => {
        this.applyOp(kind, slot, blockKind, provisional, blockId, html);
      }
    );
  }

  applyOp(
    kind: OpKind,
    slot: PatchSlot,
    _blockKind: BlockKind,
    provisional: boolean,
    blockId: number,
    html: string
  ): void {
    switch (kind) {
      case OpKind.AppendBlock: {
        const el = this.parseSingleElement(html);
        if (!el) return;
        this.blocks.set(blockId, el);
        this.container.appendChild(el);
        break;
      }
      case OpKind.ReplaceBlock: {
        const el = this.parseSingleElement(html);
        if (!el) return;
        const prev = this.blocks.get(blockId);
        if (prev && prev.parentNode === this.container) {
          this.container.replaceChild(el, prev);
        } else {
          this.container.appendChild(el);
        }
        this.blocks.set(blockId, el);
        this.tails.delete(blockId);
        break;
      }
      case OpKind.AppendBlockContent: {
        const el = this.blocks.get(blockId);
        if (!el) return;
        if (slot === PatchSlot.CodeBody) {
          const code = el.querySelector("code");
          if (!code) return;
          const tail = this.tails.get(blockId);
          if (tail && tail.parentNode === code) {
            tail.insertAdjacentHTML("beforebegin", html);
          } else {
            code.insertAdjacentHTML("beforeend", html);
          }
        } else if (slot === PatchSlot.TableBody) {
          let tbody = el.querySelector("tbody");
          if (!tbody) {
            tbody = this.container.ownerDocument.createElement("tbody");
            el.appendChild(tbody);
          }
          tbody.insertAdjacentHTML("beforeend", html);
        } else {
          el.insertAdjacentHTML("beforeend", html);
        }
        break;
      }
      case OpKind.ReplaceBlockTail: {
        const el = this.blocks.get(blockId);
        if (!el) return;
        const code = el.querySelector("code");
        if (!code) return;
        let tail = this.tails.get(blockId);
        if (!html) {
          if (tail) {
            tail.remove();
            this.tails.delete(blockId);
          }
          return;
        }
        if (!tail) {
          tail = this.container.ownerDocument.createElement("span");
          tail.setAttribute("data-fmd-tail", "true");
          code.appendChild(tail);
          this.tails.set(blockId, tail);
        }
        tail.innerHTML = html;
        break;
      }
      case OpKind.RemoveBlock: {
        const prev = this.blocks.get(blockId);
        if (prev) {
          prev.remove();
          this.blocks.delete(blockId);
        }
        this.tails.delete(blockId);
        break;
      }
      case OpKind.SealBlock: {
        const el = this.blocks.get(blockId);
        if (el && !provisional) {
          el.removeAttribute("data-fmd-provisional");
        }
        const tail = this.tails.get(blockId);
        if (tail && !tail.textContent) {
          tail.remove();
          this.tails.delete(blockId);
        }
        break;
      }
    }
  }

  clear(): void {
    this.container.textContent = "";
    this.blocks.clear();
    this.tails.clear();
  }

  private parseSingleElement(html: string): HTMLElement | null {
    this.tpl.innerHTML = html;
    return this.tpl.content.firstElementChild as HTMLElement | null;
  }
}

/**
 * Headless/SSR Virtual DOM applier for Node.js, Edge workers, and equivalence tests.
 */
export class VirtualDomApplier {
  private order: number[] = [];
  private blocks = new Map<
    number,
    { kind: BlockKind; html: string; codeTail: string; tableExtraRows: string; sealed: boolean }
  >();

  applyWire(frame: Uint8Array): number {
    return forEachFmd1Op(
      frame,
      (kind, slot, blockKind, _provisional, blockId, html) => {
        switch (kind) {
          case OpKind.AppendBlock:
          case OpKind.ReplaceBlock:
            if (!this.order.includes(blockId)) this.order.push(blockId);
            this.blocks.set(blockId, {
              kind: blockKind,
              html,
              codeTail: "",
              tableExtraRows: "",
              sealed: false,
            });
            break;
          case OpKind.AppendBlockContent: {
            const blk = this.blocks.get(blockId);
            if (!blk) break;
            if (slot === PatchSlot.CodeBody) {
              const suffix = "</code></pre>\n";
              const idx = blk.html.lastIndexOf(suffix);
              if (idx >= 0) {
                blk.html = blk.html.slice(0, idx) + html + suffix;
              }
            } else if (slot === PatchSlot.TableBody) {
              blk.tableExtraRows += html;
            } else {
              blk.html += html;
            }
            break;
          }
          case OpKind.ReplaceBlockTail: {
            const blk = this.blocks.get(blockId);
            if (blk) blk.codeTail = html;
            break;
          }
          case OpKind.RemoveBlock:
            this.order = this.order.filter((id) => id !== blockId);
            this.blocks.delete(blockId);
            break;
          case OpKind.SealBlock: {
            const blk = this.blocks.get(blockId);
            if (blk) blk.sealed = true;
            break;
          }
        }
      }
    );
  }

  materialize(): string {
    let out = "";
    for (const id of this.order) {
      const blk = this.blocks.get(id);
      if (!blk) continue;
      if (blk.kind === BlockKind.Table && blk.tableExtraRows.length > 0) {
        const tbodyEnd = "</tbody>\n</table>\n";
        const tblEnd = "</table>\n";
        if (blk.html.endsWith(tbodyEnd)) {
          out +=
            blk.html.slice(0, -tbodyEnd.length) +
            blk.tableExtraRows +
            tbodyEnd;
        } else if (blk.html.endsWith(tblEnd)) {
          out +=
            blk.html.slice(0, -tblEnd.length) +
            "<tbody>\n" +
            blk.tableExtraRows +
            tbodyEnd;
        } else {
          out += blk.html;
        }
      } else if (blk.kind === BlockKind.FencedCode && blk.codeTail.length > 0) {
        const suffix = "</code></pre>\n";
        if (blk.html.endsWith(suffix)) {
          out += blk.html.slice(0, -suffix.length) + blk.codeTail + suffix;
        } else {
          out += blk.html;
        }
      } else {
        out += blk.html;
      }
    }
    return out;
  }
}
