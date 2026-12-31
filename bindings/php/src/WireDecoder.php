<?php

declare(strict_types=1);

namespace Zaguan\FastMd;

/**
 * Zero-dependency decoder for fastmd's little-endian FMD1 binary patch protocol.
 */
final class WireDecoder
{
    public const MAGIC = 'FMD1';
    public const VERSION = 1;
    public const HEADER_SIZE = 16;
    public const OP_SIZE = 24;

    /**
     * @return list<WirePatchOp>
     */
    public static function decode(string $frame): array
    {
        $len = strlen($frame);
        if ($len < self::HEADER_SIZE) {
            return [];
        }

        /** @var array{magic: string, version: int, flags: int, op_count: int, payload_offset: int} $hdr */
        $hdr = unpack('a4magic/vversion/vflags/Vop_count/Vpayload_offset', $frame);
        if ($hdr['magic'] !== self::MAGIC) {
            throw new \RuntimeException('Invalid FMD1 wire magic');
        }
        if ($hdr['version'] !== self::VERSION) {
            throw new \RuntimeException('Unsupported FMD1 wire version: ' . $hdr['version']);
        }

        $ops = [];
        $opCount = $hdr['op_count'];
        $payloadOffset = $hdr['payload_offset'];

        for ($i = 0; $i < $opCount; $i++) {
            $off = self::HEADER_SIZE + $i * self::OP_SIZE;
            /** @var array{op_kind: int, slot: int, block_kind: int, op_flags: int, block_id: int, p_off: int, p_len: int} $raw */
            $raw = unpack(
                'Cop_kind/Cslot/Cblock_kind/Cop_flags/Vblock_id/Vp_off/Vp_len',
                $frame,
                $off
            );
            $html = $raw['p_len'] === 0
                ? ''
                : substr($frame, $payloadOffset + $raw['p_off'], $raw['p_len']);

            $ops[] = new WirePatchOp(
                kind: OpKind::from($raw['op_kind']),
                slot: PatchSlot::from($raw['slot']),
                blockKind: $raw['block_kind'],
                provisional: ($raw['op_flags'] & 1) !== 0,
                blockId: $raw['block_id'],
                html: $html,
            );
        }

        return $ops;
    }
}
