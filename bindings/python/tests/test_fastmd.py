import asyncio
import unittest

from fastmd import (
    HtmlSession,
    OpKind,
    PatchSlot,
    Preset,
    SecurityProfile,
    render_ansi,
    render_html,
)


class FastMdPythonTests(unittest.TestCase):
    def test_static_render_html_and_ansi(self) -> None:
        html = render_html(
            "# Hello **Python**\n\nLine 1\nLine 2\n\n## Hello Python\n\n<script>alert(1)</script>\n![leak](https://evil.test/x.png)\n\n$x^2 + \\alpha$\n",
            preset=Preset.AI,
            soft_break_as_br=True,
            heading_ids=True,
            block_external_images=True,
        )
        self.assertIn('<h1 id="hello-python">Hello <strong>Python</strong></h1>', html)
        self.assertIn('<h2 id="hello-python-1">Hello Python</h2>', html)
        self.assertIn("Line 1<br />\nLine 2", html)
        self.assertNotIn("evil.test", html)
        self.assertNotIn("<script>", html)
        self.assertIn("fastmd-math", html)

        ansi = render_ansi("| A | B |\n|---|---|\n| 1 | 2 |\n", width=60)
        self.assertIn("┌", ansi)
        self.assertIn("A", ansi)

    def test_streaming_fmd1_sync_and_async(self) -> None:
        md = (
            "## Streaming in Python\n\n"
            "See [docs] for details.\n\n"
            "```python\n"
            "def greet(name: str) -> str:\n"
            '    return f"hi {name}"\n'
            "```\n\n"
            "[docs]: https://fastmd.dev\n"
        )
        chunks = [md[i : i + 9] for i in range(0, len(md), 9)]

        all_ops = []
        with HtmlSession(preset=Preset.AI, highlight=True) as sess:
            for batch in sess.stream(chunks):
                all_ops.extend(batch)

        kinds = {op.kind for op in all_ops}
        self.assertIn(OpKind.APPEND_BLOCK, kinds)
        self.assertIn(OpKind.REPLACE_BLOCK, kinds)
        self.assertIn(OpKind.APPEND_BLOCK_CONTENT, kinds)
        self.assertIn(OpKind.SEAL_BLOCK, kinds)

        # Verify late [docs] reference triggered a back-patch ReplaceBlock!
        self.assertTrue(
            any(
                op.kind == OpKind.REPLACE_BLOCK
                and 'href="https://fastmd.dev"' in op.html
                for op in all_ops
            )
        )
        # Verify incremental O(line) Python syntax highlighting inside CodeBody!
        self.assertTrue(
            any(
                op.kind == OpKind.APPEND_BLOCK_CONTENT
                and op.slot == PatchSlot.CODE_BODY
                and "fmd-kw" in op.html
                for op in all_ops
            )
        )

        # Async iterator test
        async def run_async() -> list:
            async def gen():
                for c in chunks:
                    yield c

            collected = []
            with HtmlSession(preset=Preset.GFM, security=SecurityProfile.UNSAFE_RAW) as s:
                async for batch in s.astream(gen()):
                    collected.extend(batch)
            return collected

        async_ops = asyncio.run(run_async())
        self.assertGreater(len(async_ops), 3)


if __name__ == "__main__":
    unittest.main()
