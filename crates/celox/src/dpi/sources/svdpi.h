// Celox DPI-C interface (IEEE 1800-2023 Annexes H and I).
#ifndef INCLUDED_SVDPI
#define INCLUDED_SVDPI
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

#ifndef DPI_DLLISPEC
#define DPI_DLLISPEC
#endif
#ifndef DPI_DLLESPEC
#define DPI_DLLESPEC
#endif
#ifndef DPI_EXTERN
#define DPI_EXTERN
#endif
#ifndef DPI_PROTOTYPES
#define DPI_PROTOTYPES
#define XXTERN DPI_EXTERN DPI_DLLISPEC
#define EETERN DPI_EXTERN DPI_DLLESPEC
#endif

typedef uint8_t svScalar;
typedef svScalar svLogic, svBit;
#define sv_0 0
#define sv_1 1
#define sv_z 2
#define sv_x 3
#ifndef VPI_VECVAL
#define VPI_VECVAL
typedef struct t_vpi_vecval { uint32_t aval, bval; } s_vpi_vecval, *p_vpi_vecval;
#endif
typedef s_vpi_vecval svLogicVecVal;
typedef uint32_t svBitVecVal;
#define SV_PACKED_DATA_NELEMS(w) (((w) + 31) / 32)
#define SV_MASK(n) ((uint32_t)((UINT64_C(1) << (n)) - 1))
#define SV_GET_UNSIGNED_BITS(v,n) ((uint32_t)(v) & SV_MASK(n))
#define SV_GET_SIGNED_BITS(v,n) ((int32_t)((uint32_t)(v) << (32-(n))) >> (32-(n)))

#ifndef VPI_TIME
#define VPI_TIME
typedef struct t_vpi_time {
    int32_t type;
    uint32_t high, low;
    double real;
} s_vpi_time, *p_vpi_time;
#define vpiScaledRealTime 1
#define vpiSimTime 2
#define vpiSuppressTime 3
#endif
typedef s_vpi_time svTimeVal;
#define sv_sim_time vpiSimTime
#define sv_scaled_real_time vpiScaledRealTime
typedef void *svScope;
typedef void *svOpenArrayHandle;
XXTERN const char *svDpiVersion(void);

// SV3.1a packed-data compatibility (IEEE 1800-2023 H.14).
#define SV_CANONICAL_SIZE(width) SV_PACKED_DATA_NELEMS(width)
typedef uint32_t svBitVec32;
typedef struct { uint32_t c, d; } svLogicVec32;
typedef void *svBitPackedArrRef;
typedef void *svLogicPackedArrRef;
XXTERN int svSizeOfBitPackedArr(int);
XXTERN int svSizeOfLogicPackedArr(int);
XXTERN void svPutBitVec32(svBitPackedArrRef, const svBitVec32 *, int);
XXTERN void svPutLogicVec32(svLogicPackedArrRef, const svLogicVec32 *, int);
XXTERN void svGetBitVec32(svBitVec32 *, const svBitPackedArrRef, int);
XXTERN void svGetLogicVec32(svLogicVec32 *, const svLogicPackedArrRef, int);
XXTERN svBit svGetSelectBit(const svBitPackedArrRef, int);
XXTERN svLogic svGetSelectLogic(const svLogicPackedArrRef, int);
XXTERN void svPutSelectBit(svBitPackedArrRef, int, svBit);
XXTERN void svPutSelectLogic(svLogicPackedArrRef, int, svLogic);
XXTERN void svGetPartSelectBit(svBitVec32 *, const svBitPackedArrRef, int, int);
XXTERN void svGetPartSelectLogic(svLogicVec32 *, const svLogicPackedArrRef, int, int);
XXTERN void svPutPartSelectBit(svBitPackedArrRef, svBitVec32, int, int);
// A precompiled caller determines the ABI. A logic word and a
// pointer can both occupy one machine word (IEEE 1800-2023 H.14.2).
#ifdef CELOX_DPI_LOGIC_PART_SELECT_BY_VALUE
XXTERN void svPutPartSelectLogic(svLogicPackedArrRef, svLogicVec32, int, int);
#else
// Keep the Verilator ABI by default. Adapt by-value C11 and C++ calls.
XXTERN void svPutPartSelectLogic(svLogicPackedArrRef, const svLogicVec32 *, int, int);
#ifdef __cplusplus
extern "C++" inline void svPutPartSelectLogic(svLogicPackedArrRef out, svLogicVec32 v,
                                              int i, int w) {
    svPutPartSelectLogic(out, &v, i, w);
}
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
static inline void celox_put_part_logic_value(svLogicPackedArrRef out, svLogicVec32 v,
                                               int i, int w) {
    svPutPartSelectLogic(out, &v, i, w);
}
// The preprocessor can split (svLogicVec32){c, d} at its comma.
// Reassemble the source only for the unevaluated type selection.
#define CELOX_DPI_WORD4(out, v, i, w) (v)
#define CELOX_DPI_WORD5(out, c, d, i, w) (c, d)
#define CELOX_DPI_WORD6(out, c, d, end, i, w) (c, d, end)
#define CELOX_DPI_WORD_PICK(a,b,c,d,e,f,word,...) word
#define svPutPartSelectLogic(...) \
    _Generic(CELOX_DPI_WORD_PICK(__VA_ARGS__, CELOX_DPI_WORD6, CELOX_DPI_WORD5, \
                                 CELOX_DPI_WORD4, unused)(__VA_ARGS__), \
             svLogicVec32: celox_put_part_logic_value, \
             default: svPutPartSelectLogic)(__VA_ARGS__)
#endif
#endif
XXTERN svBitVec32 svGetBits(const svBitPackedArrRef, int, int);
XXTERN svBitVec32 svGet32Bits(const svBitPackedArrRef, int);
XXTERN uint64_t svGet64Bits(const svBitPackedArrRef, int);

XXTERN svScope svGetScope(void);
XXTERN svScope svSetScope(svScope);
XXTERN const char *svGetNameFromScope(svScope);
XXTERN svScope svGetScopeFromName(const char *);
XXTERN int svPutUserData(svScope, void *, void *);
XXTERN void *svGetUserData(svScope, void *);
XXTERN int svGetCallerInfo(const char **, int *);
XXTERN int svIsDisabledState(void);
XXTERN void svAckDisabledState(void);
XXTERN int svGetTime(svScope, svTimeVal *);
XXTERN int svGetTimeUnit(svScope, int32_t *);
XXTERN int svGetTimePrecision(svScope, int32_t *);

XXTERN svBit svGetBitselBit(const svBitVecVal *, int);
XXTERN svLogic svGetBitselLogic(const svLogicVecVal *, int);
XXTERN void svPutBitselBit(svBitVecVal *, int, svBit);
XXTERN void svPutBitselLogic(svLogicVecVal *, int, svLogic);
XXTERN void svGetPartselBit(svBitVecVal *, const svBitVecVal *, int, int);
XXTERN void svGetPartselLogic(svLogicVecVal *, const svLogicVecVal *, int, int);
XXTERN void svPutPartselBit(svBitVecVal *, svBitVecVal, int, int);
XXTERN void svPutPartselLogic(svLogicVecVal *, svLogicVecVal, int, int);

XXTERN int svDimensions(svOpenArrayHandle);
XXTERN int svLeft(svOpenArrayHandle, int);
XXTERN int svRight(svOpenArrayHandle, int);
XXTERN int svLow(svOpenArrayHandle, int);
XXTERN int svHigh(svOpenArrayHandle, int);
XXTERN int svSize(svOpenArrayHandle, int);
XXTERN int svIncrement(svOpenArrayHandle, int);
XXTERN int svSizeOfArray(svOpenArrayHandle);
XXTERN void *svGetArrayPtr(svOpenArrayHandle);

#define CELOX_SV_VECTORS(N, S, ...) \
    XXTERN void svGetBitArrElem##N##S(svBit##S *, svOpenArrayHandle, __VA_ARGS__); \
    XXTERN void svGetLogicArrElem##N##S(svLogic##S *, svOpenArrayHandle, __VA_ARGS__); \
    XXTERN void svPutBitArrElem##N##S(svOpenArrayHandle, const svBit##S *, __VA_ARGS__); \
    XXTERN void svPutLogicArrElem##N##S(svOpenArrayHandle, const svLogic##S *, __VA_ARGS__)
#define CELOX_SV_ACCESS(N, ...) \
    XXTERN void *svGetArrElemPtr##N(svOpenArrayHandle, __VA_ARGS__); \
    XXTERN svBit svGetBitArrElem##N(svOpenArrayHandle, __VA_ARGS__); \
    XXTERN svLogic svGetLogicArrElem##N(svOpenArrayHandle, __VA_ARGS__); \
    XXTERN void svPutBitArrElem##N(svOpenArrayHandle, svBit, __VA_ARGS__); \
    XXTERN void svPutLogicArrElem##N(svOpenArrayHandle, svLogic, __VA_ARGS__); \
    CELOX_SV_VECTORS(N, VecVal, __VA_ARGS__); \
    CELOX_SV_VECTORS(N, Vec32, __VA_ARGS__)
CELOX_SV_ACCESS(, int, ...);
CELOX_SV_ACCESS(1, int);
CELOX_SV_ACCESS(2, int, int);
CELOX_SV_ACCESS(3, int, int, int);
#undef CELOX_SV_ACCESS
#undef CELOX_SV_VECTORS
#ifdef __cplusplus
}
#endif
#endif
