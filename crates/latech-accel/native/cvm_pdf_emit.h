#pragma once
#include "cvm_pages.h"
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

#define CVM_PDF_HEADER "%PDF-1.7\n%Latech CVM\n%\xE2\xE3\xCF\xD3\n"

extern uint64_t latech_accel_zlib(const uint8_t *, size_t, uint8_t *, size_t, uint8_t);

typedef struct {
    const char *const *dirs;
    size_t dir_count;
    uint8_t compression;
    void *index;
    int (*indexed_open)(void *, const char *, char *, size_t);
} CvmPdfOptions;

typedef struct {
    uint8_t *data;
    size_t len, pages, fonts;
} CvmPdfDocument;

static void cvm_pdf_free(CvmPdfDocument *doc) {
    free(doc->data);
    *doc = (CvmPdfDocument){};
}

typedef CvmPageStream PdfBuffer;

static void pdf_append(PdfBuffer *b, const void *p, size_t n) {
    if (!n || !cvm_pages_reserve(b, n)) return;
    memcpy(b->data + b->len, p, n);
    b->len += n;
}

static void pdf_put(PdfBuffer *b, const char *s) {
    pdf_append(b, s, strlen(s));
}

__attribute__((format(printf, 2, 3)))
static void pdf_printf(PdfBuffer *b, const char *fmt, ...) {
    if (!cvm_pages_reserve(b, 128)) return;
    va_list ap;
    va_start(ap, fmt);
    int n = vsnprintf((char *)b->data + b->len, b->cap - b->len, fmt, ap);
    va_end(ap);
    if (n < 0) {
        b->failed = 1;
        return;
    }
    if ((size_t)n >= b->cap - b->len) {
        if (!cvm_pages_reserve(b, (size_t)n + 1)) return;
        va_start(ap, fmt);
        vsnprintf((char *)b->data + b->len, b->cap - b->len, fmt, ap);
        va_end(ap);
    }
    b->len += n;
}

static void pdf_hex(PdfBuffer *b, uint8_t byte) {
    static const char digits[] = "0123456789ABCDEF";
    if (!cvm_pages_reserve(b, 2)) return;
    b->data[b->len++] = digits[byte >> 4];
    b->data[b->len++] = digits[byte & 15];
}

static void pdf_decimal(PdfBuffer *b, int64_t value, int scale) {
    if (value < 0) {
        pdf_put(b, "-");
        value = -value;
    }
    pdf_printf(b, "%lld", (long long)(value / scale));
    int fraction = (int)(value % scale);
    if (!fraction) return;
    pdf_put(b, ".");
    while (fraction) {
        scale /= 10;
        char digit = '0' + fraction / scale;
        pdf_append(b, &digit, 1);
        fraction %= scale;
    }
}

static uint32_t pdf_le32(const uint8_t *p) {
    return p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static unsigned pdf_be16(const uint8_t *p) {
    return ((unsigned)p[0] << 8) | p[1];
}

typedef struct {
    char name[128], program[256], vector[128], encoding[256];
} PdfBinding;

typedef struct {
    char name[256];
    PdfBinding binding;
    int32_t first_size;
    int32_t widths[256];
    uint8_t present[256], used[256];
    size_t id, attribute_size;
    const uint8_t *attributes;
    bool auto_unicode, picture_encoding;
    bool suppress[256];
    struct PdfPicture *picture;
} PdfFont;

enum { PDF_MAX_FONTS = 1024 };

typedef struct {
    uint8_t bits[PDF_MAX_FONTS / 8];
} PdfFontSet;

typedef struct {
    PdfFontSet fonts;
    size_t offset;
} PdfFontRef;

typedef struct {
    const uint8_t *begin;
    size_t id;
} PdfFormVariant;

typedef struct {
    PdfFormVariant *variant;
    size_t offset;
} PdfFormRef;

typedef struct {
    CvmPdfOptions options;
    PdfBuffer out;
    size_t *offsets;
    size_t capacity, pages, fonts, base;
    struct PdfControls *controls;
    bool annotations[8192], forms[8192];
    uint8_t images[8192];
    PdfFormVariant *variants;
    PdfBuffer form_refs;
    struct {
        const uint8_t *name;
        size_t length, size;
    } attributes[1024];
    size_t attribute_count;
    CvmGlyph *const *glyphs;
    PdfFont *font;
    char *map;
    PdfBuffer map_entries;
    uint32_t map_heads[CVM_GLYPH_BUCKETS];
    PdfFontSet first_fonts;
    bool have_first_fonts;
    PdfBuffer objects;
    PdfBuffer font_refs;
    char *error;
    size_t error_cap;
} PdfWriter;

__attribute__((format(printf, 2, 3)))
static int pdf_error(PdfWriter *pdf, const char *fmt, ...) {
    if (pdf->error && pdf->error_cap) {
        va_list ap;
        va_start(ap, fmt);
        vsnprintf(pdf->error, pdf->error_cap, fmt, ap);
        va_end(ap);
    }
    return 0;
}

static void pdf_object(PdfWriter *pdf, size_t id) {
    if (pdf->out.failed) return;
    if (id >= pdf->capacity) {
        size_t cap = id + 16 + id / 2;
        size_t *offsets = realloc(pdf->offsets, cap * sizeof *offsets);
        if (!offsets) {
            pdf->out.failed = 1;
            return;
        }
        pdf->offsets = offsets;
        pdf->capacity = cap;
    }
    pdf->offsets[id] = pdf->out.len;
    pdf_printf(&pdf->out, "%zu 0 obj\n", id);
}

static int pdf_stream(PdfWriter *pdf, size_t id, const uint8_t *data, size_t len, const char *fields) {
    PdfBuffer *out = &pdf->out;
    uint8_t *compressed = NULL;
    if (pdf->options.compression && len) {
        if (len > UINT32_MAX) return pdf_error(pdf, "PDF stream is too large to compress");
        size_t bound = len + len / 8 + 16;
        compressed = malloc(bound);
        size_t z = compressed ? latech_accel_zlib(data, len, compressed, bound, pdf->options.compression) : 0;
        if (!z || z > bound) {
            free(compressed);
            return pdf_error(pdf, "cannot compress PDF stream");
        }
        data = compressed;
        len = z;
    }
    pdf_object(pdf, id);
    pdf_printf(out, "<< /Length %zu%s%s >>\nstream\n", len, fields, compressed ? " /Filter /FlateDecode" : "");
    pdf_append(out, data, len);
    pdf_put(out, "\nendstream\nendobj\n");
    free(compressed);
    return !out->failed || pdf_error(pdf, "out of memory writing PDF stream");
}

static uint8_t *pdf_read_file(int fd, size_t *len, size_t limit) {
    struct stat st;
    if (fstat(fd, &st) || !S_ISREG(st.st_mode) || st.st_size <= 0 || (uint64_t)st.st_size > limit) {
        close(fd);
        return NULL;
    }
    *len = st.st_size;
    uint8_t *bytes = malloc(*len + 1);
    size_t used = 0;
    while (bytes && used < *len) {
        ssize_t got = read(fd, bytes + used, *len - used);
        if (got < 0 && errno == EINTR) continue;
        if (got <= 0) break;
        used += (size_t)got;
    }
    close(fd);
    if (used != *len) {
        free(bytes);
        return NULL;
    }
    bytes[used] = 0;
    return bytes;
}

static int pdf_indexed_fd(PdfWriter *pdf, const char *name) {
    char path[4096];
    return pdf->options.indexed_open(pdf->options.index, name, path, sizeof path);
}

static uint8_t *pdf_font_file(PdfWriter *pdf, const char *name, const char *ext, size_t *len) {
    char path[4096];
    int fd = -1;
    for (size_t i = 0; i < pdf->options.dir_count; i++) {
        const char *dir = pdf->options.dirs[i];
        if (!dir || snprintf(path, sizeof path, "%s/%s.%s", dir, name, ext) >= (int)sizeof path) continue;
        fd = open(path, O_RDONLY | O_NONBLOCK);
        if (fd >= 0) break;
    }
    if (fd < 0 && pdf->options.indexed_open && snprintf(path, sizeof path, "%s.%s", name, ext) < (int)sizeof path)
        fd = pdf_indexed_fd(pdf, path);
    uint8_t *bytes = fd < 0 ? NULL : pdf_read_file(fd, len, UINT32_MAX);
    if (!bytes) pdf_error(pdf, "cannot read %s.%s from the font search path", name, ext);
    return bytes;
}

static int pdf_tfm(PdfFont *font, const uint8_t *p, size_t n) {
    if (n < 32) return 0;
    unsigned lf = pdf_be16(p), lh = pdf_be16(p + 2), bc = pdf_be16(p + 4), ec = pdf_be16(p + 6);
    unsigned nw = pdf_be16(p + 8);
    if (4 * lf > n || lh < 2 || bc > ec || ec > 255 || !nw) return 0;
    unsigned words = 6 + lh + (ec - bc + 1);
    for (unsigned i = 4; i < 12; i++) words += pdf_be16(p + 2 * i);
    if (words != lf) return 0;
    if (lh >= 12)
        font->picture_encoding = (p[32] == 12 && !memcmp(p + 33, "LaTeX circle", 12)) ||
                                 (p[32] == 10 && !memcmp(p + 33, "LaTeX line", 10));
    const uint8_t *info = p + 4 * (6 + lh);
    const uint8_t *width = info + 4 * (ec - bc + 1);
    for (unsigned ch = bc; ch <= ec; ch++) {
        unsigned index = info[4 * (ch - bc)];
        if (index >= nw) return 0;
        if (!index) continue;
        const uint8_t *v = width + 4 * index;
        if (v[0] != 0 && v[0] != 255) return 0;
        font->widths[ch] = (int32_t)((pdf_be16(v) << 16) | pdf_be16(v + 2));
        font->present[ch] = 1;
    }
    return 1;
}

static int pdf_prepare_font(PdfWriter *pdf, const CvmPageStream *stream, PdfFont *font);

static size_t pdf_font(PdfWriter *pdf, const CvmPageStream *stream, const uint8_t *name, size_t n, int32_t size) {
    if (n > 4 && !memcmp(name + n - 4, ".tfm", 4)) n -= 4;
    if (!n || n >= sizeof pdf->font->name || memchr(name, 0, n) || memchr(name, '/', n) || memchr(name, '\\', n))
        return pdf_error(pdf, "invalid font name in page stream");
    for (size_t i = 0; i < pdf->fonts; i++) {
        if (!strncmp(pdf->font[i].name, (const char *)name, n) && !pdf->font[i].name[n]) return i + 1;
    }
    if (pdf->fonts >= PDF_MAX_FONTS) return pdf_error(pdf, "too many fonts in page stream");
    PdfFont *fonts = realloc(pdf->font, (pdf->fonts + 1) * sizeof *fonts);
    if (!fonts) return pdf_error(pdf, "cannot allocate PDF font metrics");
    pdf->font = fonts;
    PdfFont *font = &fonts[pdf->fonts];
    *font = (PdfFont){.first_size = size};
    memcpy(font->name, name, n);
    size_t len;
    uint8_t *tfm = pdf_font_file(pdf, font->name, "tfm", &len);
    if (!tfm) return 0;
    int ok = pdf_tfm(font, tfm, len);
    free(tfm);
    if (!ok) return pdf_error(pdf, "invalid TFM metrics for %s", font->name);
    pdf->fonts++;
    return pdf_prepare_font(pdf, stream, font) ? pdf->fonts : 0;
}

// TeX discards low bits before scaling large fonts. Widths are signed
// fix_words (2^-20 em), with negative values rounded toward minus infinity.
static int64_t pdf_advance(int32_t width, int32_t size) {
    unsigned shift = 0;
    while (size >= 8388608) {
        size /= 2;
        shift++;
    }
    int64_t product = (int64_t)width * size;
    int64_t divisor = 1 << (20 - shift);
    return (product - (product < 0 ? divisor - 1 : 0)) / divisor;
}

enum {
    PDF_HUNDRED_BP = 6578176,
    PDF_POINT_SP = (PDF_HUNDRED_BP + 50) / 100,
    PDF_MIN_STEP = (PDF_HUNDRED_BP + 50000) / 100000
};

// Match NativeTextRun in latech-pdf. Keep the point represented by the
// printed operand, including TeX's truncation of the signed residual.
static int64_t pdf_ratio(int64_t value, int64_t divisor, int scale, int64_t *position) {
    int64_t num = value * scale;
    int64_t units = (num + (value < 0 ? -divisor / 2 : divisor / 2)) / divisor;
    if (position) *position += value - (num - units * divisor) / scale;
    return units;
}

typedef struct {
    int64_t line_x, line_y, next_x;
    size_t font;
    int64_t size;
    bool array_open, suppress;
    int expansion;
} PdfText;

static void pdf_flush_text(PdfBuffer *b, PdfText *text) {
    if (text->array_open) pdf_put(b, text->suppress ? ">] TJ\nEMC\n" : ">] TJ\n");
    text->array_open = false;
}

static void pdf_end_text(PdfBuffer *b, PdfText *text) {
    pdf_flush_text(b, text);
    if (text->font) pdf_put(b, "ET\n");
    *text = (PdfText){};
}

static int64_t pdf_distance(int64_t distance, int64_t font, int scale, int expansion, int64_t *pos) {
    if (!expansion) return pdf_ratio(distance, font, scale, pos);
    int factor = 1000 + expansion;
    int64_t natural = pdf_ratio(distance, factor, 1000, NULL);
    int64_t units = pdf_ratio(natural, font, scale, NULL);
    int64_t represented = pdf_ratio(units, scale, font, NULL);
    *pos += pdf_ratio(represented, 1000, factor, NULL);
    return units;
}

static int pdf_glyph(PdfWriter *pdf, PdfBuffer *b, PdfText *t, size_t id, int32_t size,
                     uint8_t ch, int64_t x, int64_t y, int expansion, bool suppress) {
    PdfFont *font = &pdf->font[id - 1];
    if (!font->present[ch]) return pdf_error(pdf, "no width for character %u in %s.tfm", ch, font->name);
    font->used[ch] = 1;
    int64_t font_sp = 0;
    int64_t printed = pdf_ratio(size, PDF_HUNDRED_BP, 1000000, &font_sp);
    if (!printed || !font_sp) return pdf_error(pdf, "font size rounds to zero");
    int64_t dy = y - t->line_y;
    int64_t adjust = -pdf_distance(x - t->next_x, font_sp, 1000, expansion, &t->next_x);
    if (!t->font || t->expansion != expansion || llabs(dy) >= PDF_MIN_STEP || llabs(adjust) >= 32768) {
        pdf_flush_text(b, t);
        if (!t->font) pdf_put(b, "BT\n");
        bool absolute = expansion || t->expansion;
        if (absolute) {
            t->line_x = t->line_y = 0;
            dy = y;
            pdf_decimal(b, 1000 + expansion, 1000);
            pdf_put(b, " 0 0 1 ");
        }
        t->expansion = expansion;
        int64_t dx = pdf_ratio(x - t->line_x, PDF_HUNDRED_BP, 100000, &t->line_x);
        int64_t vertical = absolute || llabs(dy) >= PDF_MIN_STEP ? pdf_ratio(dy, PDF_HUNDRED_BP, 100000, &t->line_y) : 0;
        pdf_decimal(b, dx, 1000);
        pdf_put(b, " ");
        pdf_decimal(b, vertical, 1000);
        pdf_put(b, absolute ? " Tm\n" : " Td\n");
        t->next_x = t->line_x;
        t->font = 0;
        adjust = 0;
    }
    int64_t advance = pdf_advance(font->widths[ch], size);
    if (expansion) advance = pdf_ratio(advance, 1000, 1000 + expansion, NULL);
    pdf_distance(advance, font_sp, 10000, expansion, &t->next_x);
    if (t->font != id || t->size != printed) {
        pdf_flush_text(b, t);
        pdf_printf(b, "/F%zu ", id);
        pdf_decimal(b, printed, 10000);
        pdf_put(b, " Tf\n");
        t->font = id;
        t->size = printed;
    }
    if (t->array_open && t->suppress != suppress) pdf_flush_text(b, t);
    if (!t->array_open) {
        t->suppress = suppress;
        if (t->suppress) pdf_put(b, "/Span << /ActualText () >> BDC\n");
        pdf_put(b, "[");
        if (adjust) pdf_printf(b, "%lld", (long long)adjust);
        pdf_put(b, "<");
        t->array_open = true;
    } else if (adjust) {
        pdf_printf(b, ">%lld<", (long long)adjust);
    }
    pdf_hex(b, ch);
    return 1;
}

static void pdf_image_scale(PdfBuffer *b, int32_t sp) {
    pdf_decimal(b, pdf_ratio(sp, PDF_HUNDRED_BP, 1000000, NULL), 10000);
}
static void pdf_bp(PdfBuffer *b, int64_t sp) {
    pdf_decimal(b, pdf_ratio(sp, PDF_HUNDRED_BP, 100000, NULL), 1000);
}

typedef struct {
    int64_t x, y;
} PdfOrigin;

// Positioned literals change the origin until the next positioned literal
// or text object. Both page and direct literals inherit the current origin.
static void pdf_move_origin(PdfBuffer *b, PdfOrigin *origin, int64_t x, int64_t y) {
    int64_t dx = pdf_ratio(x - origin->x, PDF_HUNDRED_BP, 100000, &origin->x);
    int64_t dy = pdf_ratio(y - origin->y, PDF_HUNDRED_BP, 100000, &origin->y);
    if (!dx && !dy) return;
    pdf_put(b, "1 0 0 1 ");
    pdf_decimal(b, dx, 1000);
    pdf_put(b, " ");
    pdf_decimal(b, dy, 1000);
    pdf_put(b, " cm\n");
}

static void pdf_rule(PdfBuffer *b, int64_t x, int64_t y, int64_t width, int64_t height) {
    // At or below one big point, a stroke preserves even a rounded hairline.
    int horizontal = height <= PDF_POINT_SP;
    if (horizontal || width <= PDF_POINT_SP) {
        pdf_put(b, "q\n1 0 0 1 ");
        pdf_bp(b, horizontal ? x : x + (width + 1) / 2);
        pdf_put(b, " ");
        pdf_bp(b, horizontal ? y + (height + 1) / 2 : y);
        pdf_put(b, " cm\n[] 0 d 0 J ");
        pdf_bp(b, horizontal ? height : width);
        pdf_put(b, " w 0 0 m ");
        pdf_bp(b, horizontal ? width : 0);
        pdf_put(b, " ");
        pdf_bp(b, horizontal ? 0 : height);
        pdf_put(b, " l S\nQ\n");
    } else {
        pdf_bp(b, x);
        pdf_put(b, " ");
        pdf_bp(b, y);
        pdf_put(b, " ");
        pdf_bp(b, width);
        pdf_put(b, " ");
        pdf_bp(b, height);
        pdf_put(b, " re f\n");
    }
}

typedef struct {
    size_t lengths[3];
    char name[128], glyph[256][128];
    double bbox[4], italic;
    int fixed;
} PdfType1;

// Strip the PFB record headers in place. The three PDF lengths describe the
// clear prefix, binary eexec payload and clear trailer, in that order.
static int pdf_pfb_segments(PdfType1 *f, uint8_t *data, size_t n) {
    size_t at = 0, out = 0;
    unsigned segment = 0;
    while (n - at >= 2 && data[at] == 0x80) {
        uint8_t type = data[at + 1];
        at += 2;
        if (type == 3) return at == n && f->lengths[0] && f->lengths[1];
        if ((type != 1 && type != 2) || n - at < 4) return 0;
        size_t length = pdf_le32(data + at);
        at += 4;
        if (length > n - at) return 0;
        if (type == 2 && segment == 2) return 0;
        if (type == 2) segment = 1;
        else if (segment == 1) segment = 2;
        memmove(data + out, data + at, length);
        f->lengths[segment] += length;
        out += length;
        at += length;
    }
    return 0;
}

typedef struct {
    const uint8_t *p, *end;
    char token[128];
} PdfPostScript;

static int pdf_token(PdfPostScript *ps) {
    const uint8_t *p = ps->p;
    const uint8_t *end = ps->end;
    for (;;) {
        while (p < end && *p <= 32) p++;
        if (p == end) return 0;
        if (*p == '%') {
            while (p < end && *p != '\n' && *p != '\r') p++;
        } else if (*p == '(') {
            size_t depth = 1;
            p++;
            while (p < end && depth) {
                uint8_t ch = *p++;
                if (ch == '\\' && p < end) p++;
                else if (ch == '(') depth++;
                else if (ch == ')') depth--;
            }
        } else break;
    }
    const uint8_t *start = p++;
    if (!strchr("[]{}<>", *start)) {
        while (p < end && *p > 32 && !strchr("()[]{}<>/%", *p)) p++;
    }
    size_t len = p - start;
    if (len >= sizeof ps->token) return 0;
    memcpy(ps->token, start, len);
    ps->token[len] = 0;
    ps->p = p;
    return 1;
}

static int pdf_ps_number(PdfPostScript *ps, double *value) {
    if (!pdf_token(ps)) return 0;
    char *tail;
    *value = strtod(ps->token, &tail);
    return !*tail && *value >= -1000000 && *value <= 1000000;
}

// StandardEncoding slots also used by latech.core.type1_program.standard_name.
static const char *const pdf_standard[256] = {
    [32] = "space", "exclam", "quotedbl", "numbersign", "dollar", "percent", "ampersand", "quoteright",
    "parenleft", "parenright", "asterisk", "plus", "comma", "hyphen", "period", "slash", "zero", "one",
    "two", "three", "four", "five", "six", "seven", "eight", "nine", "colon", "semicolon", "less", "equal",
    "greater", "question", "at", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O",
    "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "bracketleft", "backslash", "bracketright",
    "asciicircum", "underscore", "quoteleft", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l",
    "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z", "braceleft", "bar", "braceright",
    "asciitilde", [161] = "exclamdown", "cent", "sterling", "fraction", "yen", "florin", "section",
    "currency", "quotesingle", "quotedblleft", "guillemotleft", "guilsinglleft", "guilsinglright", "fi",
    "fl", [177] = "endash", "dagger", "daggerdbl", "periodcentered", [182] = "paragraph", "bullet",
    "quotesinglbase", "quotedblbase", "quotedblright", "guillemotright", "ellipsis", "perthousand",
    [191] = "questiondown", [193] = "grave", "acute", "circumflex", "tilde", "macron", "breve", "dotaccent",
    "dieresis", [202] = "ring", "cedilla", [205] = "hungarumlaut", "ogonek", "caron", "emdash", [225] = "AE",
    [227] = "ordfeminine", [232] = "Lslash", "Oslash", "OE", "ordmasculine", [241] = "ae",
    [245] = "dotlessi", [248] = "lslash", "oslash", "oe", "germandbls",
};

static int pdf_encoding(PdfPostScript *ps, PdfType1 *f) {
    if (!pdf_token(ps)) return 0;
    const char *token = ps->token;
    if (!strcmp(token, "StandardEncoding")) {
        for (int i = 0; i < 256; i++)
            if (pdf_standard[i]) strcpy(f->glyph[i], pdf_standard[i]);
        return 1;
    }
    if (!strcmp(token, "[")) {
        int i = 0;
        while (pdf_token(ps)) {
            if (!strcmp(token, "]")) return 1;
            if (i == 256 || token[0] != '/') return 0;
            strcpy(f->glyph[i++], token + 1);
        }
        return 0;
    }
    if (strcmp(token, "256") || !pdf_token(ps) || strcmp(token, "array")) return 0;
    while (pdf_token(ps)) {
        if (!strcmp(token, "def")) return 1;
        if (strcmp(token, "dup")) continue;
        if (!pdf_token(ps)) return 0;
        char *tail;
        long code = strtol(token, &tail, 10);
        if (*tail || code < 0 || code > 255 || !pdf_token(ps) || token[0] != '/') return 0;
        strcpy(f->glyph[code], token + 1);
        if (!pdf_token(ps) || strcmp(token, "put")) return 0;
    }
    return 0;
}

#include "cvm_type1.h"

static int pdf_pfb(PdfType1 *f, uint8_t *bytes, size_t n) {
    if (!pdf_pfb_segments(f, bytes, n)) return 0;
    PdfPostScript ps = {.p = bytes, .end = bytes + f->lengths[0]};
    const char *token = ps.token;
    int encoding = 0, bbox = 0;
    while (pdf_token(&ps)) {
        if (!strcmp(token, "/FontName")) {
            if (!pdf_token(&ps) || token[0] != '/') return 0;
            strcpy(f->name, token + 1);
        } else if (!strcmp(token, "/FontBBox")) {
            if (!pdf_token(&ps) || (strcmp(token, "{") && strcmp(token, "["))) return 0;
            for (int i = 0; i < 4; i++) if (!pdf_ps_number(&ps, &f->bbox[i])) return 0;
            bbox = 1;
        } else if (!strcmp(token, "/ItalicAngle")) {
            if (!pdf_ps_number(&ps, &f->italic)) return 0;
        } else if (!strcmp(token, "/isFixedPitch")) {
            if (!pdf_token(&ps)) return 0;
            f->fixed = !strcmp(token, "true");
        } else if (!strcmp(token, "/Encoding")) {
            if (encoding || !pdf_encoding(&ps, f)) return 0;
            encoding = 1;
        } else if (!strcmp(token, "eexec")) {
            return *f->name && encoding && bbox;
        }
    }
    return 0;
}

// The original sorted Adobe Glyph List includes its license and is embedded
// at compile time. Look up whole names, including multi-scalar destinations.
static int pdf_agl(const char *name, char hex[32]) {
    static const char agl[] = {
#embed "../../../assets/fonts/adobe-glyph-list/glyphlist.txt" suffix(,)
        0
    };
    const char *lo = agl, *hi = agl + sizeof agl - 1;
    while (*lo == '#') lo = strchr(lo, '\n') + 1;
    while (lo < hi) {
        const char *row = lo + (hi - lo) / 2;
        while (row > lo && row[-1] != '\n') row--;
        if (*row == '#') {
            hi = row;
            continue;
        }
        const char *sep = strchr(row, ';');
        size_t n = sep - row;
        int cmp = strncmp(name, row, n);
        if (cmp < 0) hi = row;
        else if (cmp > 0 || name[n]) lo = strchr(sep, '\n') + 1;
        else {
            size_t k = 0;
            for (const char *p = sep + 1; *p != '\n'; p++) {
                if (*p != ' ') hex[k++] = *p;
            }
            hex[k] = 0;
            return 1;
        }
    }
    return 0;
}

#include "cvm_pdf_ams.h"

typedef enum { PDF_GENERIC, PDF_PICTURE, PDF_MSAM, PDF_MSBM } PdfUnicodeKind;

static bool pdf_ams_design(const char *size) {
    return (size[0] >= '5' && size[0] <= '9' && !size[1]) || !strcmp(size, "10");
}

static PdfUnicodeKind pdf_unicode_kind(const char *face) {
    if (!strcmp(face, "LCIRCLE10") || !strcmp(face, "LCIRCLEW10") ||
        !strcmp(face, "LINE10") || !strcmp(face, "LINEW10")) return PDF_PICTURE;
    if (!strncmp(face, "MSAM", 4) && pdf_ams_design(face + 4)) return PDF_MSAM;
    if (!strncmp(face, "MSBM", 4) && pdf_ams_design(face + 4)) return PDF_MSBM;
    return PDF_GENERIC;
}

static const char *pdf_builtin_unicode(PdfUnicodeKind kind, const char *name, char hex[32]) {
    if (kind == PDF_PICTURE && name[0] == 'a' && name[1] && !name[1 + strspn(name + 1, "0123456789")])
        return "";
    if (kind == PDF_MSAM || kind == PDF_MSBM) {
        const PdfAmsGlyph *glyph = kind == PDF_MSAM ? pdf_msam : pdf_msbm;
        for (; glyph->name; glyph++)
            if (!strcmp(name, glyph->name)) return glyph->hex;
    }

    // Match pdftex_text in latech-pdf, including decomposed ff/fi/fl ligatures.
    static const struct { const char *name, *hex; } special[] = {
        {"ff", "00660066"}, {"fi", "00660069"}, {"fl", "0066006C"},
        {"ffi", "006600660069"}, {"ffl", "00660066006C"}, {"dotlessj", "0237"},
        {"SS", "00530053"}, {"Germandbls", "00530053"}, {"cwm", "200C"}, {"compwordmark", "200C"},
        {"dblbracketleft", "27E6"}, {"dblbracketright", "27E7"}, {"interrobang", "203D"},
        {"visiblespace", "2423"}, {"suppress", "200C"},
        // Computer Modern names outside AGL, from latech-pdf/src/paint/computer_modern.blood.
        {"Ifractur", "2111"}, {"Rfractur", "211C"}, {"angbracketleft", "27E8"}, {"angbracketright", "27E9"},
        {"arrowbothv", "2195"}, {"arrowbt", "2193"}, {"arrowdblbothv", "21D5"}, {"arrowdblbt", "21D3"},
        {"arrowdbltp", "21D1"}, {"arrowhookleft", "21AA"}, {"arrowhookright", "21A9"},
        {"arrowleftbothalf", "21BD"}, {"arrowlefttophalf", "21BC"}, {"arrownortheast", "2197"},
        {"arrownorthwest", "2196"}, {"arrowrightbothalf", "21C1"}, {"arrowrighttophalf", "21C0"},
        {"arrowsoutheast", "2198"}, {"arrowsouthwest", "2199"}, {"arrowtp", "2191"},
        {"arrowvertexdbl", "20E6"}, {"bardbl", "2225"}, {"bracehtipdownleft", "23DF"},
        {"bracehtipdownright", "23DF"}, {"bracehtipupleft", "23DE"}, {"bracehtipupright", "23DE"},
        {"ceilingleft", "2308"}, {"ceilingright", "2309"}, {"circlecopyrt", "20DD"}, {"circledivide", "2298"},
        {"circledot", "2299"}, {"circledotdisplay", "2A00"}, {"circledottext", "2A00"},
        {"circleminus", "2296"}, {"circlemultiplydisplay", "2A02"}, {"circlemultiplytext", "2A02"},
        {"circleplusdisplay", "2A01"}, {"circleplustext", "2A01"}, {"contintegraldisplay", "222E"},
        {"contintegraltext", "222E"}, {"coproduct", "2A3F"}, {"coproductdisplay", "2210"},
        {"coproducttext", "2210"}, {"diamondmath", "22C4"}, {"epsilon1", "03F5"}, {"equivasymptotic", "224D"},
        {"flat", "266D"}, {"floorleft", "230A"}, {"floorright", "230B"}, {"follows", "227B"},
        {"followsequal", "2AB0"}, {"greatermuch", "226B"}, {"hatwide", "0302"}, {"hatwider", "0302"},
        {"hatwidest", "0302"}, {"integraldisplay", "222B"}, {"integraltext", "222B"},
        {"intersectiondisplay", "22C2"}, {"intersectionsq", "2293"}, {"intersectiontext", "22C2"},
        {"latticetop", "22A4"}, {"lessmuch", "226A"}, {"logicalanddisplay", "22C0"},
        {"logicalandtext", "22C0"}, {"logicalordisplay", "22C1"}, {"logicalortext", "22C1"},
        {"lscript", "2113"}, {"mapsto", "21A6"}, {"natural", "266E"}, {"negationslash", "0338"},
        {"owner", "220B"}, {"pi1", "03D6"}, {"precedesequal", "2AAF"}, {"prime", "2032"},
        {"productdisplay", "220F"}, {"producttext", "220F"}, {"radicalbt", "23B7"}, {"radicaltp", "231C"},
        {"radicalvertex", "20D3"}, {"rho1", "03F1"}, {"sharp", "266F"}, {"similarequal", "2243"},
        {"slurabove", "2322"}, {"slurbelow", "2323"}, {"star", "22C6"}, {"subsetsqequal", "2291"},
        {"summationdisplay", "2211"}, {"summationtext", "2211"}, {"supersetsqequal", "2292"}, {"tie", "2040"},
        {"tildewide", "0303"}, {"tildewider", "0303"}, {"tildewidest", "0303"}, {"triangle", "25B3"},
        {"trianglerightsld", "25B6"}, {"triangleinv", "25BD"}, {"triangleleft", "25C1"}, {"triangleright", "25B7"},
        {"turnstileleft", "22A2"}, {"turnstileright", "22A3"}, {"uniondisplay", "22C3"},
        {"unionmulti", "228E"}, {"unionmultidisplay", "2A04"}, {"unionmultitext", "2A04"},
        {"unionsq", "2294"}, {"unionsqdisplay", "2A06"}, {"unionsqtext", "2A06"}, {"uniontext", "22C3"},
        {"vector", "20D7"}, {"vextenddouble", "2016"}, {"vextendsingle", "007C"}, {"wreathproduct", "2240"},
    };
    char base[128];
    size_t len = strcspn(name, ".");
    if (!len || len >= sizeof base) return NULL;
    memcpy(base, name, len);
    base[len] = 0;
    const char *suffixes[] = {"big", "Big", "bigg", "Bigg", "oldstyle"};
    for (size_t i = 0; i < sizeof suffixes / sizeof *suffixes; i++) {
        size_t n = strlen(suffixes[i]);
        if (len > n && !strcmp(base + len - n, suffixes[i])) {
            base[len - n] = 0;
            break;
        }
    }
    for (size_t i = 0; i < sizeof special / sizeof *special; i++)
        if (!strcmp(base, special[i].name)) return special[i].hex;
    if (pdf_agl(base, hex)) return hex;
    if (!strncmp(base, "uni", 3)) {
        size_t n = strlen(base + 3);
        if (n && n < 32 && !(n % 4) && strspn(base + 3, "0123456789ABCDEF") == n) {
            strcpy(hex, base + 3);
            return hex;
        }
    }
    return NULL;
}

static const char *pdf_glyph_override(const PdfWriter *pdf, const char *name) {
    for (const CvmGlyph *g = pdf->glyphs[cvm_glyph_bucket(name)]; g; g = g->next) {
        if (strcmp(g->name, name)) continue;
        return g->name + strlen(name) + 1;
    }
    return NULL;
}

static const char *pdf_unicode(const PdfWriter *pdf, PdfUnicodeKind kind, const PdfFont *font,
                               const char *name, char hex[32]) {
    const char *tfm = font->name;
    const char *dest = NULL;
    char key[sizeof "tfm:/" + sizeof font->name + 128];
    if (pdf->glyphs) {
        snprintf(key, sizeof key, "tfm:%s/%.*s", tfm, (int)strcspn(name, "."), name);
        dest = pdf_glyph_override(pdf, key);
        if (dest && *dest) return dest;
    }
    // A stock TFM-specific entry also takes precedence over a generic job entry.
    if (!dest && kind == PDF_MSAM && !strcmp(name, "diamond") && !strncmp(tfm, "msam", 4) && pdf_ams_design(tfm + 4))
        return "2662";
    if (pdf->glyphs) {
        dest = pdf_glyph_override(pdf, strchr(key, '/') + 1);
        if (dest && *dest) return dest;
    }
    return pdf_builtin_unicode(kind, name, hex);
}

static int pdf_cmap(PdfWriter *pdf, const PdfType1 *f, const PdfFont *font, size_t id, PdfUnicodeKind kind) {
    PdfBuffer map = {};
    pdf_put(&map, "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n"
                  "/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n"
                  "/CMapName /LatechCVMUnicode def\n/CMapType 2 def\n"
                  "1 begincodespacerange\n<00> <FF>\nendcodespacerange\n");
    for (unsigned start = 0; start < 256; start += 100) {
        unsigned end = start + 100 < 256 ? start + 100 : 256;
        unsigned count = 0;
        for (unsigned i = start; i < end; i++) count += font->used[i];
        if (!count) continue;
        pdf_printf(&map, "%u beginbfchar\n", count);
        for (unsigned i = start; i < end; i++) {
            if (!font->used[i]) continue;
            char hex[32];
            const char *dest = pdf_unicode(pdf, kind, font, f->glyph[i], hex);
            if (!dest) {
                cvm_pages_free(&map);
                return pdf_error(pdf, "no Unicode mapping for %s slot %u /%s", font->name, i, f->glyph[i]);
            }
            pdf_printf(&map, "<%02X> <%s>\n", i, dest);
        }
        pdf_put(&map, "endbfchar\n");
    }
    pdf_put(&map, "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    int ok = map.failed ? pdf_error(pdf, "out of memory building ToUnicode")
                        : pdf_stream(pdf, id, map.data, map.len, "");
    cvm_pages_free(&map);
    return ok;
}

static void pdf_name(PdfBuffer *out, const char *name) {
    pdf_put(out, "/");
    for (const unsigned char *p = (const unsigned char *)name; *p; p++) {
        if (*p <= 32 || *p >= 127 || strchr("#%()<>[]{}/", *p)) {
            pdf_put(out, "#");
            pdf_hex(out, *p);
        } else pdf_append(out, p, 1);
    }
}

static bool pdf_has_extension(const char *file, const char *suffix) {
    const char *dot = strrchr(file, '.');
    return dot && dot != file && !strcmp(dot, suffix);
}

// The generated pdftex.map binds TFM names to Type 1 programs. Accept direct
// downloads and literal ReEncodeFont vectors, never arbitrary PostScript.
static bool pdf_map_entry(PdfFont *font, const char *entry) {
    PdfBinding *b = &font->binding;
    if (*b->program) return false;
    int end = 0;
    sscanf(entry, " %127s <%255[A-Za-z0-9_.-] %n", b->name, b->program, &end);
    if (!end) {
        sscanf(entry, " %127s \" %127[A-Za-z0-9_.-] ReEncodeFont \" <%255[A-Za-z0-9_.-] <%255[A-Za-z0-9_.-] %n",
               b->name, b->vector, b->encoding, b->program, &end);
        if (!end || !isalpha((unsigned char)b->vector[0]) || !pdf_has_extension(b->encoding, ".enc")) return false;
    }
    return !entry[end] && pdf_has_extension(b->program, ".pfb");
}

typedef struct {
    uint32_t offset, next;
} PdfMapEntry;

static int pdf_font_map(PdfWriter *pdf, PdfFont *font) {
    if (!pdf->options.indexed_open) return 1;
    if (pdf->fonts == 1) {
        int fd = pdf_indexed_fd(pdf, "pdftex.map");
        if (fd < 0) return 1;
        size_t size;
        pdf->map = (char *)pdf_read_file(fd, &size, 16 << 20);
        if (!pdf->map || memchr(pdf->map, 0, size)) return pdf_error(pdf, "cannot read pdftex.map");
        char *rest = pdf->map, *line;
        while ((line = strsep(&rest, "\n"))) {
            size_t n = strcspn(line, " \t\r");
            if (!n || n >= sizeof font->name || strchr("%;#*", *line)) continue;
            char separator = line[n];
            line[n] = 0;
            unsigned bucket = cvm_glyph_bucket(line);
            line[n] = separator;
            PdfMapEntry entry = {(uint32_t)(line - pdf->map), pdf->map_heads[bucket]};
            pdf_append(&pdf->map_entries, &entry, sizeof entry);
            if (pdf->map_entries.failed) return pdf_error(pdf, "cannot index pdftex.map");
            pdf->map_heads[bucket] = pdf->map_entries.len / sizeof entry;
        }
    }
    const PdfMapEntry *entries = (const PdfMapEntry *)pdf->map_entries.data;
    for (unsigned i = pdf->map_heads[cvm_glyph_bucket(font->name)]; i; i = entries[i - 1].next) {
        const char *line = pdf->map + entries[i - 1].offset;
        size_t n = strcspn(line, " \t\r");
        if (strncmp(line, font->name, n) || font->name[n]) continue;
        if (strlen(line) > 65535 || !pdf_map_entry(font, line + n))
            return pdf_error(pdf, "unsupported or duplicate pdftex.map entry for %s", font->name);
    }
    return 1;
}

static bool pdf_reencode(PdfWriter *pdf, const PdfBinding *binding, PdfType1 *f) {
    int fd = pdf_indexed_fd(pdf, binding->encoding);
    if (fd < 0) return false;
    size_t size;
    uint8_t *bytes = pdf_read_file(fd, &size, 1 << 20);
    if (!bytes) return false;
    PdfPostScript ps = {.p = bytes, .end = bytes + size};
    bool ok = pdf_token(&ps) && ps.token[0] == '/' && !strcmp(ps.token + 1, binding->vector) &&
              type1_word(&ps, "[");
    for (unsigned i = 0; ok && i < 256; i++) {
        ok = pdf_token(&ps) && ps.token[0] == '/' && ps.token[1];
        if (ok) strcpy(f->glyph[i], ps.token + 1);
    }
    ok = ok && type1_word(&ps, "]") && type1_word(&ps, "def") && !pdf_token(&ps);
    free(bytes);
    return ok;
}

// The first painted size selects the policy for a shared Type 1 resource.
// Resolve explicit maps before reserving an object for an automatic map.
static void pdf_font_policy(const PdfWriter *pdf, const CvmPageStream *stream, PdfFont *font) {
    font->auto_unicode = !stream->omit_auto_unicode;
    for (const CvmFontExclusion *f = stream->exclusions; f; f = f->next) {
        if (font->first_size == f->size && !strcmp(font->name, f->name)) {
            font->auto_unicode = false;
            break;
        }
    }
    for (size_t j = pdf->attribute_count; j; j--) {
        const uint8_t *name = pdf->attributes[j - 1].name;
        size_t len = pdf->attributes[j - 1].length;
        if (len != strlen(font->name) || memcmp(name, font->name, len)) continue;
        font->attributes = name + len;
        font->attribute_size = pdf->attributes[j - 1].size;
        if (memmem(font->attributes, font->attribute_size, "/ToUnicode", 10)) font->auto_unicode = false;
        break;
    }
}

static int pdf_load_type1(PdfWriter *pdf, const PdfFont *font, PdfType1 *f, uint8_t **data) {
    size_t n;
    const PdfBinding *binding = &font->binding;
    uint8_t *bytes;
    if (*binding->program) {
        int fd = pdf_indexed_fd(pdf, binding->program);
        if (fd < 0 || !(bytes = pdf_read_file(fd, &n, UINT32_MAX)))
            return pdf_error(pdf, "cannot read mapped font %s", binding->program);
    } else {
        bytes = pdf_font_file(pdf, font->name, "pfb", &n);
        if (!bytes) return 0;
    }
    if (!pdf_pfb(f, bytes, n) || (*binding->name && strcmp(f->name, binding->name))) {
        free(bytes);
        return pdf_error(pdf, "invalid or mismatched Type 1 program for %s", font->name);
    }
    if (*binding->encoding && !pdf_reencode(pdf, binding, f)) {
        free(bytes);
        return pdf_error(pdf, "invalid or missing encoding %s for %s", binding->encoding, font->name);
    }
    *data = bytes;
    return 1;
}

typedef struct PdfPicture {
    PdfType1 face;
    uint8_t *bytes;
} PdfPicture;

static int pdf_prepare_font(PdfWriter *pdf, const CvmPageStream *stream, PdfFont *font) {
    pdf_font_policy(pdf, stream, font);
    if (!pdf_font_map(pdf, font)) return 0;
    if (!font->auto_unicode) return 1;
    bool picture_font = *font->binding.name ? pdf_unicode_kind(font->binding.name) == PDF_PICTURE : font->picture_encoding;
    if (!picture_font) return 1;

    // Some readers fall back to the character code for empty CMap entries.
    // Use the same encoding and overrides as the final ToUnicode map.
    PdfPicture *picture = font->picture = calloc(1, sizeof *picture);
    if (!picture) return pdf_error(pdf, "cannot allocate picture font");
    if (!pdf_load_type1(pdf, font, &picture->face, &picture->bytes)) return 0;
    if (pdf_unicode_kind(picture->face.name) != PDF_PICTURE) return 1;
    for (unsigned i = 0; i < 256; i++) {
        if (!font->present[i]) continue;
        char hex[32];
        const char *dest = pdf_unicode(pdf, PDF_PICTURE, font, picture->face.glyph[i], hex);
        font->suppress[i] = dest && !*dest;
    }
    return 1;
}

static int pdf_embed(PdfWriter *pdf, const PdfFont *font) {
    size_t id = font->id;
    const PdfBinding *binding = &font->binding;
    PdfType1 f = {};
    uint8_t *bytes;
    if (font->picture) {
        f = font->picture->face;
        bytes = font->picture->bytes;
        font->picture->bytes = NULL;
    } else if (!pdf_load_type1(pdf, font, &f, &bytes)) return 0;
    PdfBuffer *out = &pdf->out;
    PdfUnicodeKind kind = pdf_unicode_kind(f.name);
    uint8_t *plain = malloc(f.lengths[1]);
    bool subset = plain && type1_subset(&f, font, bytes, plain);
    free(plain);
    // Overrides and disabled maps can bypass the usual glyph lookup. Only
    // a successful subset has already checked every referenced CharString.
    if (!subset && (pdf->glyphs || !font->auto_unicode)) {
        char hex[32];
        for (unsigned i = 0; i < 256; i++) {
            if (font->used[i] && !pdf_builtin_unicode(kind, f.glyph[i], hex)) {
                free(bytes);
                return pdf_error(pdf, "unverified Type 1 glyph for %s slot %u /%s", font->name, i, f.glyph[i]);
            }
        }
    }
    unsigned first = 0, last = 255;
    while (first < 255 && !font->used[first]) first++;
    while (last > first && !font->used[last]) last--;
    int64_t size = 0;
    pdf_ratio(font->first_size, PDF_HUNDRED_BP, 1000000, &size);
    pdf_object(pdf, id);
    pdf_put(out, "<< /Type /Font /Subtype /Type1 /BaseFont ");
    pdf_name(out, f.name);
    pdf_printf(out, " /FirstChar %u /LastChar %u /Widths [", first, last);
    for (unsigned c = first; c <= last; c++) {
        int64_t advance = font->used[c] ? pdf_advance(font->widths[c], font->first_size) : 0;
        pdf_decimal(out, pdf_ratio(advance, size, 10000, NULL), 10);
        pdf_put(out, " ");
    }
    pdf_printf(out, "] /FontDescriptor %zu 0 R", id + 1);
    if (*binding->encoding) {
        pdf_put(out, " /Encoding << /Type /Encoding /Differences [");
        for (unsigned c = first; c <= last; c++) {
            if (!font->used[c]) continue;
            if (c == first || !font->used[c - 1]) pdf_printf(out, " %u", c);
            pdf_name(out, f.glyph[c]);
        }
        pdf_put(out, "] >>");
    }
    if (font->attributes) {
        pdf_put(out, " ");
        pdf_append(out, font->attributes, font->attribute_size);
    }
    if (font->auto_unicode) pdf_printf(out, " /ToUnicode %zu 0 R", id + 3);
    pdf_put(out, " >>\nendobj\n");
    pdf_object(pdf, id + 1);
    pdf_put(out, "<< /Type /FontDescriptor /FontName ");
    pdf_name(out, f.name);
    int flags = 4 | f.fixed | (f.italic != 0 ? 64 : 0);
    pdf_printf(out, " /Flags %d /FontBBox [%.0f %.0f %.0f %.0f] /ItalicAngle %.4f"
                    " /Ascent %.0f /Descent %.0f /CapHeight %.0f /StemV 80 /FontFile %zu 0 R >>\nendobj\n",
               flags, f.bbox[0], f.bbox[1], f.bbox[2], f.bbox[3], f.italic, f.bbox[3], f.bbox[1], f.bbox[3], id + 2);
    char fields[128];
    size_t *len = f.lengths;
    snprintf(fields, sizeof fields, " /Length1 %zu /Length2 %zu /Length3 %zu", len[0], len[1], len[2]);
    int ok = pdf_stream(pdf, id + 2, bytes, len[0] + len[1] + len[2], fields);
    free(bytes);
    return ok && (!font->auto_unicode || pdf_cmap(pdf, &f, font, id + 3, kind));
}

#include "cvm_pdf_controls.h"

static void pdf_use_font(PdfFontSet *set, size_t id) {
    size_t i = id - 1;
    set->bits[i / 8] |= 1u << (i % 8);
}

// A literal selects a font with /Fn size Tf. A comment or the end of
// a literal can separate the name from its size in a later fragment.
static bool pdf_font_operand(const uint8_t *p, size_t len) {
    while (len && strchr("\t\n\f\r ", *p)) {
        p++;
        len--;
    }
    return !len || isdigit(*p) || strchr("+-.%", *p);
}

// Raw PDF can name fonts first painted on later pages. Escaped names
// may hide any /Fn, so keep the full dictionary for that scope.
static void pdf_raw_fonts(PdfFontSet *set, const uint8_t *p, size_t len, bool literal) {
    while (len) {
        const uint8_t *slash = memchr(p, '/', len);
        if (!slash) break;
        len -= slash + 1 - p;
        p = slash + 1;
        if (!len) break;
        if (*p == 'F') {
            p++;
            len--;
            if (len && *p == '0') continue;
            size_t id = 0;
            while (len && isdigit(*p) && id <= PDF_MAX_FONTS) {
                id = id * 10 + *p++ - '0';
                len--;
            }
            if (id && id <= PDF_MAX_FONTS && (!len || strchr("\t\n\f\r ()<>[]{}/%", *p)) &&
                (!literal || pdf_font_operand(p, len)))
                pdf_use_font(set, id);
        }
        if (len && *p == '#') {
            memset(set->bits, 0xff, sizeof set->bits);
            return;
        }
    }
}

static void pdf_font_ref(PdfWriter *pdf, const PdfFontSet *fonts) {
    PdfBuffer *out = &pdf->out;
    pdf_put(out, " /Font ");
    // Native forms precede the pages and can share the same dictionary.
    if (!pdf->have_first_fonts) {
        pdf->first_fonts = *fonts;
        pdf->have_first_fonts = true;
    }
    if (!memcmp(fonts, &pdf->first_fonts, sizeof *fonts)) {
        pdf_printf(out, "%zu 0 R", pdf->base - 1);
        return;
    }
    // Additional dictionaries follow the catalog objects. Reserve the ID
    // field now so filling it later won't move any cross-reference offsets.
    PdfFontRef ref = {*fonts, out->len};
    pdf_append(&pdf->font_refs, &ref, sizeof ref);
    pdf_printf(out, "%10d 0 R", 0);
}

static int pdf_font_order(const void *a, const void *b) {
    const PdfFontRef *x = a, *y = b;
    return memcmp(&x->fonts, &y->fonts, sizeof x->fonts);
}

static void pdf_font_dictionary(PdfWriter *pdf, size_t id, const PdfFontSet *fonts) {
    pdf_object(pdf, id);
    pdf_put(&pdf->out, "<<");
    for (size_t i = 0; i < pdf->fonts; i++) {
        if (fonts->bits[i / 8] & (1u << (i % 8)))
            pdf_printf(&pdf->out, " /F%zu %zu 0 R", i + 1, pdf->font[i].id);
    }
    pdf_put(&pdf->out, " >>\nendobj\n");
}

// Escaped names can reserve every bit before the final font count is
// known. Compare only the font IDs that will appear in the dictionary.
static void pdf_trim_fonts(PdfFontSet *set, size_t count) {
    size_t i = count / 8;
    if (count % 8) set->bits[i++] &= (1u << (count % 8)) - 1;
    memset(set->bits + i, 0, sizeof set->bits - i);
}

static int pdf_fill_ref(PdfWriter *pdf, size_t offset, size_t id) {
    char number[11];
    if (snprintf(number, sizeof number, "%10zu", id) != 10)
        return pdf_error(pdf, "too many PDF objects");
    memcpy(pdf->out.data + offset, number, 10);
    return 1;
}

static int pdf_extra_font_dictionaries(PdfWriter *pdf, size_t *count) {
    PdfFontRef *refs = (PdfFontRef *)pdf->font_refs.data;
    size_t n = pdf->font_refs.len / sizeof *refs;
    if (!n) return 1;
    pdf_trim_fonts(&pdf->first_fonts, pdf->fonts);
    for (size_t i = 0; i < n; i++) pdf_trim_fonts(&refs[i].fonts, pdf->fonts);
    if (n > 1) qsort(refs, n, sizeof *refs, pdf_font_order);
    size_t id = 0;
    for (size_t i = 0; i < n; i++) {
        if (!i || pdf_font_order(&refs[i - 1], &refs[i])) {
            id = pdf->base - 1;
            if (memcmp(&refs[i].fonts, &pdf->first_fonts, sizeof pdf->first_fonts)) {
                id = (*count)++;
                pdf_font_dictionary(pdf, id, &refs[i].fonts);
            }
        }
        if (!pdf_fill_ref(pdf, refs[i].offset, id)) return 0;
    }
    return 1;
}

typedef struct {
    const uint8_t *p, *end;
} PdfSlice;

typedef struct {
    size_t parens;
    bool hex;
} PdfLexer;

// Literal fragments end with a newline. A string can span several of them.
// Report its opening delimiter once, skipping all of its contents.
static int pdf_next_token(PdfLexer *lex, PdfSlice *input, PdfSlice *token) {
    const uint8_t *p = input->p, *end = input->end;
    while (p != end) {
        const uint8_t *start = p;
        int c = *p++;
        if (lex->parens) {
            if (c == '\\' && p != end) p++;
            else if (c == '(') lex->parens++;
            else if (c == ')') lex->parens--;
            continue;
        }
        if (lex->hex) {
            if (c == '>') lex->hex = false;
            continue;
        }
        if (strchr("\t\n\f\r ", c)) continue;
        if (c == '%') {
            while (p != end && *p != '\n' && *p != '\r') p++;
            continue;
        }
        if (c == '(') lex->parens = 1;
        else if ((c == '<' || c == '>') && p != end && *p == c) p++;
        else if (c == '<') {
            lex->hex = true;
            c = '(';
        } else if (c != '[' && c != ']') {
            while (p != end && !strchr("\t\n\f\r ()<>[]{}/%", *p)) p++;
        }
        *token = (PdfSlice){start, p};
        input->p = p;
        return c;
    }
    input->p = p;
    return 0;
}

static int pdf_name_char(PdfSlice *s) {
    int c = *s->p++;
    if (c != '#' || s->end - s->p < 2 || !isxdigit(s->p[0]) || !isxdigit(s->p[1])) return c;
    int a = *s->p++, b = *s->p++;
    return (isdigit(a) ? a - '0' : tolower(a) - 'a' + 10) * 16 +
           (isdigit(b) ? b - '0' : tolower(b) - 'a' + 10);
}

static bool pdf_name_equal(PdfSlice a, PdfSlice b) {
    while (a.p != a.end && b.p != b.end)
        if (pdf_name_char(&a) != pdf_name_char(&b)) return false;
    return a.p == a.end && b.p == b.end;
}

static const uint8_t pdf_actual[] = "/ActualText", pdf_properties[] = "/Properties";
#define PDF_KEY(name) (PdfSlice){name, name + sizeof(name) - 1}

// Resources and their /Properties entries may use indirect dictionaries.
// Follow a single dictionary key at a time, never an arbitrary object graph.
static PdfSlice pdf_property(PdfWriter *pdf, PdfSlice dict, PdfSlice key) {
    PdfLexer lex = {};
    PdfSlice token;
    size_t depth = 0;
    bool matched = false;
    int c;
    while ((c = pdf_next_token(&lex, &dict, &token))) {
        if (matched && (isdigit(c) || c == '+')) {
            size_t id = 0;
            if (c == '+') token.p++;
            while (token.p != token.end && isdigit(*token.p) && id < pdf->base)
                id = id * 10 + *token.p++ - '0';
            if (token.p != token.end || id < 3 || id - 3 >= pdf->objects.len / sizeof(PdfSlice)) break;
            if (pdf_next_token(&lex, &dict, &token) != '0' ||
                pdf_next_token(&lex, &dict, &token) != 'R') break;
            dict = ((PdfSlice *)pdf->objects.data)[id - 3];
            c = pdf_next_token(&lex, &dict, &token);
            if (!c) break;
        }
        if (matched && (c == '<' || c == '(')) return dict;
        if (c == '<' || c == '[') depth++;
        else if (c == '>' || c == ']') {
            if (!depth) break;
            depth--;
        }
        matched = !depth && c == '/' && pdf_name_equal(token, key);
    }
    return (PdfSlice){};
}

typedef struct {
    PdfLexer lex;
    PdfSlice resources, name;
    size_t depth, replacement, containers;
    bool key, actual;
} PdfMarks;

// Only the outermost replacement's closing EMC releases it. BMC, metadata
// dictionaries and named properties without replacement text remain transparent.
static void pdf_scan_marks(PdfWriter *pdf, PdfMarks *m, const uint8_t *p, size_t len) {
    PdfSlice input = {p, p + len}, token;
    int c;
    while ((c = pdf_next_token(&m->lex, &input, &token))) {
        bool key = m->key;
        m->key = false;
        if (c == '[' || c == '<') {
            if (!m->containers) {
                m->actual = false;
                m->name = (PdfSlice){};
            }
            m->containers++;
        } else if (c == ']' || c == '>') {
            if (m->containers) m->containers--;
        } else if (m->containers) {
            if (key && c == '(') m->actual = true;
            m->key = m->containers == 1 && c == '/' && pdf_name_equal(token, PDF_KEY(pdf_actual));
        } else {
            if (token.end - token.p == 3) {
                bool bdc = !memcmp(token.p, "BDC", 3);
                if (bdc || !memcmp(token.p, "BMC", 3)) {
                    m->depth++;
                    if (bdc && m->name.p && !m->replacement) {
                        PdfSlice props = pdf_property(pdf, m->resources, PDF_KEY(pdf_properties));
                        PdfSlice entry = pdf_property(pdf, props, m->name);
                        m->actual = pdf_property(pdf, entry, PDF_KEY(pdf_actual)).p != NULL;
                    }
                    if (bdc && m->actual && !m->replacement) m->replacement = m->depth;
                } else if (!memcmp(token.p, "EMC", 3) && m->depth) {
                    if (m->depth == m->replacement) m->replacement = 0;
                    m->depth--;
                }
            }
            m->actual = false;
            m->name = c == '/' ? token : (PdfSlice){};
        }
    }
}
#undef PDF_KEY

enum { PDF_IMAGE = 1, PDF_MARKED_FORM = 2 };

static void pdf_xobjects(PdfWriter *pdf) {
    bool has_images = false;
    for (size_t j = 3; j < pdf->base - 1; j++) {
        if (!pdf->images[j]) continue;
        if (!has_images) pdf_put(&pdf->out, " /XObject <<");
        has_images = true;
        if (pdf->images[j] & PDF_IMAGE) pdf_printf(&pdf->out, " /Im%zu %zu 0 R", j, j);
        if (pdf->images[j] & PDF_MARKED_FORM) {
            pdf_printf(&pdf->out, " /Marked%zu ", j);
            PdfFormRef ref = {&pdf->variants[j], pdf->out.len};
            pdf_append(&pdf->form_refs, &ref, sizeof ref);
            pdf_printf(&pdf->out, "%10d 0 R", 0);
        }
        pdf->images[j] = 0;
    }
    if (has_images) pdf_put(&pdf->out, " >>");
}

static int pdf_pages(PdfWriter *pdf, const CvmPageStream *stream, PdfBuffer *content,
                     const PdfFormVariant *variant) {
    if (!stream || stream->failed || !stream->data || stream->len <= 8)
        return pdf_error(pdf, "CVM did not produce a complete page stream");
    if (memcmp(stream->data, "LCVP", 4) || pdf_le32(stream->data + 4) != 1)
        return pdf_error(pdf, "unsupported CVM page stream version");
    const uint8_t *p = variant ? variant->begin : stream->data + 8;
    const uint8_t *end = stream->data + stream->len;
    PdfFontSet inherited = {};
    if (stream->has_raw_streams) memset(inherited.bits, 0xff, sizeof inherited.bits);
    while (p < end) {
        int32_t w = 0, h = 0;
        if (!variant) {
            if (*p++ != 1 || end - p < 8) return pdf_error(pdf, "expected page dimensions");
            w = (int32_t)pdf_le32(p);
            h = (int32_t)pdf_le32(p + 4);
            if (w <= 0 || h <= 0) return pdf_error(pdf, "nonpositive page dimensions");
            p += 8;
        }
        PdfMarks marks = {};
        bool needs_variant = false;
        PdfText text = {};
        PdfFontSet fonts = inherited;
        int expansion = 0;
        const uint8_t *form = NULL, *form_begin = NULL;
        uint32_t form_len = 0;
        int32_t page_height = h, form_width = 0;
        PdfOrigin origin = {};
        content->len = 0;
        while (p < end && *p != 4) {
            const uint8_t *record = p;
            uint8_t tag = *p++;
            if (tag == 2) {
                if (end - p < 2) return pdf_error(pdf, "missing glyph font name length");
                size_t len = p[0] + 256u * p[1];
                p += 2;
                if ((size_t)(end - p) < len + 13) return pdf_error(pdf, "truncated glyph record");
                int32_t size = (int32_t)pdf_le32(p + len);
                if (size <= 0 || size >= 134217728) return pdf_error(pdf, "invalid TeX font size");
                size_t font = pdf_font(pdf, stream, p, len, size);
                if (!font) return 0;
                if (text.font != font) pdf_use_font(&fonts, font);
                p += len + 4;
                int32_t x = (int32_t)pdf_le32(p + 1), y = (int32_t)pdf_le32(p + 5);
                if (!text.font && (origin.x || origin.y)) pdf_move_origin(content, &origin, 0, 0);
                bool suppress = pdf->font[font - 1].suppress[*p] && !marks.replacement && !variant;
                if (suppress) needs_variant = true;
                if (!pdf_glyph(pdf, content, &text, font, size, *p, x, (int64_t)h - y, expansion, suppress)) return 0;
                expansion = 0;
                p += 9;
            } else if (tag == 3) {
                if (end - p < 16) return pdf_error(pdf, "truncated rule record");
                int32_t x = (int32_t)pdf_le32(p), y = (int32_t)pdf_le32(p + 4);
                int32_t rw = (int32_t)pdf_le32(p + 8), rh = (int32_t)pdf_le32(p + 12);
                p += 16;
                if (rw <= 0 || rh <= 0) continue;
                pdf_end_text(content, &text);
                pdf_rule(content, x - origin.x, (int64_t)h - y - rh - origin.y, rw, rh);
            } else if (tag == 5) {
                if (end - p < 13) return pdf_error(pdf, "truncated special record");
                uint8_t kind = *p++;
                int32_t x = (int32_t)pdf_le32(p), y = (int32_t)pdf_le32(p + 4);
                uint32_t len = pdf_le32(p + 8);
                p += 12;
                if ((size_t)(end - p) < len) return pdf_error(pdf, "truncated special payload");
                if (kind == CVM_SPECIAL)
                    return pdf_error(pdf, "unsupported \\special on page %zu at (%d, %d) sp (%u bytes)",
                                     pdf->pages + 1, x, y, len);
                if (kind == CVM_EXPANSION) {
                    if (len || x <= -1000 || x > 1000 || p == end || *p != 2)
                        return pdf_error(pdf, "invalid glyph expansion");
                    expansion = x;
                    continue;
                }
                if (kind == CVM_FORM_BEGIN) {
                    if (form || (!variant && pdf->pages) || content->len || len < 4 || pdf_le32(p) > len - 4)
                        return pdf_error(pdf, "invalid form start");
                    form_begin = record;
                    form = p + 4;
                    form_len = len - 4;
                    size_t attributes = pdf_le32(p);
                    marks.resources = (PdfSlice){form + attributes, form + form_len};
                    form_width = x;
                    h = y;
                    p += len;
                    continue;
                }
                if (kind == CVM_FORM_END) {
                    if (!form || len || x < 3 || x >= 8192 || (!variant && !pdf->forms[x]))
                        return pdf_error(pdf, "invalid form end");
                    if (needs_variant) {
                        if (!pdf->variants) {
                            pdf->variants = calloc(pdf->base, sizeof *pdf->variants);
                            if (!pdf->variants) return pdf_error(pdf, "cannot store picture forms");
                        }
                        pdf->variants[x].begin = form_begin;
                    }
                    pdf->forms[x] = false;
                    pdf_end_text(content, &text);
                    if (content->failed) return pdf_error(pdf, "cannot build form");
                    PdfBuffer *out = &pdf->out;
                    pdf_object(pdf, variant ? variant->id : (size_t)x);
                    pdf_put(out, "<< /Type /XObject /Subtype /Form /BBox [0 0 ");
                    pdf_bp(out, form_width);
                    pdf_put(out, " ");
                    pdf_bp(out, h);
                    pdf_put(out, "] ");
                    uint32_t attr = pdf_le32(form - 4);
                    pdf_append(out, form, attr);
                    pdf_put(out, " /Resources <<");
                    pdf_raw_fonts(&fonts, form, attr, false);
                    pdf_raw_fonts(&fonts, form + attr, form_len - attr, false);
                    pdf_font_ref(pdf, &fonts);
                    fonts = inherited;
                    pdf_put(out, " ");
                    pdf_append(out, form + attr, form_len - attr);
                    pdf_xobjects(pdf);
                    pdf_printf(out, " >> /Length %zu >>\nstream\n", content->len);
                    pdf_append(out, content->data, content->len);
                    pdf_put(out, "\nendstream\nendobj\n");
                    if (variant) return !out->failed || pdf_error(pdf, "cannot write marked form");
                    content->len = 0;
                    marks = (PdfMarks){};
                    needs_variant = false;
                    origin = (PdfOrigin){};
                    h = page_height;
                    form = NULL;
                    continue;
                }
                if (kind == CVM_IMAGE || kind == CVM_FORM_REF) {
                    if (len != 12) return pdf_error(pdf, "invalid image reference");
                    uint32_t id = pdf_le32(p);
                    if (id < 3 || id >= pdf->base - 1) return pdf_error(pdf, "missing image");
                    bool marked = false;
                    if (kind == CVM_FORM_REF && pdf->variants && pdf->variants[id].begin) {
                        marked = variant || marks.replacement;
                        if (!marked) needs_variant = true;
                    }
                    pdf->images[id] |= marked ? PDF_MARKED_FORM : PDF_IMAGE;
                    pdf_end_text(content, &text);
                    pdf_put(content, "q ");
                    if (kind == CVM_IMAGE) {
                        pdf_image_scale(content, (int32_t)pdf_le32(p + 4));
                        pdf_put(content, " 0 0 ");
                        pdf_image_scale(content, (int32_t)pdf_le32(p + 8));
                    } else pdf_put(content, "1 0 0 1");
                    pdf_put(content, " ");
                    pdf_bp(content, (int64_t)x - origin.x);
                    pdf_put(content, " ");
                    pdf_bp(content, (int64_t)h - y - origin.y);
                    pdf_printf(content, " cm /%s%u Do Q\n", marked ? "Marked" : "Im", id);
                    p += len;
                    continue;
                }
                if (kind > CVM_LITERAL_PAGE) {
                    if (form) return pdf_error(pdf, "unsupported form control");
                    if (!pdf_control(pdf, kind, x, y, h, p, len)) return 0;
                    if (kind == CVM_OBJECT) {
                        // Explicit object IDs are consecutive, starting at 3.
                        PdfSlice raw = y == -1 ? (PdfSlice){p, p + len} : (PdfSlice){};
                        pdf_append(&pdf->objects, &raw, sizeof raw);
                        if (pdf->objects.failed) return pdf_error(pdf, "cannot store PDF object references");
                    }
                    if (kind == CVM_RESOURCES) {
                        PdfBuffer *r = &pdf->controls->resources;
                        marks.resources = (PdfSlice){r->data, r->data + r->len};
                    }
                    p += len;
                    continue;
                }
                if (kind == CVM_LITERAL_DIRECT) pdf_flush_text(content, &text);
                else pdf_end_text(content, &text);
                if (kind == CVM_LITERAL) pdf_move_origin(content, &origin, x, (int64_t)h - y);
                pdf_scan_marks(pdf, &marks, p, len);
                pdf_raw_fonts(&fonts, p, len, true);
                pdf_append(content, p, len);
                pdf_put(content, "\n");
                p += len;
            } else return pdf_error(pdf, "unexpected page record %u", tag);
        }
        if (p == end || form) return pdf_error(pdf, "unterminated page or form");
        p++;
        pdf_end_text(content, &text);
        if (content->failed) return pdf_error(pdf, "out of memory building page content");
        size_t id = pdf->base + 2 * pdf->pages++;
        pdf_object(pdf, id);
        pdf_put(&pdf->out, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ");
        pdf_bp(&pdf->out, w);
        pdf_put(&pdf->out, " ");
        pdf_bp(&pdf->out, h);
        PdfControls *c = pdf->controls;
        pdf_printf(&pdf->out, "] /Contents %zu 0 R /Resources <<", id + 1);
        pdf_raw_fonts(&fonts, c->resources.data, c->resources.len, false);
        pdf_raw_fonts(&fonts, c->page_attr.data, c->page_attr.len, false);
        pdf_raw_fonts(&fonts, c->pages_attr.data, c->pages_attr.len, false);
        pdf_font_ref(pdf, &fonts);
        pdf_append(&pdf->out, c->resources.data, c->resources.len);
        pdf_xobjects(pdf);
        pdf_put(&pdf->out, " >>");
        pdf_append(&pdf->out, c->page_attr.data, c->page_attr.len);
        if (c->links.len) {
            pdf_put(&pdf->out, " /Annots [");
            pdf_append(&pdf->out, c->links.data, c->links.len);
            pdf_put(&pdf->out, "]");
        }
        c->resources.len = c->page_attr.len = c->links.len = 0;
        pdf_put(&pdf->out, " >>\nendobj\n");
        if (!pdf_stream(pdf, id + 1, content->data, content->len, "")) return 0;
    }
    return 1;
}

// A form can be painted both inside and outside an authored replacement.
// Replay only requested variants, including child forms, after page IDs are fixed.
static int pdf_marked_forms(PdfWriter *pdf, const CvmPageStream *stream, PdfBuffer *content, size_t *count) {
    for (size_t i = 0; i < pdf->form_refs.len / sizeof(PdfFormRef); i++) {
        PdfFormRef ref = ((PdfFormRef *)pdf->form_refs.data)[i];
        if (!ref.variant->id) {
            ref.variant->id = (*count)++;
            if (!pdf_pages(pdf, stream, content, ref.variant)) return 0;
        }
        if (!pdf_fill_ref(pdf, ref.offset, ref.variant->id)) return 0;
    }
    return !pdf->form_refs.failed || pdf_error(pdf, "cannot store marked form references");
}

static int pdf_finish(PdfWriter *pdf, const CvmPageStream *stream, PdfBuffer *content) {
    PdfBuffer *out = &pdf->out;
    for (size_t i = 3; i < pdf->base - 1; i++)
        if (pdf->annotations[i] || pdf->forms[i]) return pdf_error(pdf, "missing object %zu", i);
    size_t count = pdf->base + 2 * pdf->pages;
    if (!pdf_marked_forms(pdf, stream, content, &count)) return 0;
    pdf_object(pdf, 2);
    pdf_printf(out, "<< /Type /Pages /Count %zu /Kids [", pdf->pages);
    for (size_t i = 0; i < pdf->pages; i++) pdf_printf(out, "%zu 0 R ", pdf->base + 2 * i);
    pdf_put(out, "]");
    pdf_append(out, pdf->controls->pages_attr.data, pdf->controls->pages_attr.len);
    pdf_put(out, " >>\nendobj\n");
    for (size_t i = 0; i < pdf->fonts; i++) {
        PdfFont *font = &pdf->font[i];
        font->id = count;
        count += font->auto_unicode ? 4 : 3;
    }
    pdf_font_dictionary(pdf, pdf->base - 1, &pdf->first_fonts);
    size_t info = 0;
    if (!pdf_catalog(pdf, &count, &info)) return 0;
    if (pdf->font_refs.failed || out->failed) return pdf_error(pdf, "cannot store PDF font references");
    if (!pdf_extra_font_dictionaries(pdf, &count)) return 0;
    for (size_t i = 0; i < pdf->fonts; i++) {
        if (!pdf_embed(pdf, &pdf->font[i])) return 0;
    }
    if (out->failed) return pdf_error(pdf, "out of memory writing PDF objects");
    size_t xref = out->len;
    if (xref > 9999999999ULL) return pdf_error(pdf, "PDF exceeds classic cross-reference limit");
    pdf_printf(out, "xref\n0 %zu\n0000000000 65535 f \n", count);
    for (size_t i = 1; i < count; i++) pdf_printf(out, "%010zu 00000 n \n", pdf->offsets[i]);
    pdf_printf(out, "trailer\n<< /Size %zu /Root 1 0 R", count);
    if (info) pdf_printf(out, " /Info %zu 0 R", info);
    pdf_printf(out, " >>\nstartxref\n%zu\n%%%%EOF\n", xref);
    return !out->failed || pdf_error(pdf, "out of memory writing cross-reference table");
}

static int cvm_pdf_emit(const CvmPageStream *stream, const CvmPdfOptions *options, CvmPdfDocument *doc,
                        char *error, size_t error_cap) {
    PdfControls controls = {};
    PdfWriter pdf = {.error = error, .error_cap = error_cap, .base = 4, .controls = &controls};
    if (!doc) return pdf_error(&pdf, "missing PDF destination");
    *doc = (CvmPdfDocument){};
    if (options) pdf.options = *options;
    if (stream) pdf.glyphs = stream->glyphs;
    if (pdf.options.dir_count && !pdf.options.dirs) return pdf_error(&pdf, "missing PDF font directories");
#if defined(__x86_64__)
    if (!__builtin_cpu_supports("avx2") || !__builtin_cpu_supports("bmi")) pdf.options.compression = 0;
#endif
    PdfBuffer content = {};
    pdf_put(&pdf.out, CVM_PDF_HEADER);
    int ok = pdf_pages(&pdf, stream, &content, NULL) && pdf_finish(&pdf, stream, &content);
    if (ok) *doc = (CvmPdfDocument){pdf.out.data, pdf.out.len, pdf.pages, pdf.fonts};
    else cvm_pages_free(&pdf.out);
    pdf_controls_free(&controls);
    free(pdf.offsets);
    free(pdf.variants);
    cvm_pages_free(&pdf.objects);
    cvm_pages_free(&pdf.form_refs);
    free(pdf.map);
    cvm_pages_free(&pdf.map_entries);
    for (size_t i = 0; i < pdf.fonts; i++) {
        if (!pdf.font[i].picture) continue;
        free(pdf.font[i].picture->bytes);
        free(pdf.font[i].picture);
    }
    free(pdf.font);
    cvm_pages_free(&pdf.font_refs);
    cvm_pages_free(&content);
    return ok;
}
