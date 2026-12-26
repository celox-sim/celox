// Private view of the call area shared by the context adapter and the
// svdpi.h implementation. All offsets are relative to the handle, so the
// entire array can be copied while an import is suspended.
#pragma once
#include "svdpi.h"
#include <stddef.h>

#define CELOX_DPI_RAGGED (UINT64_C(1) << 63)

static inline size_t dpi_stride(svOpenArrayHandle h) {
    return (size_t)(((const uint64_t *)h)[1] & ~CELOX_DPI_RAGGED);
}
static inline size_t dpi_bounds_words(svOpenArrayHandle h) {
    return 4 + 2 * (size_t)svDimensions(h);
}
// A ragged array has a row count and payload size followed by a pair
// (first, length) per row. The last level points into the element data.
// All other levels point into the row table (dpi/sequences.rs).
static inline const uint64_t *dpi_row_table(svOpenArrayHandle h) {
    const uint64_t *words = h;
    return (words[1] & CELOX_DPI_RAGGED) ? words + dpi_bounds_words(h) : NULL;
}
static inline size_t dpi_header_bytes(svOpenArrayHandle h) {
    const uint64_t *rows = dpi_row_table(h);
    size_t extra = rows ? 2 + 2 * (size_t)rows[0] : 0;
    return (dpi_bounds_words(h) + extra) * sizeof(uint64_t);
}
static inline size_t dpi_payload_bytes(svOpenArrayHandle h) {
    const uint64_t *rows = dpi_row_table(h);
    return rows ? (size_t)rows[1] : (size_t)svSizeOfArray(h);
}
static inline void *dpi_payload(svOpenArrayHandle h) {
    return (unsigned char *)h + dpi_header_bytes(h);
}
