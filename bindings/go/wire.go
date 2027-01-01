// Package fastmd provides Go bindings for fastmd, a streaming-first,
// CommonMark 0.31.2 + GFM compliant, AI-era Markdown engine.
//
// Build modes:
//   - CGO_ENABLED=1 (default): native C ABI via libfastmd_ffi (1 batched CGO call per chunk).
//   - CGO_ENABLED=0: pure-Go WebAssembly fallback (wazero-compatible WasmRuntime adapter).
package fastmd

import (
	"encoding/binary"
	"errors"
	"fmt"
)

type Preset uint8

const (
	PresetCommonMark Preset = 0
	PresetGFM        Preset = 1
	PresetAI         Preset = 2
)

type SecurityProfile uint8

const (
	SecurityStrictAI      SecurityProfile = 0
	SecurityStandardSafe  SecurityProfile = 1
	SecurityUnsafeRaw     SecurityProfile = 2
	SecurityPresetDefault SecurityProfile = 255
)

type Flags uint32

const (
	FlagHighlight           Flags = 1 << 0
	FlagMathML              Flags = 1 << 1
	FlagSoftBreakBr         Flags = 1 << 2
	FlagHeadingIDs          Flags = 1 << 3
	FlagBlockExternalImages Flags = 1 << 4
	FlagExternalLinkRel     Flags = 1 << 5
	FlagNoBlockIDs          Flags = 1 << 6
)

type OpKind uint8

const (
	OpAppendBlock        OpKind = 0
	OpReplaceBlock       OpKind = 1
	OpAppendBlockContent OpKind = 2
	OpReplaceBlockTail   OpKind = 3
	OpRemoveBlock        OpKind = 4
	OpSealBlock          OpKind = 5
)

type PatchSlot uint8

const (
	SlotNone         PatchSlot = 0
	SlotCodeBody     PatchSlot = 1
	SlotTableBody    PatchSlot = 2
	SlotListItems    PatchSlot = 3
	SlotSemanticBody PatchSlot = 4
)

type PatchOp struct {
	Kind        OpKind
	Slot        PatchSlot
	BlockKind   uint8
	Provisional bool
	BlockID     uint32
	HTML        string
}

const (
	wireHeaderSize = 16
	wireOpSize     = 24
	wireVersion    = 1
)

var (
	ErrInvalidMagic   = errors.New("fastmd: invalid FMD1 wire magic")
	ErrInvalidVersion = errors.New("fastmd: unsupported FMD1 wire version")
	ErrTruncatedWire  = errors.New("fastmd: truncated FMD1 wire buffer")
)

// DecodeFMD1 decodes a little-endian FMD1 binary patch frame produced by fastmd.
func DecodeFMD1(frame []byte) ([]PatchOp, error) {
	if len(frame) == 0 {
		return nil, nil
	}
	if len(frame) < wireHeaderSize {
		return nil, ErrTruncatedWire
	}
	if frame[0] != 'F' || frame[1] != 'M' || frame[2] != 'D' || frame[3] != '1' {
		return nil, ErrInvalidMagic
	}
	ver := binary.LittleEndian.Uint16(frame[4:6])
	if ver != wireVersion {
		return nil, fmt.Errorf("%w: %d", ErrInvalidVersion, ver)
	}
	opCount := binary.LittleEndian.Uint32(frame[8:12])
	payloadOffset := int(binary.LittleEndian.Uint32(frame[12:16]))
	if payloadOffset < wireHeaderSize+int(opCount)*wireOpSize || payloadOffset > len(frame) {
		return nil, ErrTruncatedWire
	}

	ops := make([]PatchOp, 0, opCount)
	for i := uint32(0); i < opCount; i++ {
		off := wireHeaderSize + int(i)*wireOpSize
		b := frame[off : off+wireOpSize]
		pOff := int(binary.LittleEndian.Uint32(b[8:12]))
		pLen := int(binary.LittleEndian.Uint32(b[12:16]))
		start := payloadOffset + pOff
		end := start + pLen
		if end > len(frame) {
			return nil, ErrTruncatedWire
		}
		var html string
		if pLen > 0 {
			html = string(frame[start:end])
		}
		ops = append(ops, PatchOp{
			Kind:        OpKind(b[0]),
			Slot:        PatchSlot(b[1]),
			BlockKind:   b[2],
			Provisional: (b[3] & 1) != 0,
			BlockID:     binary.LittleEndian.Uint32(b[4:8]),
			HTML:        html,
		})
	}
	return ops, nil
}
