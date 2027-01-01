//go:build cgo

package fastmd

/*
#cgo CFLAGS: -I${SRCDIR}/../c/include
#cgo LDFLAGS: -L${SRCDIR}/../../target/release -lfastmd_ffi -Wl,-rpath,${SRCDIR}/../../target/release
#include "fastmd.h"
*/
import "C"
import (
	"errors"
	"unsafe"
)

// ABIVersion returns the linked libfastmd_ffi ABI version.
func ABIVersion() uint32 {
	return uint32(C.fmd_abi_version())
}

// HtmlSession is a stateful incremental streaming Markdown -> HTML patch session
// backed by native Rust via a single batched CGO call per chunk.
type HtmlSession struct {
	ptr *C.FmdHtmlSession
}

// NewHtmlSession creates a new streaming session. Always call Close() when done.
func NewHtmlSession(preset Preset, security SecurityProfile, highlight bool) *HtmlSession {
	var flags Flags
	if highlight {
		flags |= FlagHighlight
	}
	return NewHtmlSessionEx(preset, security, flags)
}

// NewHtmlSessionEx creates a streaming session with full Flag* bitflags.
func NewHtmlSessionEx(preset Preset, security SecurityProfile, flags Flags) *HtmlSession {
	p := C.fmd_html_session_new_ex(C.uint8_t(preset), C.uint8_t(security), C.uint32_t(flags))
	return &HtmlSession{ptr: p}
}

// PushWire pushes raw UTF-8 chunk bytes and returns a copy of the FMD1 binary patch frame.
func (s *HtmlSession) PushWire(chunk []byte) ([]byte, error) {
	if s.ptr == nil {
		return nil, errors.New("fastmd: session already closed")
	}
	var p *C.uint8_t
	if len(chunk) > 0 {
		p = (*C.uint8_t)(unsafe.Pointer(&chunk[0]))
	}
	sl := C.fmd_html_session_push(s.ptr, p, C.size_t(len(chunk)))
	if sl.ptr == nil || sl.len == 0 {
		return nil, nil
	}
	return C.GoBytes(unsafe.Pointer(sl.ptr), C.int(sl.len)), nil
}

// Push pushes raw UTF-8 chunk bytes and returns decoded FMD1 patch operations.
func (s *HtmlSession) Push(chunk []byte) ([]PatchOp, error) {
	if s.ptr == nil {
		return nil, errors.New("fastmd: session already closed")
	}
	var p *C.uint8_t
	if len(chunk) > 0 {
		p = (*C.uint8_t)(unsafe.Pointer(&chunk[0]))
	}
	sl := C.fmd_html_session_push(s.ptr, p, C.size_t(len(chunk)))
	if sl.ptr == nil || sl.len == 0 {
		return nil, nil
	}
	// Decode directly from the C borrowed slice before returning (zero extra wire buffer copy!)
	view := unsafe.Slice((*byte)(unsafe.Pointer(sl.ptr)), int(sl.len))
	return DecodeFMD1(view)
}

// Finish finalizes the stream and returns the final decoded FMD1 patch operations.
func (s *HtmlSession) Finish() ([]PatchOp, error) {
	if s.ptr == nil {
		return nil, errors.New("fastmd: session already closed")
	}
	sl := C.fmd_html_session_finish(s.ptr)
	if sl.ptr == nil || sl.len == 0 {
		return nil, nil
	}
	view := unsafe.Slice((*byte)(unsafe.Pointer(sl.ptr)), int(sl.len))
	return DecodeFMD1(view)
}

// Close releases the underlying native Rust session memory.
func (s *HtmlSession) Close() {
	if s.ptr != nil {
		C.fmd_html_session_free(s.ptr)
		s.ptr = nil
	}
}

// RenderHTML renders a complete Markdown document to HTML in one batched CGO call.
func RenderHTML(markdown string, preset Preset, security SecurityProfile) string {
	return RenderHTMLEx(markdown, preset, security, FlagNoBlockIDs)
}

// RenderHTMLEx renders a complete Markdown document to HTML with full Flag* bitflags.
func RenderHTMLEx(markdown string, preset Preset, security SecurityProfile, flags Flags) string {
	var p *C.uint8_t
	raw := []byte(markdown)
	if len(raw) > 0 {
		p = (*C.uint8_t)(unsafe.Pointer(&raw[0]))
	}
	buf := C.fmd_render_html_ex(p, C.size_t(len(raw)), C.uint8_t(preset), C.uint8_t(security), C.uint32_t(flags))
	defer C.fmd_buffer_free(buf)
	if buf.ptr == nil || buf.len == 0 {
		return ""
	}
	return C.GoStringN((*C.char)(unsafe.Pointer(buf.ptr)), C.int(buf.len))
}

// RenderANSI renders a complete Markdown document to ANSI terminal text.
func RenderANSI(markdown string, width uint32) string {
	var p *C.uint8_t
	raw := []byte(markdown)
	if len(raw) > 0 {
		p = (*C.uint8_t)(unsafe.Pointer(&raw[0]))
	}
	buf := C.fmd_render_ansi(p, C.size_t(len(raw)), C.uint32_t(width))
	defer C.fmd_buffer_free(buf)
	if buf.ptr == nil || buf.len == 0 {
		return ""
	}
	return C.GoStringN((*C.char)(unsafe.Pointer(buf.ptr)), C.int(buf.len))
}
