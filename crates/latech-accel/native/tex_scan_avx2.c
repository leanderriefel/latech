#include "avx2.h"

uint32_t latech_accel_available(void) {
#if defined(__x86_64__)
    return __builtin_cpu_supports("avx2") && __builtin_cpu_supports("bmi");
#else
    return 0;
#endif
}

enum {
    TEXT,
    SPACE,
    COMMENT,
    COMMAND,
    OPEN,
    CLOSE,
    MATH,
    ALIGNMENT,
    PARAMETER,
    SUPERSCRIPT,
    SUBSCRIPT,
    ACTIVE
};
static const uint8_t kind[256] = {
    [' '] = SPACE,     ['\t'] = SPACE,    ['\r'] = SPACE,      ['\n'] = SPACE,    ['\f'] = SPACE,
    ['%'] = COMMENT,   ['\\'] = COMMAND,  ['{'] = OPEN,        ['}'] = CLOSE,     ['$'] = MATH,
    ['&'] = ALIGNMENT, ['#'] = PARAMETER, ['^'] = SUPERSCRIPT, ['_'] = SUBSCRIPT, ['~'] = ACTIVE};

#if defined(__x86_64__)
// Each low nibble selects a bitmap of matching high nibbles.
static inline AVX2 unsigned text_stop(__m256i x) {
    const __m256i lo =
        _mm256_broadcastsi128_si256(_mm_setr_epi8(4, 0, 0, 4, 4, 4, 4, 0, 0, 1, 1, -128, 33, -127, -96, 32));
    const __m256i hi =
        _mm256_broadcastsi128_si256(_mm_setr_epi8(1, 2, 4, 8, 16, 32, 64, -128, 0, 0, 0, 0, 0, 0, 0, 0));
    __m256i bits = _mm256_shuffle_epi8(lo, x);
    __m256i row = _mm256_shuffle_epi8(hi, _mm256_and_si256(_mm256_srli_epi16(x, 4), _mm256_set1_epi8(15)));
    return ~(unsigned)_mm256_movemask_epi8(
        _mm256_cmpeq_epi8(_mm256_and_si256(bits, row), _mm256_setzero_si256()));
}
#endif

AVX2 uint64_t latech_accel_text(const uint8_t *s, size_t n) {
    size_t i = 0;
#if defined(__x86_64__)
    for (; n - i >= 32; i += 32) {
        __m256i v = load32(s + i);
        unsigned mask = text_stop(v) | (unsigned)_mm256_movemask_epi8(v);
        if (mask) return i + first_bit(mask);
    }
#endif
    while (i < n && s[i] < 128 && !kind[s[i]])
        ++i;
    return i;
}

AVX2 uint64_t latech_accel_letters(const uint8_t *s, size_t n) {
    size_t i = 0;
#if defined(__x86_64__)
    for (; n - i >= 32; i += 32) {
        __m256i v = _mm256_or_si256(load32(s + i), _mm256_set1_epi8(32));
        v = _mm256_sub_epi8(v, _mm256_set1_epi8('a' - 128));
        unsigned mask = _mm256_movemask_epi8(_mm256_cmpgt_epi8(v, _mm256_set1_epi8(25 - 128)));
        if (mask) return i + first_bit(mask);
    }
#endif
    while (i < n && (unsigned)((s[i] | 32) - 'a') < 26)
        ++i;
    return i;
}

AVX2 uint64_t latech_accel_line(const uint8_t *s, size_t n) {
    size_t i = 0;
#if defined(__x86_64__)
    for (; n - i >= 32; i += 32) {
        __m256i v = load32(s + i);
        unsigned mask = _mm256_movemask_epi8(_mm256_or_si256(_mm256_cmpeq_epi8(v, _mm256_set1_epi8(10)),
                                                             _mm256_cmpeq_epi8(v, _mm256_set1_epi8(13))));
        if (mask) return i + first_bit(mask);
    }
#endif
    while (i < n && s[i] != 10 && s[i] != 13)
        ++i;
    return i;
}

AVX2 uint64_t latech_accel_plain(const uint8_t *s, size_t n, const uint8_t *cat, size_t count) {
    if (count != 256) return 0;
    size_t i = 0;
#if defined(__x86_64__)
    for (; n - i >= 8; i += 8) {
        __m256i v = _mm256_cvtepu8_epi32(_mm_loadl_epi64((const __m128i_u *)(s + i)));
        // Load the containing word so even cat[255] stays inside the table.
        __m256i ix = _mm256_srli_epi32(v, 2);
        __m256i words = _mm256_i32gather_epi32((const int *)cat, ix, 4);
        __m256i shifts = _mm256_slli_epi32(_mm256_and_si256(v, _mm256_set1_epi32(3)), 3);
        __m256i codes = _mm256_and_si256(_mm256_srlv_epi32(words, shifts), _mm256_set1_epi32(255));
        __m256i ok = _mm256_or_si256(_mm256_cmpeq_epi32(codes, _mm256_set1_epi32(10)),
                                     _mm256_or_si256(_mm256_cmpeq_epi32(codes, _mm256_set1_epi32(11)),
                                                     _mm256_cmpeq_epi32(codes, _mm256_set1_epi32(12))));
        unsigned mask = 255u ^ (unsigned)_mm256_movemask_ps(_mm256_castsi256_ps(ok));
        if (mask) return i + first_bit(mask);
    }
#endif
    while (i < n && (unsigned)(cat[s[i]] - 10) < 3)
        ++i;
    return i;
}

// The editor treats UTF-8 as text except for a single escaped scalar.
// Batch several tokens per crossing. Low 32 bits are the absolute end.
AVX2 uint64_t latech_accel_lex(const uint8_t *s, size_t n, uint64_t start, uint64_t *out, size_t cap) {
    if (n > UINT32_MAX || start >= n) return 0;
    size_t i = start, k = 0;
    while (i < n && k < cap) {
        unsigned tag = kind[s[i++]];
        if (tag == TEXT) {
#if defined(__x86_64__)
            if (n - i >= 32 && !kind[s[i]]) {
                do {
                    unsigned mask = text_stop(load32(s + i));
                    if (mask) {
                        i += first_bit(mask);
                        break;
                    }
                    i += 32;
                } while (n - i >= 32);
            }
#endif
            while (i < n && !kind[s[i]])
                ++i;
        } else if (tag == COMMAND && i < n) {
            size_t len = latech_accel_letters(s + i, n - i);
            if (len)
                i += len;
            else {
                ++i;
                while (i < n && (s[i] & 192) == 128)
                    ++i;
            }
        } else if (tag == COMMENT) {
            i += latech_accel_line(s + i, n - i);
        } else if (tag == SPACE) {
            while (i < n && kind[s[i]] == SPACE)
                ++i;
        }
        out[k++] = ((uint64_t)tag << 32) | i;
    }
    return k;
}
