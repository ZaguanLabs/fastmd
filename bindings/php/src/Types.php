<?php

declare(strict_types=1);

namespace Zaguan\FastMd;

enum Preset: int
{
    case CommonMark = 0;
    case Gfm = 1;
    case Ai = 2;
}

enum SecurityProfile: int
{
    case StrictAi = 0;
    case StandardSafe = 1;
    case UnsafeRaw = 2;
    case PresetDefault = 255;
}

enum OpKind: int
{
    case AppendBlock = 0;
    case ReplaceBlock = 1;
    case AppendBlockContent = 2;
    case ReplaceBlockTail = 3;
    case RemoveBlock = 4;
    case SealBlock = 5;
}

enum PatchSlot: int
{
    case None = 0;
    case CodeBody = 1;
    case TableBody = 2;
    case ListItems = 3;
    case SemanticBody = 4;
}

final readonly class WirePatchOp
{
    public function __construct(
        public OpKind $kind,
        public PatchSlot $slot,
        public int $blockKind,
        public bool $provisional,
        public int $blockId,
        public string $html,
    ) {}
}
