static T reserve_words(VM *v, T words) {
    T id = v->im->used;
    if (words > v->capacity - id) fail(v, CAPACITY);
    v->im->used += words;
    return id;
}
static T record(VM *v, const void *p, T size) {
    T id = reserve_words(v, (size + 3) / 4);
    memcpy(v->im->pool + id, p, size);
    return id;
}
static T bounded(VM *v, T limit) {
    T n = number(v);
    if (n >= limit) fail(v, BAD);
    return n;
}
static T font_id(VM *v) {
    Eq e = meaning(v, skip(v));
    if (e.op == SelectFont) return e.val;
    if (e.op == Font) return v->im->eq[CURRENT_FONT].val;
    if (e.op == Family) return v->im->eq[FAMILY + e.val + bounded(v, 16)].val;
    fail(v, BAD);
}
static int32_t *font_code(VM *, int);
static int32_t *font_param(VM *v, Eq e) {
    if (e.val >= 3) return font_code(v, e.val - 3);
    T i = e.val ? 0 : bounded(v, 262144);
    Typeface *f = &v->font[font_id(v)];
    if (e.val) return e.val == 1 ? &f->hyphen : &f->skew;
    if (!i) fail(v, BAD);
    if (i > 64) {
        T *pool = v->im->pool;
        if (!f->pages) {
            f->pages = reserve_words(v, 1024);
            memset(pool + f->pages, 0, 4096);
        }
        T *page = pool + f->pages + i / 256;
        if (!*page) {
            *page = reserve_words(v, 256);
            memset(pool + *page, 0, 1024);
        }
        return (int32_t *)(pool + *page + i % 256);
    }
    return &f->param[i];
}
static T be16(const Byte *p) {
    return (p[0] << 8) | p[1];
}
static int32_t be32(const Byte *p) {
    return (be16(p) << 16) | be16(p + 2);
}
static int32_t scaled(VM *v, int32_t fix, int32_t size) {
    if (fix < -16777216 || fix >= 16777216) fail(v, FILE_ERROR);
    int alpha = 16;
    while (size >= 8388608) {
        size /= 2;
        alpha *= 2;
    }
    if (alpha > 256) fail(v, ARITH);
    int x = ((fix & 255) * size / 256 + ((fix >> 8) & 255) * size) / 256 + ((fix >> 16) & 255) * size;
    return x / (256 / alpha) - (fix < 0 ? alpha * size : 0);
}
static int32_t dimension(VM *);
static T filename(VM *);
static CvmFile lookup(VM *, const Byte *, T, const char *);
static void points(VM *, int64_t);
static void font_name(VM *v, T id) {
    Typeface *f = &v->font[id];
    if (!id) {
        text(v, "nullfont");
        return;
    }
    T *name = v->im->pool + f->name;
    bytes(v, name + 1, *name);
    if (f->size != f->design) {
        text(v, " at ");
        points(v, f->size);
    }
}
static void load_font(VM *v, bool global) {
    T key = target(v);
    set(v, key, (Eq){.op = Relax}, global);
    equals(v);
    T n = filename(v);
    Byte name[4096];
    memcpy(name, v->buf + v->nb, n);
    if (n > 4 && !memcmp(name + n - 4, ".tfm", 4)) n -= 4;
    int32_t at = 0, factor = 1000;
    if (keyword(v, "at"))
        at = dimension(v);
    else if (keyword(v, "scaled"))
        factor = bounded(v, 32769);
    CvmFile file = lookup(v, name, n, ".tfm");
    if (!file.data || file.size < 32) fail(v, FILE_ERROR);
    const Byte *p = file.data;
    T len = be16(p), lh = be16(p + 2), bc = be16(p + 4), ec = be16(p + 6), nc = ec + 1 - bc;
    T nw = be16(p + 8), nh = be16(p + 10), nd = be16(p + 12), ni = be16(p + 14), np = be16(p + 22);
    if (len * 4 > file.size || lh < 2 || ec > 255 || bc > ec + 1 || !nw || !nh || !nd || !ni ||
        len != 6 + lh + nc + nw + nh + nd + ni + be16(p + 16) + be16(p + 18) + be16(p + 20) + np)
        fail(v, FILE_ERROR);
    int32_t design = be32(p + 28) / 16;
    if (design < 65536) fail(v, FILE_ERROR);
    int32_t size = at ? at : checked(v, ((int64_t)design * factor + 500) / 1000);
    if (size <= 0 || size >= 134217728) fail(v, ARITH);
    Image *m = v->im;
    T id;
    for (id = 1; id <= m->nfonts; id++) {
        T *s = m->pool + v->font[id].name;
        if (size == v->font[id].size && n == *s && !memcmp(s + 1, name, n)) break;
    }
    if (id > m->nfonts) {
        if (id >= FONTS) fail(v, CAPACITY);
        m->nfonts = id;
        Typeface *f = &v->font[id];
        f->name = reserve_words(v, 1 + (n + 3) / 4);
        m->pool[f->name] = n;
        memcpy(m->pool + f->name + 1, name, n);
        f->size = size;
        f->design = design;
        f->first = bc;
        f->last = ec;
        f->cs = CS + key;
        f->hyphen = m->eq[PARAM + 2].val;
        f->skew = m->eq[PARAM + 3].val;
        f->metrics = reserve_words(v, nc * 5);
        const Byte *info = p + (6 + lh) * 4, *table = info + nc * 4;
        for (T i = 0; i < nc; i++, info += 4) {
            T *dst = m->pool + f->metrics + i * 5;
            T w = info[0], h = info[1] >> 4, d = info[1] & 15, it = info[2] >> 2;
            if (w >= nw || h >= nh || d >= nd || it >= ni) fail(v, FILE_ERROR);
            dst[0] = w;
            dst[1] = scaled(v, be32(table + 4 * w), size);
            dst[2] = scaled(v, be32(table + 4 * (nw + h)), size);
            dst[3] = scaled(v, be32(table + 4 * (nw + nh + d)), size);
            dst[4] = scaled(v, be32(table + 4 * (nw + nh + nd + it)), size);
        }
        for (T i = 1; i <= np && i <= 64; i++) {
            int32_t x = be32(p + 4 * (len - np + i - 1));
            f->param[i] = i == 1 ? x >> 4 : scaled(v, x, size);
        }
    }
    set(v, key, (Eq){.op = SelectFont, .val = id}, global);
}
static const T *glyph(VM *v, T id, T c) {
    Typeface *f = &v->font[id];
    if (!id || c < f->first || c > f->last) return NULL;
    T *p = v->im->pool + f->metrics + (c - f->first) * 5;
    return p[0] ? p + 1 : NULL;
}
static BoxSize layout_size(VM *, T);
static BoxSize box_at(VM *v, T slot) {
    if (v->layout && v->im->eq[slot].val < 0) return layout_size(v, slot);
    T id = v->im->eq[slot].val;
    BoxSize box = {};
    if (id) memcpy(&box, v->im->pool + id, sizeof box);
    return box;
}
static void add_box(VM *v, BoxSize b) {
    if (!v->box_depth) {
        v->last_box = b;
        if (b.kind) v->last_type = b.kind + 1;
        return;
    }
    BoxSize *dst = &v->boxes[v->box_depth - 1].box;
    int32_t *d = dst->dim, *x = b.dim;
    if (dst->kind == 1) {
        d[0] = checked(v, (int64_t)d[0] + x[0]);
        if (x[1] > d[1]) d[1] = x[1];
        if (x[2] > d[2]) d[2] = x[2];
    } else {
        if (x[0] > d[0]) d[0] = x[0];
        d[1] = checked(v, (int64_t)d[1] + d[2] + x[1]);
        d[2] = x[2];
    }
}
static void group_start(VM *);
static void begin_box(VM *v, Eq e, T slot, bool global) {
    if (e.op != Box) fail(v, UNSUPPORTED);
    if (e.val >= 3) {
        BoxSize b = {};
        if (e.val == 7) {
            b = v->last_box;
            v->last_box = (BoxSize){};
        } else {
            T source = BOXES + bounded(v, 32768);
            b = box_at(v, source);
            if (e.val != 4 && e.val < 8) set(v, source, (Eq){}, true);
        }
        if (slot)
            set(v, slot, (Eq){.val = b.kind ? record(v, &b, sizeof b) : 0}, global);
        else
            add_box(v, b);
        return;
    }
    if (v->depth >= DEPTH) fail(v, DEPTH_ERROR);
    Packing *p = &v->boxes[v->box_depth++];
    *p = (Packing){.level = v->depth + 1, .slot = slot, .global = global, .box.kind = e.val ? 2 : 1};
    if ((p->exact = keyword(v, "to")) || keyword(v, "spread")) p->amount = dimension(v);
    group_start(v);
    v->group[v->depth++] = v->ns << 1;
    list(v, v->im->eq[TPARAM + (e.val ? 3 : 2)].val, false);
}
static void finish_box(VM *v) {
    Packing *p = &v->boxes[--v->box_depth];
    int i = p->box.kind == 1 ? 0 : 1;
    p->box.dim[i] = checked(v, (int64_t)(p->exact ? 0 : p->box.dim[i]) + p->amount);
    if (p->slot)
        set(v, p->slot, (Eq){.val = record(v, &p->box, sizeof p->box)}, p->global);
    else
        add_box(v, p->box);
}
static Glue glue_at(VM *v, T slot) {
    T id = v->im->eq[slot].val;
    Glue g = {};
    if (id) memcpy(&g, v->im->pool + id, sizeof g);
    return g;
}
