#include <mimalloc.h>
#include <sys/prctl.h>

// Keep transparent huge pages intact when returning memory to Linux.
// A short simulation otherwise purges many small parts of the same page.
// Explicit MIMALLOC_ALLOW_THP and MIMALLOC_MINIMAL_PURGE_SIZE still win.
void celox_interpreter_allocator_defaults(void) {
    mi_option_set_default(mi_option_allow_thp, 2);
}

// The frontend and compiler worker allocate short-lived arenas at the same
// time. Avoid synchronous memory compaction for huge pages on Linux.
// An explicit MIMALLOC_ALLOW_THP still takes precedence.
void celox_tiered_allocator_defaults(void) {
    mi_option_set_default(mi_option_allow_thp, 0);
#ifdef PR_SET_THP_DISABLE
    // The allocator can reserve its first arena before argument parsing.
    // Apply the same process-local hint as mimalloc's early initialization
    // to cover future faults in that arena. Older kernels may ignore it.
    if (!mi_option_is_enabled(mi_option_allow_thp)) {
        (void)prctl(PR_SET_THP_DISABLE, 1, 0, 0, 0);
    }
#endif
}
