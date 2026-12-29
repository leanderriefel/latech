#include "avx2.h"
#include <stdlib.h>
#include <string.h>

AVX2 uint32_t latech_accel_adler(const uint8_t *p, size_t n) {
    uint32_t a = 1, b = 0;
    while (n) {
        size_t count = n > 5552 ? 5552 : n;
        n -= count;
#if defined(__x86_64__)
        const __m256i weights = _mm256_setr_epi8(32, 31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18,
                                                 17, 16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1);
        __m256i sum = _mm256_setzero_si256(), prefix = sum, weighted = sum;
        b += a * (uint32_t)(count & ~(size_t)31);
        for (; count >= 32; count -= 32, p += 32) {
            __m256i v = load32(p);
            prefix = _mm256_add_epi32(prefix, sum);
            sum = _mm256_add_epi32(sum, _mm256_sad_epu8(v, _mm256_setzero_si256()));
            __m256i pairs = _mm256_maddubs_epi16(v, weights);
            weighted = _mm256_add_epi32(weighted, _mm256_madd_epi16(pairs, _mm256_set1_epi16(1)));
        }
        weighted = _mm256_add_epi32(weighted, _mm256_slli_epi32(prefix, 5));
        uint32_t sums[8], products[8];
        _mm256_storeu_si256((__m256i_u *)sums, sum);
        _mm256_storeu_si256((__m256i_u *)products, weighted);
        for (int j = 0; j < 8; ++j) {
            a += sums[j];
            b += products[j];
        }
#endif
        while (count--) {
            a += *p++;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    return b << 16 | a;
}

typedef struct {
    uint8_t *p;
    uint8_t *fixed;
    uint32_t bits;
    unsigned used;
} Writer;

// Codes are at most 18 bits. Keep fewer than eight pending after each write.
static inline void put(Writer *w, unsigned bits, unsigned count) {
    w->bits |= bits << w->used;
    w->used += count;
    // The output bound includes room for a final overlapping word store.
    memcpy(w->p, &w->bits, 4);
    w->p += w->used >> 3;
    w->bits >>= w->used & ~7u;
    w->used &= 7;
}

#define REVERSE4(n) n, n + 128, n + 64, n + 192
#define REVERSE16(n) REVERSE4(n), REVERSE4(n + 32), REVERSE4(n + 16), REVERSE4(n + 48)
#define REVERSE64(n) REVERSE16(n), REVERSE16(n + 8), REVERSE16(n + 4), REVERSE16(n + 12)
static const uint8_t reversed[256] = {REVERSE64(0), REVERSE64(2), REVERSE64(1), REVERSE64(3)};

static inline void code(Writer *w, unsigned symbol) {
    unsigned base, width;
    if (symbol < 144) {
        base = 48 + symbol;
        width = 8;
    } else if (symbol < 256) {
        base = 400 + symbol - 144;
        width = 9;
    } else if (symbol < 280) {
        base = symbol - 256;
        width = 7;
    } else {
        base = 192 + symbol - 280;
        width = 8;
    }
    put(w, width == 9 ? 1u | (reversed[base & 255] << 1) : reversed[base] >> (8 - width), width);
}

// Combine each fixed Huffman code with its RFC 1951 extra bits before writing.
static inline void match(Writer *w, unsigned length, unsigned distance) {
    unsigned codeword, count;
    if (length == 258) {
        codeword = reversed[197];
        count = 8;
    } else if (length <= 10) {
        codeword = reversed[length - 2] >> 1;
        count = 7;
    } else {
        unsigned x = length - 3;
        unsigned extra = 29 - __builtin_clz(x);
        unsigned sym = 261 + 4 * extra + ((x >> extra) & 3);
        unsigned width = sym < 280 ? 7 : 8;
        codeword = (sym < 280 ? reversed[sym - 256] >> 1 : reversed[sym - 88]) |
                   ((x & ((1u << extra) - 1)) << width);
        count = width + extra;
    }
    unsigned y = distance - 1;
    unsigned extra = y < 4 ? 0 : 30 - __builtin_clz(y);
    unsigned d = extra ? 2 * extra + (y >> extra) : y;
    unsigned dist_code = (reversed[d] >> 3) | ((y & ((1u << extra) - 1)) << 5);
    put(w, codeword, count);
    put(w, dist_code, extra + 5);
}

enum { HASH_BITS = 13, HASH_SIZE = 1 << HASH_BITS };

static inline unsigned hash4(const uint8_t *p) {
    uint32_t key;
    memcpy(&key, p, 4);
    return (key * 2654435761u) >> (32 - HASH_BITS);
}

static inline AVX2 unsigned equal_prefix(const uint8_t *a, const uint8_t *b, unsigned limit) {
    unsigned i = 0;
#if defined(__x86_64__)
    for (; limit - i >= 32; i += 32) {
        unsigned diff = ~(unsigned)_mm256_movemask_epi8(_mm256_cmpeq_epi8(load32(a + i), load32(b + i)));
        if (diff) return i + first_bit(diff);
    }
#endif
    while (i < limit && a[i] == b[i])
        ++i;
    return i;
}

static void stored(Writer *w, const uint8_t *src, size_t n, bool final) {
    do {
        unsigned len = n > 65535 ? 65535 : (unsigned)n;
        put(w, final && n == len, 3);
        if (w->used) *w->p++ = (uint8_t)w->bits;
        w->used = w->bits = 0;
        *w->p++ = (uint8_t)len;
        *w->p++ = (uint8_t)(len >> 8);
        *w->p++ = (uint8_t)~len;
        *w->p++ = (uint8_t)(~len >> 8);
        if (len) {
            memcpy(w->p, src, len);
            w->p += len;
            src += len;
        }
        n -= len;
    } while (n);
}

static inline void begin_fixed(Writer *w) {
    w->fixed = w->p;
    put(w, 2, 3);
}

static inline void literals(Writer *w, const uint8_t *src, size_t n) {
    // End code, stored header, worst-case padding, LEN/NLEN and next fixed header.
    enum { overhead = 7 + 3 + 7 + 32 + 3 };
    if (n > overhead) {
        size_t extra = 0;
        for (size_t i = 0; i < n; ++i) extra += src[i] >= 144;
        if (extra > overhead + 40 * ((n - 1) / 65535)) {
            code(w, 256);
            stored(w, src, n, false);
            begin_fixed(w);
            return;
        }
    }
    for (size_t i = 0; i < n; ++i) code(w, src[i]);
}

// One-based positions distinguish offset zero from an empty hash chain.
AVX2 uint64_t latech_accel_zlib(const uint8_t *src, size_t n, uint8_t *dst, size_t cap, uint8_t level) {
    // At most nine bits per literal. Every match uses <=31 bits for >=4 bytes.
    if (n > UINT32_MAX || cap < n + n / 8 + 16) return 0;
    dst[0] = 0x78;
    dst[1] = level <= 1 ? 1 : level <= 5 ? 0x5e : level == 6 ? 0x9c : 0xda;
    size_t size = 0;
    if (level && n >= 4) {
        uint32_t *head = calloc(HASH_SIZE, sizeof(uint32_t));
        uint32_t *previous = level > 6 ? malloc(32768 * sizeof(uint32_t)) : NULL;
        if (!head || (level > 6 && !previous)) {
            free(head);
            free(previous);
            return 0;
        }
        Writer w = {.p = dst + 2};
        begin_fixed(&w);
        size_t i = 0, start = 0;
        if (level <= 6) {
            while (i + 4 <= n) {
                unsigned h = hash4(src + i);
                uint32_t candidate = head[h];
                head[h] = (uint32_t)i + 1;
                size_t at = candidate - 1;
                if (!candidate || i - at > 32768 || memcmp(src + at, src + i, 4)) {
                    ++i;
                    continue;
                }
                unsigned limit = n - i > 258 ? 258 : (unsigned)(n - i);
                unsigned len = 4 + equal_prefix(src + at + 4, src + i + 4, limit - 4);
                literals(&w, src + start, i - start);
                match(&w, len, (unsigned)(i - at));
                i += len;
                start = i;
            }
        } else {
            while (i + 4 <= n) {
                unsigned h = hash4(src + i);
                uint32_t candidate = head[h];
                previous[i & 32767] = candidate;
                head[h] = (uint32_t)i + 1;
                unsigned limit = n - i > 258 ? 258 : (unsigned)(n - i);
                unsigned best = 3, distance = 0;
                unsigned tries = level == 7 ? 4 : level == 8 ? 12 : 32;
                while (candidate && tries--) {
                    size_t at = candidate - 1;
                    if (i - at > 32768) break;
                    if (!memcmp(src + at, src + i, 4) && src[at + best] == src[i + best]) {
                        unsigned len = 4 + equal_prefix(src + at + 4, src + i + 4, limit - 4);
                        if (len > best) {
                            best = len;
                            distance = (unsigned)(i - at);
                            if (len == limit) break;
                        }
                    }
                    if (i - at == 32768) break;
                    candidate = previous[at & 32767];
                }
                if (!distance) {
                    ++i;
                    continue;
                }
                literals(&w, src + start, i - start);
                match(&w, best, distance);
                i += best;
                start = i;
            }
        }
        literals(&w, src + start, n - start);
        code(&w, 256);
        if (w.used) *w.p++ = (uint8_t)w.bits;
        // Fixed blocks start on a byte boundary after the zlib header or stored data.
        *w.fixed |= 1;
        size = (size_t)(w.p - dst);
        free(previous);
        free(head);
    }
    if (!size || size > n + 2 + 5 * ((n + 65534) / 65535)) {
        Writer w = {.p = dst + 2};
        stored(&w, src, n, true);
        size = (size_t)(w.p - dst);
    }
    uint32_t sum = latech_accel_adler(src, n);
    dst[size++] = (uint8_t)(sum >> 24);
    dst[size++] = (uint8_t)(sum >> 16);
    dst[size++] = (uint8_t)(sum >> 8);
    dst[size++] = (uint8_t)sum;
    return size;
}
