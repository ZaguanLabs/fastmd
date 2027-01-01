<?php

declare(strict_types=1);

namespace Zaguan\FastMd;

use FFI;

/**
 * Dual-backend PHP client for fastmd:
 * 1. Uses the native ext-php-rs extension (`ext-fastmd`) when loaded.
 * 2. Falls back automatically to PHP FFI loading `libfastmd_ffi`.
 */
final class FastMd
{
    private static ?FFI $ffi = null;

    private const CDEF = <<<'C'
        typedef struct FmdHtmlSession FmdHtmlSession;
        typedef struct FmdSlice { const uint8_t *ptr; size_t len; } FmdSlice;
        typedef struct FmdOwnedBuffer { uint8_t *ptr; size_t len; size_t cap; } FmdOwnedBuffer;

        uint32_t fmd_abi_version(void);
        FmdHtmlSession *fmd_html_session_new(uint8_t preset, uint8_t security, uint8_t highlight);
        FmdHtmlSession *fmd_html_session_new_ex(uint8_t preset, uint8_t security, uint32_t flags);
        FmdSlice fmd_html_session_push(FmdHtmlSession *sess, const uint8_t *ptr, size_t len);
        FmdSlice fmd_html_session_finish(FmdHtmlSession *sess);
        void fmd_html_session_free(FmdHtmlSession *sess);
        FmdOwnedBuffer fmd_render_html(const uint8_t *ptr, size_t len, uint8_t preset, uint8_t security);
        FmdOwnedBuffer fmd_render_html_ex(const uint8_t *ptr, size_t len, uint8_t preset, uint8_t security, uint32_t flags);
        FmdOwnedBuffer fmd_render_ansi(const uint8_t *ptr, size_t len, uint32_t width);
        void fmd_buffer_free(FmdOwnedBuffer buf);
    C;

    public static function hasNativeExtension(): bool
    {
        return function_exists('fastmd_render_html');
    }

    public static function ffi(?string $libPath = null): FFI
    {
        if (self::$ffi !== null) {
            return self::$ffi;
        }
        $path = $libPath ?? getenv('FASTMD_LIB') ?: self::defaultLibraryPath();
        self::$ffi = FFI::cdef(self::CDEF, $path);
        return self::$ffi;
    }

    public static function encodeFlags(
        bool $highlight = true,
        bool $mathml = false,
        bool $softBreakAsBr = false,
        bool $headingIds = false,
        bool $blockExternalImages = false,
        bool $externalLinkRel = false,
        bool $emitBlockIds = true,
    ): int {
        return ($highlight ? (1 << 0) : 0)
            | ($mathml ? (1 << 1) : 0)
            | ($softBreakAsBr ? (1 << 2) : 0)
            | ($headingIds ? (1 << 3) : 0)
            | ($blockExternalImages ? (1 << 4) : 0)
            | ($externalLinkRel ? (1 << 5) : 0)
            | (!$emitBlockIds ? (1 << 6) : 0);
    }

    public static function renderHtml(
        string $markdown,
        Preset $preset = Preset::Ai,
        SecurityProfile $security = SecurityProfile::PresetDefault,
        bool $highlight = true,
        bool $mathml = false,
        bool $softBreakAsBr = false,
        bool $headingIds = false,
        bool $blockExternalImages = false,
        bool $externalLinkRel = false,
    ): string {
        if (self::hasNativeExtension()) {
            return \fastmd_render_html($markdown, $preset->value, $security->value, $highlight, $mathml);
        }
        $ffi = self::ffi();
        $flags = self::encodeFlags(
            $highlight,
            $mathml,
            $softBreakAsBr,
            $headingIds,
            $blockExternalImages,
            $externalLinkRel,
            false,
        );
        $buf = $ffi->fmd_render_html_ex($markdown, strlen($markdown), $preset->value, $security->value, $flags);
        try {
            return $buf->len > 0 ? FFI::string($buf->ptr, $buf->len) : '';
        } finally {
            $ffi->fmd_buffer_free($buf);
        }
    }

    public static function renderAnsi(string $markdown, int $width = 90): string
    {
        if (self::hasNativeExtension()) {
            return \fastmd_render_ansi($markdown, $width);
        }
        $ffi = self::ffi();
        $buf = $ffi->fmd_render_ansi($markdown, strlen($markdown), $width);
        try {
            return $buf->len > 0 ? FFI::string($buf->ptr, $buf->len) : '';
        } finally {
            $ffi->fmd_buffer_free($buf);
        }
    }

    private static function defaultLibraryPath(): string
    {
        $ext = match (PHP_OS_FAMILY) {
            'Darwin' => 'libfastmd_ffi.dylib',
            'Windows' => 'fastmd_ffi.dll',
            default => 'libfastmd_ffi.so',
        };
        $repoLib = dirname(__DIR__, 3) . '/target/release/' . $ext;
        return file_exists($repoLib) ? $repoLib : $ext;
    }
}

final class HtmlSession
{
    private ?object $native = null;
    private ?FFI $ffi = null;
    private ?FFI\CData $handle = null;

    public function __construct(
        Preset $preset = Preset::Ai,
        SecurityProfile $security = SecurityProfile::PresetDefault,
        bool $highlight = true,
        bool $mathml = false,
        ?string $libPath = null,
        bool $softBreakAsBr = false,
        bool $headingIds = false,
        bool $blockExternalImages = false,
        bool $externalLinkRel = false,
    ) {
        if (class_exists('\\FastMd\\Native\\HtmlSession')) {
            $cls = '\\FastMd\\Native\\HtmlSession';
            $this->native = new $cls($preset->value, $security->value, $highlight, $mathml);
        } else {
            $this->ffi = FastMd::ffi($libPath);
            $flags = FastMd::encodeFlags(
                $highlight,
                $mathml,
                $softBreakAsBr,
                $headingIds,
                $blockExternalImages,
                $externalLinkRel,
                true,
            );
            $this->handle = $this->ffi->fmd_html_session_new_ex(
                $preset->value,
                $security->value,
                $flags,
            );
        }
    }

    public function pushWire(string $chunk): string
    {
        if ($this->native !== null) {
            return $this->native->push_wire($chunk);
        }
        if ($this->handle === null || $this->ffi === null) {
            throw new \RuntimeException('HtmlSession already closed');
        }
        $slice = $this->ffi->fmd_html_session_push($this->handle, $chunk, strlen($chunk));
        return $slice->len > 0 ? FFI::string($slice->ptr, $slice->len) : '';
    }

    /** @return list<WirePatchOp> */
    public function push(string $chunk): array
    {
        $wire = $this->pushWire($chunk);
        return $wire === '' ? [] : WireDecoder::decode($wire);
    }

    public function finishWire(): string
    {
        if ($this->native !== null) {
            return $this->native->finish_wire();
        }
        if ($this->handle === null || $this->ffi === null) {
            throw new \RuntimeException('HtmlSession already closed');
        }
        $slice = $this->ffi->fmd_html_session_finish($this->handle);
        return $slice->len > 0 ? FFI::string($slice->ptr, $slice->len) : '';
    }

    /** @return list<WirePatchOp> */
    public function finish(): array
    {
        $wire = $this->finishWire();
        return $wire === '' ? [] : WireDecoder::decode($wire);
    }

    public function close(): void
    {
        if ($this->handle !== null && $this->ffi !== null) {
            $this->ffi->fmd_html_session_free($this->handle);
            $this->handle = null;
        }
    }

    public function __destruct()
    {
        $this->close();
    }
}
