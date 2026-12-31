"""Zero-copy FMD1 binary patch protocol decoder for Python."""

from __future__ import annotations

import struct
from dataclasses import dataclass
from enum import IntEnum
from typing import Iterator

WIRE_MAGIC = b"FMD1"
WIRE_VERSION = 1
HEADER_SIZE = 16
OP_SIZE = 24

_HEADER_STRUCT = struct.Struct("<4sHHII")
_OP_STRUCT = struct.Struct("<BBBBIIIQ")


class OpKind(IntEnum):
    APPEND_BLOCK = 0
    REPLACE_BLOCK = 1
    APPEND_BLOCK_CONTENT = 2
    REPLACE_BLOCK_TAIL = 3
    REMOVE_BLOCK = 4
    SEAL_BLOCK = 5


class PatchSlot(IntEnum):
    NONE = 0
    CODE_BODY = 1
    TABLE_BODY = 2
    LIST_ITEMS = 3
    SEMANTIC_BODY = 4


class BlockKind(IntEnum):
    PARAGRAPH = 0
    HEADING = 1
    THEMATIC_BREAK = 2
    FENCED_CODE = 3
    INDENTED_CODE = 4
    HTML_BLOCK = 5
    BLOCK_QUOTE = 6
    LIST = 7
    LIST_ITEM = 8
    TABLE = 9
    MATH_BLOCK = 10
    ALERT = 11
    SEMANTIC_BLOCK = 12
    FOOTNOTE_DEF = 13
    LINK_REF_DEF = 14


@dataclass(slots=True, frozen=True)
class WirePatchOp:
    kind: OpKind
    slot: PatchSlot
    block_kind: BlockKind
    provisional: bool
    block_id: int
    html: str


def iter_fmd1_ops(buf: bytes | bytearray | memoryview) -> Iterator[WirePatchOp]:
    """Iterate decoded FMD1 patch ops directly over a memoryview without copying the slab."""
    mv = memoryview(buf)
    if len(mv) < HEADER_SIZE:
        return
    magic, version, _flags, op_count, payload_offset = _HEADER_STRUCT.unpack_from(mv, 0)
    if magic != WIRE_MAGIC:
        raise ValueError(f"Invalid FMD1 wire magic: {magic!r}")
    if version != WIRE_VERSION:
        raise ValueError(f"Unsupported FMD1 wire version: {version}")

    for i in range(op_count):
        off = HEADER_SIZE + i * OP_SIZE
        op_kind, slot, block_kind, op_flags, block_id, p_off, p_len, _meta = (
            _OP_STRUCT.unpack_from(mv, off)
        )
        if p_len == 0:
            html = ""
        else:
            start = payload_offset + p_off
            html = bytes(mv[start : start + p_len]).decode("utf-8")
        yield WirePatchOp(
            kind=OpKind(op_kind),
            slot=PatchSlot(slot),
            block_kind=BlockKind(block_kind),
            provisional=bool(op_flags & 1),
            block_id=block_id,
            html=html,
        )


def decode_fmd1(buf: bytes | bytearray | memoryview) -> list[WirePatchOp]:
    return list(iter_fmd1_ops(buf))
