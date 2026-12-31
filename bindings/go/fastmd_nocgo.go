//go:build !cgo

package fastmd

import "errors"

// WasmBackend is the minimal interface satisfied by a wazero-backed `fastmd_wasm.wasm`
// module when compiling pure-Go binaries with CGO_ENABLED=0.
type WasmBackend interface {
	SessionNew(preset Preset, security SecurityProfile, highlight bool) (uint32, error)
	SessionPush(handle uint32, chunk []byte) ([]byte, error)
	SessionFinish(handle uint32) ([]byte, error)
	SessionFree(handle uint32)
	RenderHTML(markdown string, preset Preset, security SecurityProfile) (string, error)
}

var ErrNoWasmBackend = errors.New("fastmd: CGO is disabled; register a wazero WasmBackend via SetWasmBackend")

var activeBackend WasmBackend

// SetWasmBackend registers a pure-Go wazero WASM runtime backend for CGO_ENABLED=0 builds.
func SetWasmBackend(b WasmBackend) {
	activeBackend = b
}

type HtmlSession struct {
	handle uint32
}

func NewHtmlSession(preset Preset, security SecurityProfile, highlight bool) *HtmlSession {
	if activeBackend == nil {
		return &HtmlSession{}
	}
	h, _ := activeBackend.SessionNew(preset, security, highlight)
	return &HtmlSession{handle: h}
}

func (s *HtmlSession) Push(chunk []byte) ([]PatchOp, error) {
	if activeBackend == nil {
		return nil, ErrNoWasmBackend
	}
	frame, err := activeBackend.SessionPush(s.handle, chunk)
	if err != nil {
		return nil, err
	}
	return DecodeFMD1(frame)
}

func (s *HtmlSession) Finish() ([]PatchOp, error) {
	if activeBackend == nil {
		return nil, ErrNoWasmBackend
	}
	frame, err := activeBackend.SessionFinish(s.handle)
	if err != nil {
		return nil, err
	}
	return DecodeFMD1(frame)
}

func (s *HtmlSession) Close() {
	if activeBackend != nil && s.handle != 0 {
		activeBackend.SessionFree(s.handle)
		s.handle = 0
	}
}

func RenderHTML(markdown string, preset Preset, security SecurityProfile) string {
	if activeBackend == nil {
		return ""
	}
	out, _ := activeBackend.RenderHTML(markdown, preset, security)
	return out
}
