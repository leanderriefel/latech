#pragma once
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

// The Blood reader consumes this wire format directly. All integers are little
// endian. Glyph origins are baselines, rule origins are top left. The VM has
// already applied the page offset. All dimensions use TeX scaled points.
//
// "LCVP" u32 version=1
// 1  i32 width, height
// 2  u16 name_length, name bytes, i32 size, u8 character, i32 x, y
// 3  i32 x, y, width, height
// 4  end page
// 5  u8 kind, i32 x, y, u32 length, payload bytes at the current pen
typedef enum {
    CVM_SPECIAL = 0, CVM_LITERAL = 1, CVM_LITERAL_DIRECT = 2, CVM_LITERAL_PAGE = 3,
    CVM_LINK, CVM_DEST, CVM_CATALOG, CVM_INFO, CVM_NAMES, CVM_PAGE_ATTR, CVM_PAGES_ATTR, CVM_RESOURCES,
    CVM_OBJECT, CVM_OUTLINE, CVM_OPEN_PAGE, CVM_IMAGE, CVM_FONT_ATTR, CVM_EXPANSION,
    CVM_FORM_BEGIN, CVM_FORM_END, CVM_FORM_REF, CVM_DEST_FIT
} CvmSpecialKind;

// Job mappings accompany the native PDF writer without changing the LCVP wire format.
typedef struct CvmGlyph {
    struct CvmGlyph *next;
    char name[]; // NUL-terminated name, then UTF-16BE hex. Empty hex clears an override.
} CvmGlyph;

enum { CVM_GLYPH_BUCKETS = 1024 };

static inline unsigned cvm_glyph_bucket(const char *name) {
    unsigned h = 0;
    while (*name) h = h * 31 + (unsigned char)*name++;
    return h % CVM_GLYPH_BUCKETS;
}

typedef struct CvmFontExclusion {
    struct CvmFontExclusion *next;
    int32_t size;
    char name[];
} CvmFontExclusion;

typedef struct CvmPageStream {
    uint8_t *data;
    size_t len, cap;
    int failed;
    int omit_auto_unicode;
    int has_raw_streams;
    CvmGlyph **glyphs;
    CvmFontExclusion *exclusions;
} CvmPageStream;

static inline void cvm_pages_free(CvmPageStream *s) {
    if (!s) return;
    while (s->exclusions) {
        CvmFontExclusion *next = s->exclusions->next;
        free(s->exclusions);
        s->exclusions = next;
    }
    if (s->glyphs) {
        for (unsigned i = 0; i < CVM_GLYPH_BUCKETS; i++) {
            CvmGlyph *g = s->glyphs[i];
            while (g) {
                CvmGlyph *next = g->next;
                free(g);
                g = next;
            }
        }
        free(s->glyphs);
    }
    free(s->data);
    *s = (CvmPageStream){0};
}

static inline int cvm_pages_reserve(CvmPageStream *s, size_t extra) {
    if (s->failed) return 0;
    if (extra > SIZE_MAX - s->len) {
        s->failed = 1;
        return 0;
    }
    size_t need = s->len + extra;
    if (need <= s->cap) return 1;
    size_t cap = s->cap ? s->cap : 256;
    while (cap < need) cap = cap > SIZE_MAX / 2 ? need : cap * 2;
    uint8_t *p = realloc(s->data, cap);
    if (!p) {
        s->failed = 1;
        return 0;
    }
    s->data = p;
    s->cap = cap;
    return 1;
}

static inline void cvm_pages_u32(CvmPageStream *s, uint32_t x) {
    for (unsigned i = 0; i < 4; i++) s->data[s->len++] = (uint8_t)(x >> (8 * i));
}

static inline int cvm_pages_record(CvmPageStream *s, uint8_t tag, size_t length) {
    if (!s || !cvm_pages_reserve(s, (s->len ? 1 : 9) + length)) return 0;
    if (!s->len) {
        memcpy(s->data, "LCVP", 4);
        s->len = 4;
        cvm_pages_u32(s, 1);
    }
    s->data[s->len++] = tag;
    return 1;
}

static inline void cvm_page_begin(CvmPageStream *s, int32_t width, int32_t height) {
    if (!cvm_pages_record(s, 1, 8)) return;
    cvm_pages_u32(s, width);
    cvm_pages_u32(s, height);
}

static inline void cvm_page_glyph(CvmPageStream *s, const char *tfm_name, int32_t font_size,
                                  uint8_t ch, int32_t x, int32_t y) {
    if (!s) return;
    size_t n = tfm_name ? strlen(tfm_name) : 0;
    if (!n || n > UINT16_MAX) {
        s->failed = 1;
        return;
    }
    if (!cvm_pages_record(s, 2, n + 15)) return;
    s->data[s->len++] = (uint8_t)n;
    s->data[s->len++] = (uint8_t)(n >> 8);
    memcpy(s->data + s->len, tfm_name, n);
    s->len += n;
    cvm_pages_u32(s, font_size);
    s->data[s->len++] = ch;
    cvm_pages_u32(s, x);
    cvm_pages_u32(s, y);
}

static inline void cvm_page_rule(CvmPageStream *s, int32_t x, int32_t y, int32_t w, int32_t h) {
    if (!cvm_pages_record(s, 3, 16)) return;
    cvm_pages_u32(s, x);
    cvm_pages_u32(s, y);
    cvm_pages_u32(s, w);
    cvm_pages_u32(s, h);
}

static inline void cvm_page_special(CvmPageStream *s, CvmSpecialKind kind, int32_t x, int32_t y,
                                    const uint8_t *data, size_t len) {
    if (!s) return;
    if (len > UINT32_MAX || len > SIZE_MAX - 9 - 13) {
        s->failed = 1;
        return;
    }
    if (!cvm_pages_record(s, 5, 13 + len)) return;
    s->data[s->len++] = (uint8_t)kind;
    cvm_pages_u32(s, x);
    cvm_pages_u32(s, y);
    cvm_pages_u32(s, (uint32_t)len);
    if (len) memcpy(s->data + s->len, data, len);
    s->len += len;
}

static inline void cvm_page_end(CvmPageStream *s) {
    cvm_pages_record(s, 4, 0);
}
