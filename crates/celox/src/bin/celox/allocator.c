#include <mimalloc.h>

// Keep transparent huge pages intact when returning memory to Linux.
// A short simulation otherwise purges many small parts of the same page.
// Explicit MIMALLOC_ALLOW_THP and MIMALLOC_MINIMAL_PURGE_SIZE still win.
void celox_interpreter_allocator_defaults(void) {
    mi_option_set_default(mi_option_allow_thp, 2);
}
