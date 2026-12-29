// Global PDF data is expanded at execution. Position-dependent whatsits stay
// on the node list until the final line, glue and box offsets are known.
static CvmNode *control_data(VM *v, int kind, T mark) {
    CvmNode *p = node(v, L_WHATSIT);
    p->io.action = L_CONTROL;
    p->io.stream = kind;
    p->io.size = v->nb - mark;
    p->io.data = record(v, v->buf + mark, p->io.size);
    v->nb = mark;
    return p;
}
static void control_record(VM *v, CvmNode *p, int kind, int32_t x, int32_t y) {
    v->layout->special_bytes += p->io.size;
    if (v->layout->special_bytes > 16u * 1024 * 1024) fail(v, CAPACITY);
    cvm_page_special(v->pages, kind, x, y, (Byte *)(v->im->pool + p->io.data), p->io.size);
}
static void control_name(VM *v) {
    if (keyword(v, "name")) full_group(v, true);
    else if (keyword(v, "num")) decimal(v, number(v));
    else fail(v, UNSUPPORTED);
}
static void control_action(VM *v) {
    if (!keyword(v, "goto")) fail(v, UNSUPPORTED);
    text(v, " /Dest (");
    control_name(v);
    put(v, ')');
}
#include "cvm_images.h"
static void color_stack_init(VM *v) {
    Layout *l = v->layout;
    if (!l) fail(v, UNSUPPORTED);
    if (l->stacks >= 255) fail(v, CAPACITY);
    T id = ++l->stacks;
    ColorStack *s = &l->colors[id];
    s->page = keyword(v, "page");
    s->kind = keyword(v, "direct") ? CVM_LITERAL_DIRECT :
              keyword(v, "page") ? CVM_LITERAL_PAGE : CVM_LITERAL;
    T mark = v->nb;
    full_group(v, true);
    s->initial = s->top = control_data(v, s->kind, mark);
    decimal(v, id);
}
static void control(VM *v, int code) {
    Layout *l = v->layout;
    T mark = v->nb;
    CvmNode *p;
    switch (code) {
    case P_NO_BUILTIN_UNICODE: {
        T id = font_id(v);
        if (!id) fail(v, BAD);
        l->no_builtin_unicode[id] = true;
        return;
    }
    case P_FONTATTR: {
        T id = font_id(v);
        if (!id) fail(v, BAD);
        T *name = v->im->pool + v->font[id].name;
        bytes(v, name + 1, *name);
        full_group(v, true);
        p = control_data(v, CVM_FONT_ATTR, mark);
        p->shift = *name;
        append(&l->controls, p);
        return;
    }
    case P_XIMAGE: image_object(v); return;
    case P_XFORM: form_object(v); return;
    case P_REFXFORM: case P_REFXIMAGE: image_reference(v, code == P_REFXFORM); return;
    case P_OBJ: {
        bool reserve = keyword(v, "reserveobjnum");
        T id;
        if (!reserve && keyword(v, "useobjnum")) {
            id = bounded(v, 8192);
            if (id < 3 || id > l->object_count + 2 || l->objects[id]) fail(v, BAD);
        } else {
            id = 3 + l->object_count++;
            if (id >= 8192) fail(v, CAPACITY);
        }
        if (!reserve) {
            bool stream = keyword(v, "stream");
            if (stream && keyword(v, "attr")) full_group(v, true);
            T attr = v->nb - mark;
            if (keyword(v, "file")) {
                T length = filename(v);
                CvmFile file = lookup(v, v->buf + v->nb, length, ".tex");
                if (!file.data) fail(v, FILE_ERROR);
                bytes(v, file.data, file.size);
            } else full_group(v, true);
            p = control_data(v, CVM_OBJECT, mark);
            p->shift = stream ? (int32_t)attr : -1;
            l->objects[id] = p;
        }
        v->im->eq[PARAM + 83].val = id;
        return;
    }
    case P_REFOBJ: {
        T id = bounded(v, 8192);
        if (id < 3 || id > l->object_count + 2) fail(v, BAD);
        p = control_data(v, code, mark);
        p->shift = id;
        break;
    }
    case P_INFO:
    case P_NAMES:
    case P_CATALOG:
        full_group(v, true);
        append(&l->controls, control_data(v, CVM_CATALOG + code - P_CATALOG, mark));
        if (code == P_CATALOG && keyword(v, "openaction")) {
            if (!keyword(v, "goto") || !keyword(v, "page")) fail(v, UNSUPPORTED);
            T page = bounded(v, 1000000);
            if (!page) fail(v, BAD);
            full_group(v, true);
            p = control_data(v, CVM_OPEN_PAGE, mark);
            p->shift = page;
            append(&l->controls, p);
        }
        return;
    case P_OUTLINE: {
        if (keyword(v, "attr")) full_group(v, true);
        control_action(v);
        int32_t count = keyword(v, "count") ? number(v) : 0;
        text(v, " /Title (");
        full_group(v, true);
        put(v, ')');
        p = control_data(v, CVM_OUTLINE, mark);
        p->shift = count;
        append(&l->controls, p);
        return;
    }
    case P_DEST:
        control_name(v);
        p = control_data(v, code, mark);
        if (keyword(v, "xyz")) p->shift = 0;
        else if (keyword(v, "fit")) p->shift = 1;
        else fail(v, UNSUPPORTED);
        break;
    case P_STARTLINK: {
        int32_t width = L_RUNNING, height = L_RUNNING, depth = L_RUNNING;
        for (;;) {
            if (keyword(v, "width")) width = dimension(v);
            else if (keyword(v, "height")) height = dimension(v);
            else if (keyword(v, "depth")) depth = dimension(v);
            else break;
        }
        if (keyword(v, "attr")) full_group(v, true);
        if (keyword(v, "user")) full_group(v, true);
        else {
            text(v, " /Subtype /Link");
            control_action(v);
        }
        p = control_data(v, code, mark);
        p->io.object = 3 + l->object_count++;
        if (p->io.object >= 8192) fail(v, CAPACITY);
        v->im->eq[PARAM + 86].val = p->io.object;
        p->w = width;
        p->h = height;
        p->d = depth;
        p->shift = v->im->eq[DPARAM + 36].val;
        break;
    }
    case P_COLORSTACK: {
        T id = bounded(v, l->stacks + 1);
        int op = keyword(v, "push") ? 1 : keyword(v, "pop") ? 2 :
                 keyword(v, "set") ? 3 : keyword(v, "current") ? 4 : 0;
        if (!op) fail(v, BAD);
        if (op == 1 || op == 3) full_group(v, true);
        p = control_data(v, code, mark);
        p->io.object = id;
        p->shift = op;
        break;
    }
    case P_SAVE: text(v, "q"); p = control_data(v, CVM_LITERAL, mark); break;
    case P_RESTORE: text(v, "Q"); p = control_data(v, CVM_LITERAL, mark); break;
    case P_SETMATRIX:
        full_group(v, true);
        text(v, " 0 0 cm");
        p = control_data(v, CVM_LITERAL, mark);
        break;
    default: p = control_data(v, code, mark); break;
    }
    append_current(v, p);
}
static void ship_control(VM *v, CvmNode *p, CvmNode *b, int32_t x, int32_t y, int level) {
    Layout *l = v->layout;
    switch (p->io.stream) {
    case P_REFOBJ:
        if (!l->objects[p->shift]) fail(v, BAD);
        break;
    case CVM_FORM_REF:
    case CVM_IMAGE: control_record(v, p, p->io.stream, x, checked(v, (int64_t)y + p->shift)); break;
    case P_SAVEPOS:
        v->im->eq[PARAM + 84].val = x;
        v->im->eq[PARAM + 85].val = checked(v, (int64_t)l->page_height - y);
        break;
    case P_DEST: control_record(v, p, p->shift ? CVM_DEST_FIT : CVM_DEST, x, y); break;
    case P_STARTLINK:
        if (l->link || b->kind != L_HBOX) fail(v, BAD);
        l->link = p;
        l->link_level = level;
        l->link_x = x;
        l->link_y = y;
        break;
    case P_ENDLINK: {
        CvmNode *start = l->link;
        if (!start || level != l->link_level || y != l->link_y) fail(v, UNSUPPORTED);
        int64_t margin = start->shift;
        int64_t right = start->w == L_RUNNING ? x : (int64_t)l->link_x + start->w;
        int64_t ht = start->h == L_RUNNING ? b->h : start->h;
        int64_t dp = start->d == L_RUNNING ? b->d : start->d;
        T mark = v->nb;
        T id = start->io.object;
        if (l->objects[id]) id = 3 + l->object_count++;
        if (id >= 8192) fail(v, CAPACITY);
        CvmNode *reserved = l->objects[id] = node(v, L_WHATSIT);
        reserved->shift = -2;
        int32_t coords[] = {checked(v, right + margin), checked(v, y + dp + margin), (int32_t)id};
        for (int i = 0; i < 3; i++)
            for (int j = 0; j < 4; j++) put(v, (T)coords[i] >> (8 * j));
        Byte *data = (Byte *)(v->im->pool + start->io.data);
        for (T i = 0; i < start->io.size; i++) put(v, data[i]);
        control_record(v, control_data(v, CVM_LINK, mark), CVM_LINK,
                       checked(v, l->link_x - margin), checked(v, y - ht - margin));
        l->link = NULL;
        break;
    }
    case P_COLORSTACK: {
        ColorStack *s = &l->colors[p->io.object];
        if (p->shift == 1 || p->shift == 3) {
            CvmNode *entry = duplicate(v, p);
            entry->prev = p->shift == 3 && s->top ? s->top->prev : s->top;
            if (p->shift == 3 && s->initial == s->top) s->initial = entry;
            s->top = entry;
        } else if (p->shift == 2) {
            if (s->top == s->initial) fail(v, BAD);
            s->top = s->top->prev;
        }
        if (s->top) control_record(v, s->top, s->kind, x, y);
        else cvm_page_special(v->pages, CVM_LITERAL_DIRECT, x, y, (const Byte *)"0 g 0 G", 7);
        break;
    }
    default: control_record(v, p, p->io.stream, x, y); break;
    }
}
// Scalar form accepts an arbitrary number of hex digits. A space inside the
// trimmed value instead selects a sequence of UTF-16 code units.
static bool glyph_hex(VM *v, T start) {
    Byte *p = v->buf + start, *end = v->buf + v->nb;
    while (p < end && *p == ' ') p++;
    while (p < end && end[-1] == ' ') end--;
    if (p == end) return false;
    bool sequence = memchr(p, ' ', end - p) != NULL, high = false;
    T value = 0, digits = 0, utf8 = 0;
    v->nb = start;
    for (; p < end; p++) {
        Byte c = *p;
        if (c == ' ') continue;
        if (!((c >= '0' && c <= '9') || (c >= 'A' && c <= 'F'))) return false;
        if (value <= 0x10ffff) value = value * 16 + (c <= '9' ? c - '0' : c - 'A' + 10);
        if (!sequence) continue;
        put(v, c);
        if (++digits % 4) continue;
        bool low = value >= 0xdc00 && value <= 0xdfff;
        if (high != low) return false;
        high = value >= 0xd800 && value <= 0xdbff;
        if (!high) utf8 += low ? 4 : value < 0x80 ? 1 : value < 0x800 ? 2 : 3;
        value = 0;
    }
    if (sequence) {
        if (high || digits % 4) return false;
        if (utf8 > 1024) fail(v, UNSUPPORTED);
        return true;
    }
    if (value > 0x10ffff) {
        static const Byte warning[] = "ToUnicode: value out of range [0,10FFFF]\n";
        emit(v, warning, sizeof warning - 1);
        return true;
    }
    if (value >= 0xd800 && value <= 0xdfff) return false;
    if (value > 0xffff) {
        value -= 0x10000;
        T lead = 0xd800 + (value >> 10);
        hex_byte(v, lead >> 8);
        hex_byte(v, lead);
        value = 0xdc00 + (value & 1023);
    }
    hex_byte(v, value >> 8);
    hex_byte(v, value);
    return true;
}

static void glyph_to_unicode(VM *v) {
    T mark = v->nb;
    full_group(v, true);
    put(v, 0);
    const char *name = (const char *)v->buf + mark;
    T start = mark + strlen(name) + 1;
    v->nb = start;
    full_group(v, true);
    put(v, 0);
    v->nb = start + strlen((const char *)v->buf + start);
    if (!*name || !strcmp(name, ".notdef") || !glyph_hex(v, start)) {
        static const Byte warning[] = "ToUnicode: invalid glyph mapping\n";
        emit(v, warning, sizeof warning - 1);
        v->nb = mark;
        return;
    }
    put(v, 0);
    Layout *l = v->layout;
    T size = v->nb - mark;
    l->special_bytes += size + sizeof(CvmGlyph);
    if (l->special_bytes > 16u * 1024 * 1024) fail(v, CAPACITY);
    // Pool offsets survive preamble capture without putting thousands of
    // definitions in the checkpoint's box graph.
    T id = reserve_words(v, 2 + (size + 3) / 4);
    T *pool = v->im->pool;
    pool[id] = 0;
    pool[id + 1] = size;
    memcpy(pool + id + 2, name, size);
    if (l->last_glyph_map >= id) fail(v, FORMAT);
    if (l->last_glyph_map) pool[l->last_glyph_map] = id;
    else l->first_glyph_map = id;
    l->last_glyph_map = id;
    v->nb = mark;
}

static void finish_glyph_maps(VM *v) {
    CvmPageStream *s = v->pages;
    const T *pool = v->im->pool;
    if (!s->glyphs) {
        s->glyphs = calloc(CVM_GLYPH_BUCKETS, sizeof *s->glyphs);
        if (!s->glyphs) fail(v, CAPACITY);
    }
    for (T id = v->layout->first_glyph_map; id; id = pool[id]) {
        T used = v->im->used;
        if (id >= used || used - id < 3 || (pool[id] && pool[id] <= id)) fail(v, FORMAT);
        T size = pool[id + 1];
        const char *name = (const char *)(pool + id + 2);
        if (size < 3 || size > 4ull * (used - id - 2) || name[size - 1] || !memchr(name, 0, size - 1))
            fail(v, FORMAT);
        CvmGlyph *g = malloc(sizeof *g + size);
        if (!g) fail(v, CAPACITY);
        memcpy(g->name, name, size);
        unsigned bucket = cvm_glyph_bucket(g->name);
        g->next = s->glyphs[bucket];
        s->glyphs[bucket] = g;
    }
}

static bool raw_object_stream(const Byte *data, size_t size) {
    // A stream starts after a dictionary. Words like "upstream" in a
    // string or name do not introduce a stream.
    const Byte *dict = memmem(data, size, ">>", 2);
    if (!dict) return false;
    const Byte *end = data + size;
    const Byte *p = dict + 2;
    // A PDF comment may separate the dictionary and the stream keyword.
    // Keep inherited fonts when that boundary is ambiguous.
    const Byte *comment = memchr(p, '%', end - p);
    while ((p = memmem(p, end - p, "stream", 6))) {
        if (strchr(">\t\n\f\r ", p[-1]) && (p + 6 == end || strchr("\t\n\f\r ", p[6]))) {
            const Byte *before = p;
            while (before > dict + 2 && strchr("\t\n\f\r ", before[-1])) before--;
            if ((before[-2] == '>' && before[-1] == '>') || (comment && comment < p)) return true;
        }
        p += 6;
    }
    return false;
}

static void finish_controls(VM *v) {
    Layout *l = v->layout;
    CvmPageStream *s = v->pages;
    if (l->link) fail(v, BAD);
    // pdfTeX reads the final value of \pdfgentounicode after the last shipout.
    s->omit_auto_unicode = (int32_t)v->im->eq[PARAM + 70].val <= 0;
    if (!s->omit_auto_unicode) {
        if (l->first_glyph_map) finish_glyph_maps(v);
        for (T id = 1; id <= v->im->nfonts; id++) {
            if (!l->no_builtin_unicode[id]) continue;
            T *name = v->im->pool + v->font[id].name;
            CvmFontExclusion *f = malloc(sizeof *f + *name + 1);
            if (!f) fail(v, CAPACITY);
            f->size = v->font[id].size;
            memcpy(f->name, name + 1, *name);
            f->name[*name] = 0;
            f->next = s->exclusions;
            s->exclusions = f;
        }
    }
    if (!s->len || (!l->object_count && !l->controls.first)) return;
    // Insert the job records before the first page's drawing commands. The
    // writer can then allocate page and font IDs above the explicit objects.
    size_t old = s->len;
    for (T i = 3; i < 3 + l->object_count; i++) {
        CvmNode *p = l->objects[i];
        if (l->forms[i]) cvm_page_special(s, CVM_OBJECT, i, -4, NULL, 0);
        else if (p && p->shift != -3) {
            // Unlike native images, raw streams (including Type 3 glyphs
            // and forms) may use fonts from a caller's resource dictionary.
            if (p->io.stream == CVM_OBJECT &&
                (p->shift >= 0 || raw_object_stream((const Byte *)(v->im->pool + p->io.data), p->io.size)))
                s->has_raw_streams = true;
            control_record(v, p, CVM_OBJECT, i, p->shift);
        }
        else cvm_page_special(s, CVM_OBJECT, i, -1, (const Byte *)"null", 4);
    }
    for (CvmNode *p = l->controls.first; p; p = p->next)
        control_record(v, p, p->io.kind, p->shift, 0);
    for (T i = 3; i < 3 + l->object_count; i++) {
        CvmNode *box = l->forms[i];
        if (!box) continue;
        CvmNode *form = l->objects[i];
        T mark = v->nb;
        for (int j = 0; j < 4; j++) put(v, form->io.object >> (j * 8));
        bytes(v, v->im->pool + form->io.data, form->io.size);
        int32_t height = checked(v, (int64_t)box->h + box->d);
        control_record(v, control_data(v, CVM_FORM_BEGIN, mark), CVM_FORM_BEGIN, box->w, height);
        walk_box(v, box, 0, 0, 0, false);
        cvm_page_special(s, CVM_FORM_END, i, 0, NULL, 0);
    }
    if (s->failed || old < 18) fail(v, CAPACITY);
    size_t len = s->len - old;
    Byte *data = layout_alloc(v, len);
    memcpy(data, s->data + old, len);
    memmove(s->data + 17 + len, s->data + 17, old - 17);
    memcpy(s->data + 17, data, len);
}
