#pragma once
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define CVM_SHAPING_NONE UINT32_MAX

typedef struct {
    const Byte *info, *lig, *kern;
    T first, last, count;
    int boundary_char, boundary_program;
} CvmPairFont;

typedef struct {
    uint64_t exception;
    T next, child, weights;
    Byte code;
} CvmPatternNode;

typedef struct {
    CvmPatternNode *nodes;
    Byte *weights;
    T head, used, capacity, bytes, space;
} CvmPatterns;

typedef struct {
    CvmPairFont fonts[FONTS];
    CvmPatterns languages[256];
    T *blocks, capacity;
} CvmShaping;

static CvmShaping *cvm_shaping_get(VM *v) {
    if (!v->shaping) {
        v->shaping = calloc(1, sizeof(CvmShaping));
        if (!v->shaping) fail(v, CAPACITY);
    }
    return v->shaping;
}

static void cvm_shaping_free(VM *v) {
    CvmShaping *s = v->shaping;
    if (!s) return;
    for (int i = 0; i < 256; i++) {
        free(s->languages[i].nodes);
        free(s->languages[i].weights);
    }
    free(s->blocks);
    free(s);
    v->shaping = NULL;
}

static bool cvm_pair_glyph(const CvmPairFont *t, T code) {
    return code >= t->first && code <= t->last && t->info[4 * (code - t->first)];
}

static void cvm_pair_load(VM *v, CvmPairFont *t, T id) {
    Typeface *font = &v->font[id];
    Image *m = v->im;
    if (!font->name || font->name >= m->used) fail(v, FILE_ERROR);
    const T *name = m->pool + font->name;
    if (*name >= 4096 || (*name + 3) / 4 >= m->used - font->name) fail(v, FILE_ERROR);
    CvmFile file = lookup(v, (const Byte *)(name + 1), *name, ".tfm");
    if (!file.data || file.size < 32) fail(v, FILE_ERROR);
    const Byte *p = file.data;
    T len = be16(p), lh = be16(p + 2), bc = be16(p + 4), ec = be16(p + 6);
    T nw = be16(p + 8), nh = be16(p + 10), nd = be16(p + 12), ni = be16(p + 14);
    T nl = be16(p + 16), nk = be16(p + 18), ne = be16(p + 20), np = be16(p + 22);
    if (len * 4 > file.size || lh < 2 || ec > 255 || bc > ec + 1 || !nw || !nh || !nd || !ni ||
        len != 6 + lh + (ec + 1 - bc) + nw + nh + nd + ni + nl + nk + ne + np ||
        be32(p + 28) / 16 < 65536 || font->size <= 0 || font->size >= 134217728)
        fail(v, FILE_ERROR);
    t->info = p + (6 + lh) * 4;
    t->lig = t->info + (ec + 1 - bc + nw + nh + nd + ni) * 4;
    t->kern = t->lig + nl * 4;
    t->first = bc;
    t->last = ec;
    t->count = nl;
    t->boundary_char = t->boundary_program = -1;
    for (T i = 0; i < nl; i++) {
        const Byte *q = t->lig + 4 * i;
        if (q[0] > 128) {
            T target = be16(q + 2);
            if (target >= nl) fail(v, FILE_ERROR);
            if (q[0] == 255 && !i) t->boundary_char = q[1];
            if (q[0] == 255 && i + 1 == nl) t->boundary_program = target;
        } else {
            if (q[1] != t->boundary_char && !cvm_pair_glyph(t, q[1])) fail(v, FILE_ERROR);
            if (q[2] < 128 ? !cvm_pair_glyph(t, q[3]) : be16(q + 2) - 32768 >= nk) fail(v, FILE_ERROR);
            if (q[0] < 128 && i + q[0] + 1 >= nl) fail(v, FILE_ERROR);
        }
    }
}

// One TFM instruction. A ligature returns 1 and its code, a kern returns 2 and scaled points.
static int cvm_pair(VM *v, T id, T left, T right, int32_t *value) {
    if (!id || id >= FONTS || id > v->im->nfonts) return 0;
    CvmPairFont *t = &cvm_shaping_get(v)->fonts[id];
    if (!t->info) cvm_pair_load(v, t, id);
    if (!t->count) return 0;
    T i;
    if (left == 256 || left >= CS) {
        if (t->boundary_program < 0) return 0;
        i = t->boundary_program;
    } else {
        left &= 255;
        if (!cvm_pair_glyph(t, left)) return 0;
        const Byte *info = t->info + 4 * (left - t->first);
        if ((info[2] & 3) != 1) return 0;
        i = info[3];
        if (i >= t->count) fail(v, FILE_ERROR);
        const Byte *first = t->lig + 4 * i;
        if (first[0] > 128) i = be16(first + 2);
    }
    if (right == 256 || right >= CS) {
        if (t->boundary_char < 0) return 0;
        right = t->boundary_char;
    } else {
        right &= 255;
        if (!cvm_pair_glyph(t, right)) return 0;
    }
    for (;;) {
        const Byte *q = t->lig + 4 * i;
        if (q[0] <= 128 && q[1] == right) {
            if (q[2] < 128) {
                // Only a simple replacement can be expressed by the pair API.
                if (q[2] != 0) fail(v, UNSUPPORTED);
                *value = q[3];
                return 1;
            }
            T k = be16(q + 2) - 32768;
            *value = scaled(v, be32(t->kern + 4 * k), v->font[id].size);
            return 2;
        }
        if (q[0] >= 128) return 0;
        i += q[0] + 1;
    }
}

static void *cvm_pattern_reserve(VM *v, void *data, T *capacity, T need, size_t stride) {
    if (need <= *capacity) return data;
    T n = *capacity ? *capacity : 16;
    while (n < need) {
        if (n > UINT32_MAX / 2) fail(v, CAPACITY);
        n *= 2;
    }
    if (n > SIZE_MAX / stride) fail(v, CAPACITY);
    void *p = realloc(data, n * stride);
    if (!p) fail(v, CAPACITY);
    *capacity = n;
    return p;
}

static T cvm_pattern_child(const CvmPatterns *p, T node, Byte code) {
    for (T i = p->nodes[node].child; i; i = p->nodes[i].next)
        if (p->nodes[i].code == code) return i;
    return 0;
}

static void cvm_pattern_add(VM *v, CvmPatterns *p, const Byte *letters, T n, const Byte *digits,
                            uint64_t exception) {
    // All byte values, including the boundary dot, have a direct first transition.
    T used = p->used ? p->used : 257;
    p->nodes = cvm_pattern_reserve(v, p->nodes, &p->capacity, used + n, sizeof *p->nodes);
    if (!p->used) {
        memset(p->nodes, 0, used * sizeof *p->nodes);
        p->used = used;
    }
    T node = 1 + letters[0];
    for (T i = 1; i < n; i++) {
        T child = cvm_pattern_child(p, node, letters[i]);
        if (!child) {
            child = p->used++;
            p->nodes[child] = (CvmPatternNode){.code = letters[i], .next = p->nodes[node].child};
            p->nodes[node].child = child;
        }
        node = child;
    }
    if (exception) {
        p->nodes[node].exception = exception;
    } else {
        if (!p->nodes[node].weights) {
            p->weights = cvm_pattern_reserve(v, p->weights, &p->space, p->bytes + n + 1, 1);
            p->nodes[node].weights = p->bytes + 1;
            p->bytes += n + 1;
        }
        memcpy(p->weights + (p->nodes[node].weights - 1), digits, n + 1);
    }
}

static void cvm_pattern_parse(VM *v, CvmPatterns *p, const T *tokens, T count, bool exceptions) {
    Byte letters[63], digits[64] = {};
    T n = 0;
    bool digit = false;
    // Bit zero distinguishes an unhyphenated exception from no exception.
    uint64_t mask = exceptions ? 1 : 0;
    for (T i = 0; i <= count; i++) {
        T token = i < count ? tokens[i] : SP;
        if (token >= CS || cat(token) == 10 || cat(token) == 1 || cat(token) == 2) {
            if (n && (!exceptions || n > 1)) cvm_pattern_add(v, p, letters, n, digits, mask);
            memset(digits, 0, sizeof digits);
            n = 0;
            digit = false;
            mask = exceptions ? 1 : 0;
            continue;
        }
        if (n == 63) continue;
        Byte c = token & 255;
        if (exceptions && c == '-') {
            mask |= UINT64_C(1) << n;
        } else if (!exceptions && !digit && c >= '0' && c <= '9') {
            digits[n] = c - '0';
            digit = true;
        } else {
            Byte code = v->im->eq[LC + c].val;
            if (!exceptions && c == '.') code = 0;
            else if (!code) continue;
            letters[n++] = code;
            digit = false;
        }
    }
}

static T cvm_pattern_language(T lang) {
    return lang < 256 ? lang : 0;
}

static CvmPatterns *cvm_patterns(VM *v, T lang) {
    CvmShaping *s = cvm_shaping_get(v);
    CvmPatterns *p = &s->languages[lang];
    Image *m = v->im;
    T count = 0, limit = m->used / 5;
    // Blocks are prepended. Replay only new definitions, oldest first, for this language.
    for (T id = m->patterns; id != p->head; id = m->pool[id + 2]) {
        if (!limit-- || !id || id >= m->used || m->used - id < 5 || m->pool[id] < 3 ||
            m->pool[id] > m->used - id - 2)
            fail(v, FILE_ERROR);
        if (m->pool[id + 3] > 1 || cvm_pattern_language(m->pool[id + 4]) != lang) continue;
        s->blocks = cvm_pattern_reserve(v, s->blocks, &s->capacity, count + 1, sizeof *s->blocks);
        s->blocks[count++] = id;
    }
    while (count) {
        const T *block = m->pool + s->blocks[--count];
        cvm_pattern_parse(v, p, block + 5, block[0] - 3, block[3] == 1);
    }
    p->head = m->patterns;
    return p;
}

static uint64_t cvm_hyphens(VM *v, const Byte *word, T len) {
    if (!word || len < 2 || len > 63 || !v->im->patterns) return 0;
    const Eq *params = v->im->eq + PARAM;
    T left = params[13].val > 0 ? params[13].val : 1;
    T right = params[14].val > 0 ? params[14].val : 1;
    if (left + right > len) return 0;
    Byte letters[65] = {};
    for (T i = 0; i < len; i++) {
        Byte code = v->im->eq[LC + word[i]].val;
        if (!code || (!i && code != word[i] && params[47].val <= 0)) return 0;
        letters[i + 1] = code;
    }
    const CvmPatterns *p = cvm_patterns(v, cvm_pattern_language(params[12].val));
    if (!p->used) return 0;
    T node = 1 + letters[1];
    for (T i = 2; i <= len && node; i++) node = cvm_pattern_child(p, node, letters[i]);
    T last = len - right;
    if (node && p->nodes[node].exception)
        return p->nodes[node].exception & (UINT64_MAX << left) & ((UINT64_C(1) << (last + 1)) - 1);

    Byte scores[66] = {};
    for (T start = 0; start <= last + 1; start++) {
        node = 1 + letters[start];
        for (T i = start; node; i++) {
            T offset = p->nodes[node].weights;
            if (offset) {
                const Byte *digits = p->weights + (offset - 1);
                for (T k = 0; k <= i - start + 1; k++)
                    if (digits[k] > scores[start + k]) scores[start + k] = digits[k];
            }
            if (i == len + 1) break;
            node = cvm_pattern_child(p, node, letters[i + 1]);
        }
    }
    uint64_t mask = 0;
    for (T i = left; i <= last; i++)
        if (scores[i + 1] & 1) mask |= UINT64_C(1) << i;
    return mask;
}
