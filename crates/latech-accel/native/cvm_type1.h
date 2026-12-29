// Adobe Type 1 section 7. The private dictionary and its binary strings
// use the same recurrence. Preserve all subroutine indices and hint bytes.
static void type1_codec(uint8_t *dst, const uint8_t *src, size_t n, bool encode) {
    uint16_t state = 55665;
    for (size_t i = 0; i < n; i++) {
        uint8_t b = src[i];
        dst[i] = b ^ (state >> 8);
        state = (state + (encode ? dst[i] : b)) * 52845u + 22719u;
    }
}

static bool type1_word(PdfPostScript *ps, const char *word) {
    return pdf_token(ps) && !strcmp(ps->token, word);
}

static int type1_count(PdfPostScript *ps) {
    if (!pdf_token(ps)) return -1;
    char *end;
    long n = strtol(ps->token, &end, 10);
    return *end || n < 0 || n > 65535 ? -1 : (int)n;
}

typedef struct {
    const char *read, *put, *define;
    int len_iv;
} Type1Binary;

static bool type1_cm_super_aliases(PdfPostScript *ps) {
    static const char *const words[] = {
        "{", "string", "currentfile", "exch", "readstring", "pop", "}", "executeonly", "def",
        "/|-", "{", "noaccess", "def", "}", "executeonly", "def",
        "/|", "{", "noaccess", "put", "}", "executeonly", "def",
    };
    for (size_t i = 0; i < sizeof words / sizeof *words; i++)
        if (!type1_word(ps, words[i])) return false;
    return true;
}

// A seac in any retained program can refer to an unencoded component.
// Skip operand bytes so an embedded 12,6 in a number doesn't force fallback.
static bool type1_binary(PdfPostScript *ps, Type1Binary binary, const char *op, bool retained) {
    int len = type1_count(ps);
    if (len <= binary.len_iv || !type1_word(ps, binary.read) ||
        ps->end - ps->p <= len || *ps->p++ != ' ') return false;
    if (retained) {
        uint16_t state = 4330;
        int skip = binary.len_iv;
        bool escape = false;
        for (int i = 0; i < len; i++) {
            uint8_t b = ps->p[i], plain = b ^ (state >> 8);
            state = (state + b) * 52845u + 22719u;
            if (skip) skip--;
            else if (escape) {
                if (plain == 6) return false;
                escape = false;
            } else if (plain == 12) escape = true;
            else if (plain >= 247) skip = plain == 255 ? 4 : 1;
        }
        if (skip || escape) return false;
    }
    ps->p += len;
    return type1_word(ps, op);
}

static void type1_remove_id(uint8_t *data, size_t n) {
    PdfPostScript ps = {.p = data, .end = data + n};
    while (pdf_token(&ps)) {
        if (strcmp(ps.token, "/UniqueID")) continue;
        uint8_t *start = (uint8_t *)ps.p - 9;
        if (pdf_token(&ps) && type1_word(&ps, "def")) memset(start, ' ', ps.p - start);
    }
}

// ReEncodeFont can move a glyph or give it several codes. Match the names
// kept in CharStrings, including every alias in the original encoding.
static size_t type1_compact_encoding(uint8_t *bytes, size_t n, const PdfType1 *f, const PdfFont *font) {
    PdfPostScript ps = {.p = bytes, .end = bytes + n};
    while (pdf_token(&ps) && strcmp(ps.token, "/Encoding")) {}
    static const char *const init[] = {
        "256", "array", "0", "1", "255", "{", "1", "index", "exch", "/.notdef", "put", "}", "for",
    };
    for (const uint8_t *p = ps.p; p < ps.end; p++)
        if (*p == '(' || *p == '%' || (*p < 32 && *p != '\n' && *p != '\r' && *p != '\t')) return n;
    for (size_t i = 0; i < sizeof init / sizeof *init; i++)
        if (!type1_word(&ps, init[i])) return n;

    struct { const uint8_t *start, *end; } rows[256];
    uint8_t *dst = (uint8_t *)ps.p;
    size_t count = 0;
    int previous = -1;
    const uint8_t *start = ps.p;
    while (type1_word(&ps, "dup")) {
        int code = type1_count(&ps);
        if (code <= previous || code > 255 || !pdf_token(&ps) || ps.token[0] != '/' || !ps.token[1]) return n;
        previous = code;
        bool keep = !strcmp(ps.token, "/.notdef");
        for (unsigned c = 0; c < 256 && !keep; c++)
            keep = font->used[c] && !strcmp(f->glyph[c], ps.token + 1);
        if (!type1_word(&ps, "put")) return n;
        if (keep) {
            rows[count].start = start;
            rows[count++].end = ps.p;
        }
        start = ps.p;
    }
    if (strcmp(ps.token, "readonly") || !type1_word(&ps, "def") || !type1_word(&ps, "currentdict") ||
        !type1_word(&ps, "end") || !type1_word(&ps, "currentfile") || !type1_word(&ps, "eexec") ||
        ps.end - ps.p != 1 || *ps.p != '\n') return n;
    for (size_t i = 0; i < count; i++) {
        size_t len = rows[i].end - rows[i].start;
        memmove(dst, rows[i].start, len);
        dst += len;
    }
    memmove(dst, start, ps.end - start);
    return n - (start - dst);
}

static bool type1_subset(PdfType1 *f, const PdfFont *font, uint8_t *bytes, uint8_t *plain) {
    size_t *len = f->lengths;
    if (len[1] < 4 || strlen(f->name) + 7 >= sizeof f->name) return false;
    type1_codec(plain, bytes + len[0], len[1], false);
    PdfPostScript ps = {.p = plain + 4, .end = plain + len[1]};
    Type1Binary binary = {"RD", "NP", "ND", 4};
    while (pdf_token(&ps)) {
        if (!strcmp(ps.token, "/CharStrings")) return false;
        if (!strcmp(ps.token, "/-|")) {
            if (!type1_cm_super_aliases(&ps)) return false;
            binary = (Type1Binary){"-|", "|", "|-", binary.len_iv};
        } else if (!strcmp(ps.token, "/lenIV")) {
            if (!binary.len_iv || !type1_word(&ps, "0") || !type1_word(&ps, "def")) return false;
            binary.len_iv = 0;
        }
        if (!strcmp(ps.token, "/Subrs")) break;
    }
    size_t private_prefix = ps.p - plain;
    int subrs = type1_count(&ps);
    if (subrs < 0 || !type1_word(&ps, "array")) return false;
    for (int i = 0; i < subrs; i++)
        if (!type1_word(&ps, "dup") || type1_count(&ps) != i || !type1_binary(&ps, binary, binary.put, true)) return false;
    if (!type1_word(&ps, binary.define) || !type1_word(&ps, "2") || !type1_word(&ps, "index") ||
        !type1_word(&ps, "/CharStrings")) return false;
    int glyphs = type1_count(&ps);
    if (glyphs < 1 || glyphs > 1024 || !type1_word(&ps, "dict") ||
        !type1_word(&ps, "dup") || !type1_word(&ps, "begin")) return false;
    uint8_t *dst = (uint8_t *)ps.p;
    bool found[256] = {}, notdef = false;
    uint32_t hash = 2166136261u;
    for (const char *p = f->name; *p; p++) hash = (hash ^ (uint8_t)*p) * 16777619u;
    for (int i = 0; i < glyphs; i++) {
        const uint8_t *start = ps.p;
        if (!pdf_token(&ps) || ps.token[0] != '/') return false;
        bool keep = !strcmp(ps.token, "/.notdef");
        notdef |= keep;
        for (unsigned c = 0; c < 256; c++)
            if (font->used[c] && !strcmp(f->glyph[c], ps.token + 1)) found[c] = keep = true;
        if (keep)
            for (const char *p = ps.token; *p; p++) hash = (hash ^ (uint8_t)*p) * 16777619u;
        if (!type1_binary(&ps, binary, binary.define, keep)) return false;
        if (keep) {
            memmove(dst, start, ps.p - start);
            dst += ps.p - start;
        }
    }
    for (unsigned c = 0; c < 256; c++)
        if (font->used[c] && !found[c]) return false;
    const uint8_t *tail = ps.p;
    if (!notdef || !type1_word(&ps, "end") || !type1_word(&ps, "end") || tail - dst <= 7) return false;
    memmove(dst, tail, ps.end - tail);
    PdfPostScript clear = {.p = bytes, .end = bytes + len[0]};
    while (pdf_token(&clear) && strcmp(clear.token, "/FontName")) {}
    if (!pdf_token(&clear) || clear.token[0] != '/' || strcmp(clear.token + 1, f->name)) return false;
    uint8_t *name = (uint8_t *)clear.p - strlen(f->name);
    type1_remove_id(bytes, len[0]);
    type1_remove_id(plain + 4, private_prefix - 4);
    memmove(name + 7, name, bytes + len[0] - name);
    memmove(f->name + 7, f->name, strlen(f->name) + 1);
    for (int i = 0; i < 6; i++, hash /= 26) name[i] = f->name[i] = 'A' + hash % 26;
    name[6] = f->name[6] = '+';
    size_t trailer = len[0] + len[1];
    len[0] = type1_compact_encoding(bytes, len[0] + 7, f, font);
    len[1] -= tail - dst;
    type1_codec(bytes + len[0], plain, len[1], true);
    memmove(bytes + len[0] + len[1], bytes + trailer, len[2]);
    return true;
}
