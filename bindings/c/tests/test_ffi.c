#include <assert.h>
#include <stdio.h>
#include <string.h>

#include "fastmd.h"

static int slice_contains(const uint8_t *buf, size_t len, const char *needle) {
    size_t nlen = strlen(needle);
    if (nlen == 0 || len < nlen) {
        return 0;
    }
    for (size_t i = 0; i + nlen <= len; i++) {
        if (memcmp(buf + i, needle, nlen) == 0) {
            return 1;
        }
    }
    return 0;
}

static void verify_fmd1_frame(FmdSlice sl, uint32_t *total_ops, int *saw_hl) {
    assert(sl.ptr != NULL);
    assert(sl.len >= sizeof(FmdWireHeader));

    FmdWireHeader hdr;
    memcpy(&hdr, sl.ptr, sizeof(hdr));
    assert(memcmp(hdr.magic, "FMD1", 4) == 0);
    assert(hdr.version == 1);
    assert(hdr.payload_offset <= sl.len);

    *total_ops += hdr.op_count;
    for (uint32_t i = 0; i < hdr.op_count; i++) {
        FmdWireOp op;
        memcpy(&op, sl.ptr + sizeof(FmdWireHeader) + (size_t)i * sizeof(FmdWireOp), sizeof(op));
        assert((size_t)hdr.payload_offset + (size_t)op.payload_offset + (size_t)op.payload_len <= sl.len);
        const uint8_t *html = sl.ptr + hdr.payload_offset + op.payload_offset;
        if (slice_contains(html, op.payload_len, "fmd-cf")
            || slice_contains(html, op.payload_len, "fmd-ty")
            || slice_contains(html, op.payload_len, "fmd-kw")) {
            *saw_hl = 1;
        }
    }
}

int main(void) {
    assert(fmd_abi_version() == FASTMD_ABI_VERSION);

    /* 1. Static HTML render with StrictAi security + extended flags */
    const char *doc = "# Hello **C11**\n\nLine 1\nLine 2\n\n<script>bad()</script>\n![leak](https://evil.test/x.png)\n";
    uint32_t ex_flags = FMD_FLAG_HIGHLIGHT | FMD_FLAG_SOFT_BREAK_BR | FMD_FLAG_HEADING_IDS | FMD_FLAG_BLOCK_EXTERNAL_IMAGES;
    FmdOwnedBuffer html = fmd_render_html_ex(
        (const uint8_t *)doc, strlen(doc), FMD_PRESET_AI, FMD_SECURITY_STRICT_AI, ex_flags
    );
    assert(html.ptr != NULL && html.len > 0);
    assert(slice_contains(html.ptr, html.len, "<h1 id=\"hello-c11\">Hello <strong>C11</strong></h1>"));
    assert(slice_contains(html.ptr, html.len, "Line 1<br />\nLine 2"));
    assert(!slice_contains(html.ptr, html.len, "evil.test"));
    assert(!slice_contains(html.ptr, html.len, "<script>"));
    fmd_buffer_free(html);

    /* 2. Static ANSI render */
    const char *tbl = "| Lang | Speed |\n|---|---|\n| C | Fast |\n";
    FmdOwnedBuffer ansi = fmd_render_ansi((const uint8_t *)tbl, strlen(tbl), 60);
    assert(ansi.ptr != NULL && ansi.len > 0);
    fmd_buffer_free(ansi);

    /* 3. Incremental FMD1 streaming session */
    FmdHtmlSession *sess = fmd_html_session_new(
        FMD_PRESET_AI, FMD_SECURITY_STRICT_AI, 1
    );
    assert(sess != NULL);

    const char *stream_doc =
        "## C Streaming\n\n"
        "```c\n"
        "int main(void) {\n"
        "    return 0;\n"
        "}\n"
        "```\n";
    size_t n = strlen(stream_doc);
    uint32_t total_ops = 0;
    int saw_kw = 0;

    for (size_t off = 0; off < n; off += 11) {
        size_t chunk_len = (off + 11 <= n) ? 11 : (n - off);
        FmdSlice sl = fmd_html_session_push(sess, (const uint8_t *)(stream_doc + off), chunk_len);
        verify_fmd1_frame(sl, &total_ops, &saw_kw);
    }
    FmdSlice fin = fmd_html_session_finish(sess);
    verify_fmd1_frame(fin, &total_ops, &saw_kw);
    fmd_html_session_free(sess);

    assert(total_ops >= 4);
    assert(saw_kw == 1);

    printf("C11 FFI test PASSED (abi=v%u, streamed_ops=%u, highlighted=true)\n",
           fmd_abi_version(), total_ops);
    return 0;
}
