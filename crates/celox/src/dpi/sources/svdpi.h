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

#define CELOX_SV_ACCESS(N, ...) \
    XXTERN void *svGetArrElemPtr##N(svOpenArrayHandle, __VA_ARGS__); \
    XXTERN svBit svGetBitArrElem##N(svOpenArrayHandle, __VA_ARGS__); \
    XXTERN svLogic svGetLogicArrElem##N(svOpenArrayHandle, __VA_ARGS__); \
    XXTERN void svPutBitArrElem##N(svOpenArrayHandle, svBit, __VA_ARGS__); \
    XXTERN void svPutLogicArrElem##N(svOpenArrayHandle, svLogic, __VA_ARGS__); \
    XXTERN void svGetBitArrElem##N##VecVal(svBitVecVal *, svOpenArrayHandle, __VA_ARGS__); \
    XXTERN void svGetLogicArrElem##N##VecVal(svLogicVecVal *, svOpenArrayHandle, __VA_ARGS__); \
    XXTERN void svPutBitArrElem##N##VecVal(svOpenArrayHandle, const svBitVecVal *, __VA_ARGS__); \
    XXTERN void svPutLogicArrElem##N##VecVal(svOpenArrayHandle, const svLogicVecVal *, __VA_ARGS__)
CELOX_SV_ACCESS(, int, ...);
CELOX_SV_ACCESS(1, int);
CELOX_SV_ACCESS(2, int, int);
CELOX_SV_ACCESS(3, int, int, int);
#undef CELOX_SV_ACCESS
#ifdef __cplusplus
}
#endif
#endif
