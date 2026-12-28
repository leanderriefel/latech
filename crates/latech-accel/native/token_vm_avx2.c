#include "avx2.h"

AVX2 uint64_t latech_accel_scan_u32_group_avx2(const uint32_t *p, size_t n, uint32_t open, uint32_t close,
                                               uint32_t par, uint32_t delimiter) {
    size_t i = 0, depth = 0;
#if defined(__x86_64__)
    const __m256i a = _mm256_set1_epi32(open), b = _mm256_set1_epi32(close);
    const __m256i c = _mm256_set1_epi32(par), d = _mm256_set1_epi32(delimiter);
    for (; n - i >= 8; i += 8) {
        __m256i v = load32(p + i);
        __m256i braces = _mm256_or_si256(_mm256_cmpeq_epi32(v, a), _mm256_cmpeq_epi32(v, b));
        __m256i stops = _mm256_or_si256(_mm256_cmpeq_epi32(v, c), _mm256_cmpeq_epi32(v, d));
        unsigned mask = _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_or_si256(braces, stops)));
        while (mask) {
            unsigned lane = first_bit(mask);
            uint32_t t = p[i + lane];
            if (t == par || (!depth && (t == delimiter || t == close))) return i + lane;
            if (t == open)
                ++depth;
            else if (t == close)
                --depth;
            mask &= mask - 1;
        }
    }
#endif
    for (; i < n; ++i) {
        uint32_t t = p[i];
        if (t == par || (!depth && (t == delimiter || t == close))) return i;
        if (t == open)
            ++depth;
        else if (t == close)
            --depth;
    }
    return n;
}

AVX2 uint64_t latech_accel_copy_u32_tokens(const uint32_t *restrict src, size_t n, uint32_t *restrict dst,
                                           size_t cap, uint32_t parameter, uint32_t value) {
    if (cap < n) return 0;
    size_t i = 0;
#if defined(__x86_64__)
    const __m256i key = _mm256_set1_epi32(parameter), replacement = _mm256_set1_epi32(value);
    if (parameter == value) {
        for (; n - i >= 8; i += 8) {
            __asm__("vmovdqu %1, %%ymm0\n\tvmovdqu %%ymm0, %0"
                    : "=m"(*(__m256i_u *)(dst + i))
                    : "m"(*(const __m256i_u *)(src + i))
                    : "ymm0");
        }
    } else {
        for (; n - i >= 8; i += 8) {
            __m256i v = load32(src + i);
            v = _mm256_blendv_epi8(v, replacement, _mm256_cmpeq_epi32(v, key));
            _mm256_storeu_si256((__m256i_u *)(dst + i), v);
        }
    }
#endif
    for (; i < n; ++i)
        dst[i] = src[i] == parameter ? value : src[i];
    return n;
}
