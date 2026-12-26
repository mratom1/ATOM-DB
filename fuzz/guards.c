/* LLVM sanitizer coverage callbacks. Compile without coverage instrumentation. */
#include <stdint.h>
#include <stddef.h>
#define CAP (1048576u)
static uint8_t seen[CAP + 1];
static uint32_t guards, total_new, current_new, overflow;
static int active;
void __sanitizer_cov_trace_pc_guard_init(uint32_t *start, uint32_t *stop) {
    if (start == stop || *start) return;
    for (; start < stop; ++start) {
        if (guards == CAP) { ++overflow; *start = 0; }
        else *start = ++guards;
    }
}
void __sanitizer_cov_trace_pc_guard(uint32_t *guard) {
    uint32_t id = *guard;
    if (active && id && !seen[id]) {
        seen[id] = 1; ++total_new; ++current_new;
    }
}
void atomdb_fuzz_begin(void) { current_new = 0; active = 1; }
uint32_t atomdb_fuzz_end(void) { active = 0; return current_new; }
uint32_t atomdb_fuzz_edges(void) { return total_new; }
uint32_t atomdb_fuzz_guards(void) { return guards; }
uint32_t atomdb_fuzz_overflow(void) { return overflow; }
