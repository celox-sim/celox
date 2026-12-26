// IEEE 1800-2023 H.11 and H.12. No global simulator state is needed here.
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
#define ARRAY_ACCESS(K, T, V) \
T svGet##K##ArrElem(svOpenArrayHandle h, int i, ...) { \
    LOCATE(); \
    return ptr ? *(T *)ptr : 0; \
} \
void svPut##K##ArrElem(svOpenArrayHandle h, T value, int i, ...) { \
    LOCATE(); \
    if (ptr) *(T *)ptr = value; \
} \
void svGet##K##ArrElemVecVal(V *out, svOpenArrayHandle h, int i, ...) { \
    LOCATE(); \
    if (ptr) memmove(out, ptr, dpi_stride(h)); \
} \
void svPut##K##ArrElemVecVal(svOpenArrayHandle h, const V *in, int i, ...) { \
    LOCATE(); \
    if (ptr) memmove(ptr, in, dpi_stride(h)); \
}
ARRAY_ACCESS(Bit, svBit, svBitVecVal)
ARRAY_ACCESS(Logic, svLogic, svLogicVecVal)

#define PARAMS1 int a
#define PARAMS2 int a, int b
#define PARAMS3 int a, int b, int c
#define ARGS1 a
#define ARGS2 a, b
#define ARGS3 a, b, c
#define FIXED_ACCESS(N, K, T, V) \
T svGet##K##ArrElem##N(svOpenArrayHandle h, PARAMS##N) { \
    return svDimensions(h) == N ? svGet##K##ArrElem(h, ARGS##N) : 0; \
} \
void svPut##K##ArrElem##N(svOpenArrayHandle h, T v, PARAMS##N) { \
    if (svDimensions(h) == N) svPut##K##ArrElem(h, v, ARGS##N); \
} \
void svGet##K##ArrElem##N##VecVal(V *out, svOpenArrayHandle h, PARAMS##N) { \
    if (svDimensions(h) == N) svGet##K##ArrElemVecVal(out, h, ARGS##N); \
} \
void svPut##K##ArrElem##N##VecVal(svOpenArrayHandle h, const V *in, PARAMS##N) { \
    if (svDimensions(h) == N) svPut##K##ArrElemVecVal(h, in, ARGS##N); \
}
#define FIXED(N) \
void *svGetArrElemPtr##N(svOpenArrayHandle h, PARAMS##N) { \
    return svDimensions(h) == N ? svGetArrElemPtr(h, ARGS##N) : NULL; \
} \
FIXED_ACCESS(N, Bit, svBit, svBitVecVal) \
FIXED_ACCESS(N, Logic, svLogic, svLogicVecVal)
FIXED(1)
FIXED(2)
FIXED(3)
