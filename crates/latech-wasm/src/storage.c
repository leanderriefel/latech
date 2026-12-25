#include <stdint.h>
#ifdef __wasm__
static uint64_t slot;
#else
static _Thread_local uint64_t slot;
#endif

uint64_t latech_get_handle(void) { return slot; }
void latech_set_handle(uint64_t handle) { slot = handle; }
uintptr_t latech_address(const uint8_t *bytes) { return (uintptr_t)bytes; }
