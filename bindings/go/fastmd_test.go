package fastmd

import (
	"strings"
	"testing"
)

func TestRenderHTMLAndANSI(t *testing.T) {
	if got := ABIVersion(); got != 1 {
		t.Fatalf("expected ABI v1, got %d", got)
	}

	html := RenderHTML("# Hello **Go**\n\n<script>alert(1)</script>\n\n$x^2 + \\alpha$\n", PresetAI, SecurityStrictAI)
	if !strings.Contains(html, "<h1>Hello <strong>Go</strong></h1>") {
		t.Fatalf("missing heading in HTML: %s", html)
	}
	if strings.Contains(html, "<script>") {
		t.Fatalf("XSS script survived StrictAi: %s", html)
	}
	if !strings.Contains(html, "fastmd-math") {
		t.Fatalf("missing math node: %s", html)
	}

	ansi := RenderANSI("| Lang | Speed |\n|---|---|\n| Go | Blazing |\n", 60)
	if !strings.Contains(ansi, "┌") || !strings.Contains(ansi, "Blazing") {
		t.Fatalf("unexpected ANSI output: %s", ansi)
	}

	exHTML := RenderHTMLEx(
		"# Guide\n\nA\nB\n\n## Guide\n\n![exfil](https://evil.test/a.png)\n",
		PresetAI,
		SecurityStrictAI,
		FlagSoftBreakBr|FlagHeadingIDs|FlagBlockExternalImages,
	)
	if !strings.Contains(exHTML, `<h1 id="guide">Guide</h1>`) ||
		!strings.Contains(exHTML, `<h2 id="guide-1">Guide</h2>`) ||
		!strings.Contains(exHTML, "A<br />\nB") ||
		strings.Contains(exHTML, "evil.test") {
		t.Fatalf("unexpected RenderHTMLEx output: %s", exHTML)
	}
}

func TestStreamingFMD1WithBackpatchAndHighlight(t *testing.T) {
	md := strings.Join([]string{
		"## Streaming in Go",
		"",
		"Check [spec] for conformance.",
		"",
		"```go",
		"func main() {",
		`    println("hello FMD1")`,
		"}",
		"```",
		"",
		"[spec]: https://spec.commonmark.org/0.31.2/",
		"",
	}, "\n")

	sess := NewHtmlSession(PresetAI, SecurityStrictAI, true)
	defer sess.Close()

	var all []PatchOp
	raw := []byte(md)
	for i := 0; i < len(raw); i += 10 {
		end := i + 10
		if end > len(raw) {
			end = len(raw)
		}
		ops, err := sess.Push(raw[i:end])
		if err != nil {
			t.Fatalf("Push failed: %v", err)
		}
		all = append(all, ops...)
	}
	fin, err := sess.Finish()
	if err != nil {
		t.Fatalf("Finish failed: %v", err)
	}
	all = append(all, fin...)

	var sawAppend, sawBackpatch, sawCodeLine, sawSeal bool
	for _, op := range all {
		switch op.Kind {
		case OpAppendBlock:
			sawAppend = true
		case OpReplaceBlock:
			if strings.Contains(op.HTML, `href="https://spec.commonmark.org/0.31.2/"`) {
				sawBackpatch = true
			}
		case OpAppendBlockContent:
			if op.Slot == SlotCodeBody && strings.Contains(op.HTML, "fmd-kw") {
				sawCodeLine = true
			}
		case OpSealBlock:
			sawSeal = true
		}
	}

	if !sawAppend || !sawBackpatch || !sawCodeLine || !sawSeal {
		t.Fatalf("missing expected ops: append=%v backpatch=%v codeLine=%v seal=%v",
			sawAppend, sawBackpatch, sawCodeLine, sawSeal)
	}
}

func BenchmarkStreamingGo(b *testing.B) {
	chunk := []byte("func add(a, b int) int { return a + b }\n")
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		sess := NewHtmlSession(PresetAI, SecurityStrictAI, true)
		_, _ = sess.Push([]byte("```go\n"))
		for j := 0; j < 20; j++ {
			_, _ = sess.Push(chunk)
		}
		_, _ = sess.Push([]byte("```\n"))
		_, _ = sess.Finish()
		sess.Close()
	}
}
