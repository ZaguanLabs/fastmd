export {
  OpKind,
  PatchSlot,
  BlockKind,
  decodeFmd1,
  forEachFmd1Op,
  type WirePatchOp,
} from "../../wire/src/index.ts";

export interface NativeBinding {
  NativeHtmlSession: new (
    preset?: number,
    security?: number,
    highlight?: boolean,
    mathml?: boolean
  ) => {
    push(chunk: Uint8Array): Uint8Array;
    finish(): Uint8Array;
  };
  renderHtml(
    markdown: string,
    preset?: number,
    security?: number,
    highlight?: boolean,
    mathml?: boolean
  ): string;
  renderAnsi(markdown: string, width?: number): string;
}
