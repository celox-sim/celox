// Source-level compatibility with SV3.1a (IEEE 1800-2023 H.14.3).
#pragma once
#include "svdpi.h"

// A declaration may add unpacked dimensions after the macro. The
// declared object itself must have structure type, even for one word.
#define SV_BIT_PACKED_ARRAY(width, name) \
    struct { svBitVecVal words[SV_CANONICAL_SIZE(width)]; } name
#define SV_LOGIC_PACKED_ARRAY(width, name) \
    struct { svLogicVecVal words[SV_CANONICAL_SIZE(width)]; } name
