/*
 * fastmd C ABI Header (ABI v1)
 * Streaming-first, CommonMark 0.31.2 + GFM compliant, AI-era Markdown engine.
 * MIT License — Copyright (c) 2026 ZaguanAI
 */

#ifndef FASTMD_H
#define FASTMD_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define FASTMD_ABI_VERSION 1u

/* Presets */
#define FMD_PRESET_COMMONMARK 0u
#define FMD_PRESET_GFM        1u
#define FMD_PRESET_AI         2u

/* Security Profiles */
#define FMD_SECURITY_STRICT_AI      0u
#define FMD_SECURITY_STANDARD_SAFE  1u
#define FMD_SECURITY_UNSAFE_RAW     2u
#define FMD_SECURITY_PRESET_DEFAULT 255u

/* Extended Option Bitflags (for *_ex functions) */
#define FMD_FLAG_HIGHLIGHT             (1u << 0)
#define FMD_FLAG_MATHML                (1u << 1)
#define FMD_FLAG_SOFT_BREAK_BR         (1u << 2)
#define FMD_FLAG_HEADING_IDS           (1u << 3)
#define FMD_FLAG_BLOCK_EXTERNAL_IMAGES (1u << 4)
#define FMD_FLAG_EXTERNAL_LINK_REL     (1u << 5)
#define FMD_FLAG_NO_BLOCK_IDS          (1u << 6)
#define FMD_FLAG_GFM_FOOTNOTES         (1u << 7)
#define FMD_FLAG_MATH_FENCES           (1u << 8)
#define FMD_FLAG_MATHML_ARIA_LABEL     (1u << 9)
#define FMD_FLAG_REQUIRE_CLOSED_MATH   (1u << 10)
#define FMD_FLAG_SOURCE_POSITIONS      (1u << 11)
#define FMD_FLAG_CJK_FRIENDLY          (1u << 12)
#define FMD_FLAG_NO_SINGLE_TILDE       (1u << 13)
#define FMD_FLAG_WINDOWS_PATHS         (1u << 14)
#define FMD_FLAG_AUTOLINK_BOUNDARIES   (1u << 15)
#define FMD_FLAG_LEADING_WHITESPACE    (1u << 16)
#define FMD_FLAG_CODE_META             (1u << 17)
#define FMD_FLAG_ESCAPE_HTML           (1u << 18)
#define FMD_FLAG_SKIP_HTML             (1u << 19)
#define FMD_FLAG_TEX_DELIMS            (1u << 20)
#define FMD_FLAG_DISABLE_GFM_TAGFILTER (1u << 21)

/* FMD1 Wire Op Kinds */
#define FMD_OP_APPEND_BLOCK         0u
#define FMD_OP_REPLACE_BLOCK        1u
#define FMD_OP_APPEND_BLOCK_CONTENT 2u
#define FMD_OP_REPLACE_BLOCK_TAIL   3u
#define FMD_OP_REMOVE_BLOCK         4u
#define FMD_OP_SEAL_BLOCK           5u

/* FMD1 Patch Slots */
#define FMD_SLOT_NONE          0u
#define FMD_SLOT_CODE_BODY     1u
#define FMD_SLOT_TABLE_BODY    2u
#define FMD_SLOT_LIST_ITEMS    3u
#define FMD_SLOT_SEMANTIC_BODY 4u

/* FMD1 Wire Header (16 bytes, little-endian) */
typedef struct FmdWireHeader {
    uint8_t  magic[4];       /* "FMD1" */
    uint16_t version;        /* 1 */
    uint16_t flags;
    uint32_t op_count;
    uint32_t payload_offset;
} FmdWireHeader;

/* FMD1 Wire Patch Op (24 bytes, little-endian) */
typedef struct FmdWireOp {
    uint8_t  op_kind;
    uint8_t  slot;
    uint8_t  block_kind;
    uint8_t  op_flags;       /* bit 0: provisional */
    uint32_t block_id;
    uint32_t payload_offset;
    uint32_t payload_len;
    uint64_t meta;
} FmdWireOp;

/* Opaque incremental HTML streaming session handle. */
typedef struct FmdHtmlSession FmdHtmlSession;

/* Borrowed read-only byte slice pointing into session's internal scratch buffer
 * (valid until the next push/finish/free call on the same session). */
typedef struct FmdSlice {
    const uint8_t *ptr;
    size_t         len;
} FmdSlice;

/* Owned byte buffer returned by one-shot render functions (free with fmd_buffer_free). */
typedef struct FmdOwnedBuffer {
    uint8_t *ptr;
    size_t   len;
    size_t   cap;
} FmdOwnedBuffer;

/* Return the compiled ABI version (FASTMD_ABI_VERSION). */
uint32_t fmd_abi_version(void);

/* Create a new incremental HTML streaming session. */
FmdHtmlSession *fmd_html_session_new(uint8_t preset, uint8_t security, uint8_t highlight);

/* Create a new incremental HTML streaming session with full FMD_FLAG_* bitflags. */
FmdHtmlSession *fmd_html_session_new_ex(uint8_t preset, uint8_t security, uint32_t flags);

/* Push UTF-8 chunk bytes into the session; returns borrowed FMD1 binary wire slice. */
FmdSlice fmd_html_session_push(FmdHtmlSession *sess, const uint8_t *ptr, size_t len);

/* Finalize the session; returns final borrowed FMD1 binary wire slice. */
FmdSlice fmd_html_session_finish(FmdHtmlSession *sess);

/* Return UTF-8 byte offset where current open top-level block began, or UINT32_MAX if none. */
uint32_t fmd_html_session_open_block_start(FmdHtmlSession *sess);

/* Configure comma-separated allowlisted directive names on an open session. */
void fmd_html_session_set_directives(FmdHtmlSession *sess, const uint8_t *ptr, size_t len);

/* Configure baseline leading_whitespace_indent on an open session. */
void fmd_html_session_set_leading_whitespace_indent(FmdHtmlSession *sess, uint32_t indent);

/* Free a session created by fmd_html_session_new*. */
void fmd_html_session_free(FmdHtmlSession *sess);

/* One-shot Markdown -> HTML rendering (free result with fmd_buffer_free). */
FmdOwnedBuffer fmd_render_html(const uint8_t *ptr, size_t len, uint8_t preset, uint8_t security);

/* One-shot Markdown -> HTML rendering with full FMD_FLAG_* bitflags. */
FmdOwnedBuffer fmd_render_html_ex(const uint8_t *ptr, size_t len, uint8_t preset, uint8_t security, uint32_t flags);

/* One-shot Markdown -> ANSI terminal rendering (free result with fmd_buffer_free). */
FmdOwnedBuffer fmd_render_ansi(const uint8_t *ptr, size_t len, uint32_t width);

/* Free an owned buffer returned by fmd_render_html or fmd_render_ansi. */
void fmd_buffer_free(FmdOwnedBuffer buf);

#ifdef __cplusplus
}
#endif

#endif /* FASTMD_H */
