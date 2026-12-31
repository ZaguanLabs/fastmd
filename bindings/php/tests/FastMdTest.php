<?php

declare(strict_types=1);

require_once __DIR__ . '/../src/Types.php';
require_once __DIR__ . '/../src/WireDecoder.php';
require_once __DIR__ . '/../src/FastMd.php';

use Zaguan\FastMd\FastMd;
use Zaguan\FastMd\HtmlSession;
use Zaguan\FastMd\OpKind;
use Zaguan\FastMd\Preset;

$html = FastMd::renderHtml("# Hello **PHP**\n\n<script>bad()</script>\n", Preset::Ai);
assert(str_contains($html, '<h1>Hello <strong>PHP</strong></h1>'));
assert(!str_contains($html, '<script>'));

$sess = new HtmlSession(Preset::Ai);
$ops = array_merge(
    $sess->push("## Stream\n\n```php\n<?php echo 1;\n"),
    $sess->push("```\n"),
    $sess->finish(),
);
$sess->close();
assert(count($ops) >= 3);
assert(array_filter($ops, static fn ($o) => $o->kind === OpKind::AppendBlock) !== []);

echo "PHP FFI test PASSED (" . count($ops) . " ops)\n";
