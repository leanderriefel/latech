#pragma once
#include <stddef.h>
#include <stdint.h>

#if defined(__x86_64__)
#include <immintrin.h>
#define AVX2 __attribute__((target("avx2,bmi")))
static inline AVX2 unsigned first_bit(unsigned mask) {
    unsigned lane;
    __asm__("tzcntl %1,%0" : "=r"(lane) : "r"(mask) : "cc");
    return lane;
}
static inline AVX2 __m256i load32(const void *p) { return _mm256_loadu_si256((const __m256i_u *)p); }
#else
#define AVX2
#endif
