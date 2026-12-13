// Build-time probe for the loader used by the target toolchain.
#include <features.h>
#if !__GLIBC_PREREQ(2, 36)
#error "DT_RELR needs glibc 2.36 or later"
#endif

int main(void) { return 0; }
