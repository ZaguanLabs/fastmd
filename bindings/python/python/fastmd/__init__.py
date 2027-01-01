"""fastmd Python bindings — streaming-first AI-era Markdown engine.

Uses the compiled PyO3 extension (`_fastmd_native`) when installed via maturin/wheel,
and automatically falls back to `libfastmd_ffi` via `ctypes` for zero-build local usage.
"""

from __future__ import annotations

import ctypes
import os
import sys
from enum import IntEnum
from pathlib import Path
from typing import AsyncIterable, AsyncIterator, Iterable, Iterator

from .wire import BlockKind, OpKind, PatchSlot, WirePatchOp, decode_fmd1, iter_fmd1_ops

__all__ = [
    "Preset",
    "SecurityProfile",
    "OpKind",
    "PatchSlot",
    "BlockKind",
    "WirePatchOp",
    "HtmlSession",
    "render_html",
    "render_ansi",
    "decode_fmd1",
    "iter_fmd1_ops",
]


class Preset(IntEnum):
    COMMONMARK = 0
    GFM = 1
    AI = 2


class SecurityProfile(IntEnum):
    STRICT_AI = 0
    STANDARD_SAFE = 1
    UNSAFE_RAW = 2
    PRESET_DEFAULT = 255


try:
    from . import _fastmd_native as _native  # type: ignore[attr-defined]
except ImportError:
    _native = None


class _FmdSlice(ctypes.Structure):
    _fields_ = [("ptr", ctypes.c_void_p), ("len", ctypes.c_size_t)]


class _FmdOwnedBuffer(ctypes.Structure):
    _fields_ = [
        ("ptr", ctypes.c_void_p),
        ("len", ctypes.c_size_t),
        ("cap", ctypes.c_size_t),
    ]


_LIB: ctypes.CDLL | None = None


def _load_ffi() -> ctypes.CDLL:
    global _LIB
    if _LIB is not None:
        return _LIB

    lib_name = (
        "libfastmd_ffi.dylib"
        if sys.platform == "darwin"
        else "fastmd_ffi.dll"
        if sys.platform == "win32"
        else "libfastmd_ffi.so"
    )
    candidates: list[Path] = []
    if env := os.environ.get("FASTMD_LIB"):
        candidates.append(Path(env))
    here = Path(__file__).resolve()
    repo_root = here.parents[4] if len(here.parents) > 4 else Path.cwd()
    candidates.extend(
        [
            repo_root / "target" / "release" / lib_name,
            repo_root / "target" / "debug" / lib_name,
            Path(lib_name),
        ]
    )

    last_err: Exception | None = None
    for cand in candidates:
        try:
            lib = ctypes.CDLL(str(cand))
            lib.fmd_html_session_new.argtypes = [ctypes.c_uint8, ctypes.c_uint8, ctypes.c_uint8]
            lib.fmd_html_session_new.restype = ctypes.c_void_p

            lib.fmd_html_session_new_ex.argtypes = [ctypes.c_uint8, ctypes.c_uint8, ctypes.c_uint32]
            lib.fmd_html_session_new_ex.restype = ctypes.c_void_p

            lib.fmd_html_session_push.argtypes = [
                ctypes.c_void_p,
                ctypes.c_char_p,
                ctypes.c_size_t,
            ]
            lib.fmd_html_session_push.restype = _FmdSlice

            lib.fmd_html_session_finish.argtypes = [ctypes.c_void_p]
            lib.fmd_html_session_finish.restype = _FmdSlice

            lib.fmd_html_session_free.argtypes = [ctypes.c_void_p]
            lib.fmd_html_session_free.restype = None

            lib.fmd_render_html.argtypes = [
                ctypes.c_char_p,
                ctypes.c_size_t,
                ctypes.c_uint8,
                ctypes.c_uint8,
            ]
            lib.fmd_render_html.restype = _FmdOwnedBuffer

            lib.fmd_render_html_ex.argtypes = [
                ctypes.c_char_p,
                ctypes.c_size_t,
                ctypes.c_uint8,
                ctypes.c_uint8,
                ctypes.c_uint32,
            ]
            lib.fmd_render_html_ex.restype = _FmdOwnedBuffer

            lib.fmd_render_ansi.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint32]
            lib.fmd_render_ansi.restype = _FmdOwnedBuffer

            lib.fmd_buffer_free.argtypes = [_FmdOwnedBuffer]
            lib.fmd_buffer_free.restype = None

            _LIB = lib
            return lib
        except OSError as exc:
            last_err = exc
    raise RuntimeError(f"Could not load {lib_name}; build fastmd-ffi or set FASTMD_LIB") from last_err


def _encode_flags(
    highlight: bool = True,
    mathml: bool = False,
    soft_break_as_br: bool = False,
    heading_ids: bool = False,
    block_external_images: bool = False,
    external_link_rel: bool = False,
    emit_block_ids: bool = True,
) -> int:
    flags = 0
    if highlight:
        flags |= 1 << 0
    if mathml:
        flags |= 1 << 1
    if soft_break_as_br:
        flags |= 1 << 2
    if heading_ids:
        flags |= 1 << 3
    if block_external_images:
        flags |= 1 << 4
    if external_link_rel:
        flags |= 1 << 5
    if not emit_block_ids:
        flags |= 1 << 6
    return flags


class HtmlSession:
    """Incremental streaming Markdown -> HTML patch session with sync and async iterators."""

    def __init__(
        self,
        preset: Preset = Preset.AI,
        security: SecurityProfile = SecurityProfile.PRESET_DEFAULT,
        highlight: bool = True,
        mathml: bool = False,
        soft_break_as_br: bool = False,
        heading_ids: bool = False,
        block_external_images: bool = False,
        external_link_rel: bool = False,
    ) -> None:
        self._native_sess = None
        self._ffi_lib = None
        self._ffi_handle = None

        if _native is not None:
            self._native_sess = _native.NativeHtmlSession(
                int(preset), int(security), highlight, mathml
            )
        else:
            self._ffi_lib = _load_ffi()
            flags = _encode_flags(
                highlight=highlight,
                mathml=mathml,
                soft_break_as_br=soft_break_as_br,
                heading_ids=heading_ids,
                block_external_images=block_external_images,
                external_link_rel=external_link_rel,
            )
            self._ffi_handle = self._ffi_lib.fmd_html_session_new_ex(
                int(preset), int(security), flags
            )

    def push_wire(self, chunk: str | bytes) -> bytes:
        data = chunk.encode("utf-8") if isinstance(chunk, str) else chunk
        if self._native_sess is not None:
            return self._native_sess.push(data)
        if not self._ffi_handle:
            raise RuntimeError("HtmlSession already closed")
        sl = self._ffi_lib.fmd_html_session_push(self._ffi_handle, data, len(data))
        return ctypes.string_at(sl.ptr, sl.len) if sl.ptr and sl.len else b""

    def push(self, chunk: str | bytes) -> list[WirePatchOp]:
        frame = self.push_wire(chunk)
        return decode_fmd1(frame) if frame else []

    def finish_wire(self) -> bytes:
        if self._native_sess is not None:
            return self._native_sess.finish()
        if not self._ffi_handle:
            raise RuntimeError("HtmlSession already closed")
        sl = self._ffi_lib.fmd_html_session_finish(self._ffi_handle)
        return ctypes.string_at(sl.ptr, sl.len) if sl.ptr and sl.len else b""

    def finish(self) -> list[WirePatchOp]:
        frame = self.finish_wire()
        return decode_fmd1(frame) if frame else []

    def stream(self, chunks: Iterable[str | bytes]) -> Iterator[list[WirePatchOp]]:
        for ch in chunks:
            ops = self.push(ch)
            if ops:
                yield ops
        final = self.finish()
        if final:
            yield final

    async def astream(
        self, chunks: AsyncIterable[str | bytes]
    ) -> AsyncIterator[list[WirePatchOp]]:
        async for ch in chunks:
            ops = self.push(ch)
            if ops:
                yield ops
        final = self.finish()
        if final:
            yield final

    def close(self) -> None:
        if self._ffi_handle and self._ffi_lib is not None:
            self._ffi_lib.fmd_html_session_free(self._ffi_handle)
            self._ffi_handle = None

    def __enter__(self) -> HtmlSession:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()

    def __del__(self) -> None:
        self.close()


def render_html(
    markdown: str,
    preset: Preset = Preset.AI,
    security: SecurityProfile = SecurityProfile.PRESET_DEFAULT,
    highlight: bool = True,
    mathml: bool = False,
    soft_break_as_br: bool = False,
    heading_ids: bool = False,
    block_external_images: bool = False,
    external_link_rel: bool = False,
) -> str:
    if _native is not None:
        return _native.render_html(markdown, int(preset), int(security), highlight, mathml)
    lib = _load_ffi()
    raw = markdown.encode("utf-8")
    flags = _encode_flags(
        highlight=highlight,
        mathml=mathml,
        soft_break_as_br=soft_break_as_br,
        heading_ids=heading_ids,
        block_external_images=block_external_images,
        external_link_rel=external_link_rel,
        emit_block_ids=False,
    )
    buf = lib.fmd_render_html_ex(raw, len(raw), int(preset), int(security), flags)
    try:
        return ctypes.string_at(buf.ptr, buf.len).decode("utf-8") if buf.ptr and buf.len else ""
    finally:
        lib.fmd_buffer_free(buf)


def render_ansi(markdown: str, width: int = 90) -> str:
    if _native is not None:
        return _native.render_ansi(markdown, width)
    lib = _load_ffi()
    raw = markdown.encode("utf-8")
    buf = lib.fmd_render_ansi(raw, len(raw), width)
    try:
        return ctypes.string_at(buf.ptr, buf.len).decode("utf-8") if buf.ptr and buf.len else ""
    finally:
        lib.fmd_buffer_free(buf)
