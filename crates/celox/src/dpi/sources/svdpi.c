// IEEE 1800-2023 H.11, H.12 and H.14. No global simulator state is needed here.
#include "svdpi.h"
#include "celox_dpi_array.h"
#include <limits.h>
#include <stdarg.h>
#include <stddef.h>
#include <string.h>

const char *svDpiVersion(void) { return "1800-2005"; }

svBit svGetBitselBit(const svBitVecVal *s, int i) {
    return (s[i/32] >> (i%32)) & 1;
}
svLogic svGetBitselLogic(const svLogicVecVal *s, int i) {
    return svGetBitselBit(&s[i/32].aval, i%32)
        | (svGetBitselBit(&s[i/32].bval, i%32) << 1);
}
void svPutBitselBit(svBitVecVal *d, int i, svBit v) {
    uint32_t mask = UINT32_C(1) << (i%32);
    d[i/32] = (d[i/32] & ~mask) | ((v & 1) ? mask : 0);
}
void svPutBitselLogic(svLogicVecVal *d, int i, svLogic v) {
    svPutBitselBit(&d[i/32].aval, i%32, v);
    svPutBitselBit(&d[i/32].bval, i%32, v >> 1);
}

// A part select is at most 32 bits, and may cross a word boundary.
#define PART_SELECT(K, T) \
void svGetPartsel##K(T *out, const T *in, int i, int w) { \
    T result = {0}; \
    for (int n = 0; n < w; ++n) \
        svPutBitsel##K(&result, n, svGetBitsel##K(in, i+n)); \
    *out = result; \
} \
void svPutPartsel##K(T *out, T in, int i, int w) { \
    for (int n = 0; n < w; ++n) \
        svPutBitsel##K(out, i+n, svGetBitsel##K(&in, n)); \
}
PART_SELECT(Bit, svBitVecVal)
PART_SELECT(Logic, svLogicVecVal)

// For an SV3.1a application the opaque packed representation is the
// same sequence of 32-bit words as DPI-C uses. The legacy canonical
// logic type gives the two planes different names. Copy whole objects
// as bytes without aliasing a svLogicVec32 as a svLogicVecVal.
_Static_assert(sizeof(svLogicVec32) == sizeof(svLogicVecVal), "logic word size");
_Static_assert(offsetof(svLogicVec32, d) == offsetof(svLogicVecVal, bval), "logic planes");

#define PACKED_ACCESS(K, T) \
int svSizeOf##K##PackedArr(int width) { \
    return width > 0 ? (int)(SV_CANONICAL_SIZE((size_t)width) * sizeof(T)) : 0; \
} \
void svPut##K##Vec32(sv##K##PackedArrRef out, const T *in, int width) { \
    if (width > 0) memmove(out, in, svSizeOf##K##PackedArr(width)); \
} \
void svGet##K##Vec32(T *out, const sv##K##PackedArrRef in, int width) { \
    if (width > 0) memmove(out, in, svSizeOf##K##PackedArr(width)); \
} \
sv##K svGetSelect##K(const sv##K##PackedArrRef in, int i) { \
    sv##K##VecVal word; \
    memcpy(&word, (const unsigned char *)in + (i / 32) * sizeof(T), sizeof(T)); \
    return svGetBitsel##K(&word, i % 32); \
} \
void svPutSelect##K(sv##K##PackedArrRef out, int i, sv##K v) { \
    sv##K##VecVal word; \
    unsigned char *dest = (unsigned char *)out + (i / 32) * sizeof(T); \
    memcpy(&word, dest, sizeof(T)); \
    svPutBitsel##K(&word, i % 32, v); \
    memcpy(dest, &word, sizeof(T)); \
} \
void svGetPartSelect##K(T *out, const sv##K##PackedArrRef in, int i, int w) { \
    sv##K##VecVal words[2], result; \
    size_t bytes = (i % 32 + w > 32 ? 2 : 1) * sizeof(T); \
    memcpy(words, (const unsigned char *)in + (i / 32) * sizeof(T), bytes); \
    svGetPartsel##K(&result, words, i % 32, w); \
    memcpy(out, &result, sizeof(T)); \
} \
static void putPartSelect##K(sv##K##PackedArrRef out, const T *value, int i, int w) { \
    sv##K##VecVal words[2], v; \
    unsigned char *dest = (unsigned char *)out + (i / 32) * sizeof(T); \
    size_t bytes = (i % 32 + w > 32 ? 2 : 1) * sizeof(T); \
    memcpy(words, dest, bytes); \
    memcpy(&v, value, sizeof(T)); \
    svPutPartsel##K(words, v, i % 32, w); \
    memcpy(dest, words, bytes); \
}
PACKED_ACCESS(Bit, svBitVec32)
PACKED_ACCESS(Logic, svLogicVec32)

void svPutPartSelectBit(svBitPackedArrRef out, svBitVec32 value, int i, int w) {
    putPartSelectBit(out, &value, i, w);
}
#ifdef CELOX_DPI_LOGIC_PART_SELECT_BY_VALUE
void svPutPartSelectLogic(svLogicPackedArrRef out, svLogicVec32 value, int i, int w) {
    putPartSelectLogic(out, &value, i, w);
}
#else
#undef svPutPartSelectLogic
void svPutPartSelectLogic(svLogicPackedArrRef out, const svLogicVec32 *value, int i, int w) {
    putPartSelectLogic(out, value, i, w);
}
#endif

svBitVec32 svGetBits(const svBitPackedArrRef in, int i, int w) {
    svBitVec32 result;
    svGetPartSelectBit(&result, in, i, w);
    return result;
}
svBitVec32 svGet32Bits(const svBitPackedArrRef in, int i) {
    return svGetBits(in, i, 32);
}
uint64_t svGet64Bits(const svBitPackedArrRef in, int i) {
    return svGet32Bits(in, i) | ((uint64_t)svGet32Bits(in, i + 32) << 32);
}

// The heap lays out [rank, element bytes, left0, right0, ..., data...].
// Each entry before the C-layout data occupies one 64-bit word. Dimension
// zero describes the normalized packed part. See ff/dpi_arrays.rs.
int svDimensions(svOpenArrayHandle h) { return h ? (int)((uint64_t *)h)[0] : 0; }
static int valid(svOpenArrayHandle h, int d) {
    return h && d >= 0 && d <= svDimensions(h);
}
int svLeft(svOpenArrayHandle h, int d) {
    return valid(h,d) ? (int)((uint64_t *)h)[2+2*d] : 0;
}
int svRight(svOpenArrayHandle h, int d) {
    return valid(h,d) ? (int)((uint64_t *)h)[3+2*d] : 0;
}
int svIncrement(svOpenArrayHandle h, int d) {
    if (!valid(h,d)) return 0;
    // Dynamic arrays and queues grow from zero, even at size 0 or 1
    // (IEEE 1800-2023 20.7, H.12.2). See DPI_DYNAMIC_LEFT in the heap.
    if (d > 0 && ((uint64_t *)h)[2+2*d] == (UINT64_C(1) << 32)) return -1;
    return svLeft(h,d) >= svRight(h,d) ? 1 : -1;
}
int svLow(svOpenArrayHandle h, int d) {
    return svIncrement(h,d) == 1 ? svRight(h,d) : svLeft(h,d);
}
int svHigh(svOpenArrayHandle h, int d) {
    return svIncrement(h,d) == 1 ? svLeft(h,d) : svRight(h,d);
}
int svSize(svOpenArrayHandle h, int d) {
    if (!valid(h,d)) return 0;
    int64_t size = (int64_t)svHigh(h,d) - svLow(h,d) + 1;
    return size <= INT_MAX ? (int)size : 0;
}
int svSizeOfArray(svOpenArrayHandle h) {
    if (!h || dpi_row_table(h)) return 0;
    size_t size = dpi_stride(h);
    for (int d = 1; d <= svDimensions(h); ++d) size *= svSize(h,d);
    return size <= INT_MAX ? (int)size : 0;
}
void *svGetArrayPtr(svOpenArrayHandle h) {
    return h && dpi_stride(h) && !dpi_row_table(h) ? dpi_payload(h) : NULL;
}

// Lower numerical indices come first, even for descending declarations.
static void *element(svOpenArrayHandle h, int first, va_list rest) {
    if (!h || !dpi_stride(h)) return NULL;
    const uint64_t *rows = dpi_row_table(h);
    size_t offset = 0;
    for (int d = 1; d <= svDimensions(h); ++d) {
        int i = d == 1 ? first : va_arg(rest, int);
        int64_t slot = (int64_t)i - svLow(h,d);
        size_t length = rows ? rows[3 + 2*offset] : (size_t)svSize(h,d);
        if (slot < 0 || (uint64_t)slot >= length) return NULL;
        offset = (rows ? rows[2 + 2*offset] : offset * length) + (size_t)slot;
    }
    return (unsigned char *)dpi_payload(h) + offset * dpi_stride(h);
}
#define LOCATE() \
    va_list rest; \
    va_start(rest, i); \
    void *ptr = element(h, i, rest); \
    va_end(rest)
void *svGetArrElemPtr(svOpenArrayHandle h, int i, ...) {
    LOCATE();
    return ptr;
}
#define ARRAY_VECTORS(K, S) \
void svGet##K##ArrElem##S(sv##K##S *out, svOpenArrayHandle h, int i, ...) { \
    LOCATE(); \
    if (ptr) memmove(out, ptr, dpi_stride(h)); \
} \
void svPut##K##ArrElem##S(svOpenArrayHandle h, const sv##K##S *in, int i, ...) { \
    LOCATE(); \
    if (ptr) memmove(ptr, in, dpi_stride(h)); \
}
#define ARRAY_ACCESS(K, T) \
T svGet##K##ArrElem(svOpenArrayHandle h, int i, ...) { \
    LOCATE(); \
    return ptr ? *(T *)ptr : 0; \
} \
void svPut##K##ArrElem(svOpenArrayHandle h, T value, int i, ...) { \
    LOCATE(); \
    if (ptr) *(T *)ptr = value; \
} \
ARRAY_VECTORS(K, VecVal) \
ARRAY_VECTORS(K, Vec32)
ARRAY_ACCESS(Bit, svBit)
ARRAY_ACCESS(Logic, svLogic)

#define PARAMS1 int a
#define PARAMS2 int a, int b
#define PARAMS3 int a, int b, int c
#define ARGS1 a
#define ARGS2 a, b
#define ARGS3 a, b, c
#define FIXED_VECTORS(N, K, S) \
void svGet##K##ArrElem##N##S(sv##K##S *out, svOpenArrayHandle h, PARAMS##N) { \
    if (svDimensions(h) == N) svGet##K##ArrElem##S(out, h, ARGS##N); \
} \
void svPut##K##ArrElem##N##S(svOpenArrayHandle h, const sv##K##S *in, PARAMS##N) { \
    if (svDimensions(h) == N) svPut##K##ArrElem##S(h, in, ARGS##N); \
}
#define FIXED_ACCESS(N, K, T) \
T svGet##K##ArrElem##N(svOpenArrayHandle h, PARAMS##N) { \
    return svDimensions(h) == N ? svGet##K##ArrElem(h, ARGS##N) : 0; \
} \
void svPut##K##ArrElem##N(svOpenArrayHandle h, T v, PARAMS##N) { \
    if (svDimensions(h) == N) svPut##K##ArrElem(h, v, ARGS##N); \
} \
FIXED_VECTORS(N, K, VecVal) \
FIXED_VECTORS(N, K, Vec32)
#define FIXED(N) \
void *svGetArrElemPtr##N(svOpenArrayHandle h, PARAMS##N) { \
    return svDimensions(h) == N ? svGetArrElemPtr(h, ARGS##N) : NULL; \
} \
FIXED_ACCESS(N, Bit, svBit) \
FIXED_ACCESS(N, Logic, svLogic)
FIXED(1)
FIXED(2)
FIXED(3)
