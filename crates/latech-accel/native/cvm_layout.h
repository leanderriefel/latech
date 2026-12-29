// The format contains box dimensions only. Live boxes belong to a job and use
// negative register values so the save stack can restore them like any other Eq.
enum {
    L_CHAR, L_HBOX, L_VBOX, L_RULE, L_INSERT, L_MARK, L_ADJUST, L_LIG, L_DISC, L_WHATSIT,
    L_MATH, L_GLUE, L_KERN, L_PENALTY,
    L_RUNNING = INT_MIN, L_IGNORE = -65536000, L_SHIP = SLOTS + 1, L_LEADER,
    L_SPACE = PARAM + 80, L_GRAF = PARAM + 81, L_PREV = DPARAM + 24, L_GOAL = DPARAM + 26
};
enum { L_CLOSE = 0, L_WRITE = 1, L_OPEN = 2, L_SPECIAL, L_SPECIAL_SHIPOUT, L_CONTROL };
typedef struct CvmNode CvmNode;
typedef struct {
    CvmNode *first, *last;
} CvmList;
struct CvmNode {
    CvmNode *next, *prev;
    int kind;
    int32_t w, h, d, shift;
    union {
        struct {
            CvmList contents;
            double ratio;
            int order;
            bool missing_contents, reference;
        } box;
        struct {
            T font, code;
            Byte chars[4], len;
            int16_t expansion;
        } glyph;
        struct {
            union {
                int32_t stream;
                CvmSpecialKind kind;
            };
            T data, size, object;
            int action;
        } io;
        struct {
            T index, tokens;
        } mark;
        struct {
            Glue glue;
            CvmNode *leader;
            int placement;
            bool mu;
        };
        int32_t penalty;
        struct MathAtom *atom;
    };
};

enum {
    L_OUTER, L_OUTPUT, L_VERTICAL, L_HORIZONTAL, L_PAR, L_CELL, L_VCELL,
    L_ALIGNMENT, L_NOALIGN, L_FORMULA, L_FIELD, L_INSERTION, L_VADJUST
};
typedef struct CvmNest {
    struct CvmNest *parent;
    CvmList nodes;
    T level, slot, math_level;
    int mode;
    int32_t amount, shift, maxdepth, prevdepth, spacefactor, prevgraf;
    bool global, exact, vtop, math, display, center;
    struct CvmAlignment *alignment;
    struct MathList *formula;
} CvmNest;
typedef struct CvmBlock {
    struct CvmBlock *prev;
    size_t left;
    max_align_t data[];
} CvmBlock;
typedef struct {
    int64_t total, depth, stretch[4], shrink;
    int32_t goal, maxdepth;
    int cost;
    CvmNode *best;
    bool started, top_added;
    bool inserted[256];
} CvmPage;
typedef struct {
    T top, first, bottom, split_first, split_bottom;
} CvmMarks;
typedef struct {
    int32_t code[3][256];
    int stretch, shrink, step;
} FontAdjustment;
typedef struct {
    CvmNode *top, *initial;
    bool page;
    int kind;
} ColorStack;
typedef struct Layout {
    FontAdjustment *adjust[FONTS];
    CvmNest outer, *nest;
    CvmBlock *block;
    size_t allocated, special_bytes;
    CvmNode **stored;
    T nstored, cap;
    CvmList page, controls;
    CvmNode *link, *objects[8192], *forms[8192];
    ColorStack colors[256];
    T stacks;
    CvmNode *last_line;
    int32_t page_height, link_x, link_y, link_level;
    T object_count, first_glyph_map, last_glyph_map;
    CvmPage state;
    CvmMarks marks[32768];
    const char *names[FONTS];
    bool no_builtin_unicode[FONTS];
    T end_token, mark_count;
    bool immediate, expanding_output;
} Layout;
static void *layout_alloc(VM *v, size_t size) {
    Layout *l = v->layout;
    size_t units = (size + sizeof(max_align_t) - 1) / sizeof(max_align_t);
    CvmBlock *block = l->block;
    if (!block || block->left < units) {
        size_t n = units > 2048 ? units : 2048;
        l->allocated += n * sizeof(max_align_t);
        if (l->allocated > 256u * 1024 * 1024) fail(v, CAPACITY);
        block = calloc(1, sizeof(CvmBlock) + n * sizeof(max_align_t));
        if (!block) fail(v, CAPACITY);
        block->prev = l->block;
        block->left = n;
        l->block = block;
    }
    block->left -= units;
    return &block->data[block->left];
}
static FontAdjustment *adjustment(VM *v, T id) {
    FontAdjustment **slot = &v->layout->adjust[id];
    if (!*slot) {
        *slot = layout_alloc(v, sizeof **slot);
        for (int i = 0; i < 256; i++) (*slot)->code[2][i] = 1000;
    }
    return *slot;
}
static int32_t *font_code(VM *v, int kind) {
    if (!v->layout || (unsigned)kind >= 3) fail(v, BAD);
    T id = font_id(v);
    return &adjustment(v, id)->code[kind][bounded(v, 256)];
}
static void layout_free(Layout *l) {
    if (!l) return;
    while (l->block) {
        CvmBlock *b = l->block;
        l->block = b->prev;
        free(b);
    }
    free(l->stored);
    free(l);
}
static CvmNode *node(VM *v, int kind) {
    CvmNode *p = layout_alloc(v, sizeof *p);
    p->kind = kind;
    return p;
}
static CvmNode *duplicate(VM *v, const CvmNode *p) {
    CvmNode *q = layout_alloc(v, sizeof *q);
    *q = *p;
    q->next = q->prev = NULL;
    return q;
}
static bool horizontal(VM *v) {
    int mode = v->layout->nest->mode;
    return mode == L_FORMULA || mode == L_FIELD || mode == L_HORIZONTAL || mode == L_CELL || mode == L_PAR;
}
static void append(CvmList *list, CvmNode *p) {
    p->prev = list->last;
    p->next = NULL;
    if (list->last) list->last->next = p;
    else list->first = p;
    list->last = p;
}
static CvmNode *take_last(CvmList *list) {
    CvmNode *p = list->last;
    if (p) {
        if ((list->last = p->prev)) list->last->next = NULL;
        else list->first = NULL;
        p->prev = NULL;
    }
    return p;
}
static CvmNode *take_first(CvmList *list) {
    CvmNode *p = list->first;
    if (p) {
        if ((list->first = p->next)) list->first->prev = NULL;
        else list->last = NULL;
        p->next = NULL;
    }
    return p;
}
static void prepend(CvmList *dst, CvmList src) {
    if (!src.first) return;
    src.last->next = dst->first;
    if (dst->first) dst->first->prev = src.last;
    else dst->last = src.last;
    dst->first = src.first;
}
static void update_last(VM *v) {
    CvmNest *n = v->layout->nest;
    CvmNode *p = n->nodes.last;
    if (!p && n->mode == L_OUTER) p = v->layout->page.last;
    v->last_type = p ? p->kind + 1 : 0;
    v->last_penalty = p && p->kind == L_PENALTY ? p->penalty : 0;
    v->last_skip = p && p->kind == L_GLUE ? p->glue : (Glue){};
}
static int32_t layout_lastkern(VM *v) {
    CvmNode *p = v->layout->nest->nodes.last;
    return p && p->kind == L_KERN ? p->w : 0;
}
static CvmNest *push_nest(VM *v, int mode) {
    CvmNest *parent = v->layout->nest, *n = layout_alloc(v, sizeof *n);
    Eq *eq = v->im->eq;
    parent->prevdepth = eq[L_PREV].val;
    parent->spacefactor = eq[L_SPACE].val;
    parent->prevgraf = eq[L_GRAF].val;
    n->mode = mode;
    n->parent = parent;
    n->math = v->math_mode;
    n->display = v->display;
    v->math_mode = false;
    v->layout->nest = n;
    eq[L_PREV].val = L_IGNORE;
    eq[L_SPACE].val = 1000;
    eq[L_GRAF].val = 0;
    update_last(v);
    return n;
}
static CvmNest *pop_nest(VM *v) {
    CvmNest *n = v->layout->nest, *parent = n->parent;
    Eq *eq = v->im->eq;
    v->layout->nest = parent;
    v->math_mode = n->math;
    v->display = n->display;
    eq[L_PREV].val = parent->prevdepth;
    eq[L_SPACE].val = parent->spacefactor;
    eq[L_GRAF].val = parent->prevgraf;
    update_last(v);
    return n;
}
static CvmNode *glue_node(VM *v, Glue g) {
    if ((unsigned)g.grow > 3 || (unsigned)g.reduce > 3) fail(v, FORMAT);
    CvmNode *p = node(v, L_GLUE);
    p->w = g.width;
    p->glue = g;
    return p;
}
static CvmNode *penalty_node(VM *v, int32_t penalty) {
    CvmNode *p = node(v, L_PENALTY);
    p->penalty = penalty;
    return p;
}
static bool is_box(CvmNode *p) {
    return p && (p->kind == L_HBOX || p->kind == L_VBOX);
}
static CvmNode *stored_box(VM *v, T slot) {
    int32_t id = v->im->eq[slot].val;
    if (!id) return NULL;
    if (id > 0) {
        BoxSize b = box_at(v, slot);
        if (b.kind != 1 && b.kind != 2) fail(v, FORMAT);
        CvmNode *p = node(v, b.kind);
        p->w = b.dim[0];
        p->h = b.dim[1];
        p->d = b.dim[2];
        // A saved box has dimensions but no drawing list. Even a zero-width box
        // can paint glyphs. Only a format's standard strut has known blank content.
        T strut = intern(v, (const Byte *)"strutbox", 8, false);
        Eq e = strut ? meaning(v, strut) : (Eq){};
        p->box.missing_contents = !(e.op == Constant && e.val == (int)(slot - BOXES) &&
                                    b.kind == L_HBOX && p->w == 0);
        return p;
    }
    if ((T)-id > v->layout->nstored) fail(v, FORMAT);
    return v->layout->stored[-id - 1];
}
static int32_t margin_kern(VM *v, int right) {
    CvmNode *box = stored_box(v, BOXES + bounded(v, 32768));
    if (!box || box->kind != L_HBOX) return 0;
    CvmNode *p = right ? box->box.contents.last : box->box.contents.first;
    while (p && (p->kind == L_WHATSIT || p->kind == L_GLUE || p->kind == L_PENALTY))
        p = right ? p->prev : p->next;
    return p && p->kind == L_KERN && p->shift == 2 ? p->w : 0;
}
static BoxSize layout_size(VM *v, T slot) {
    CvmNode *p = stored_box(v, slot);
    return (BoxSize){.dim = {p->w, p->h, p->d}, .kind = p->kind};
}
static int box_index(VM *v, CvmNode *p) {
    Layout *l = v->layout;
    int id = 0;
    if (p) {
        if (l->nstored == l->cap) {
            T cap = l->cap ? l->cap * 2 : 128;
            CvmNode **stored = realloc(l->stored, cap * sizeof *stored);
            if (!stored) fail(v, CAPACITY);
            l->stored = stored;
            l->cap = cap;
        }
        l->stored[l->nstored++] = p;
        id = -(int)l->nstored;
    }
    return id;
}
static void store_box(VM *v, T slot, CvmNode *p, bool global) {
    set(v, slot, (Eq){.val = box_index(v, p)}, global);
}
static CvmNode *pack(VM *v, CvmList list, bool vertical, bool exact, int32_t amount, int32_t maxdepth) {
    CvmNode *b = node(v, vertical ? L_VBOX : L_HBOX);
    b->box.contents = list;
    int64_t stretch[4] = {}, shrink[4] = {}, size = 0;
    for (CvmNode *p = list.first; p; p = p->next) {
        if (p->kind == L_GLUE) {
            stretch[p->glue.grow] += p->glue.stretch;
            shrink[p->glue.reduce] += p->glue.shrink;
            CvmNode *body = p->leader;
            if (body && vertical && body->w > b->w) b->w = body->w;
            if (body && !vertical) {
                if (body->h > b->h) b->h = body->h;
                if (body->d > b->d) b->d = body->d;
            }
        }
        if (p->kind == L_GLUE || p->kind == L_KERN || p->kind == L_MATH) {
            size += p->w + (int64_t)b->d * vertical;
            if (vertical) b->d = 0;
        } else if (p->kind <= L_RULE || p->kind == L_LIG) {
            if (vertical) {
                size += (int64_t)b->d + p->h;
                b->d = p->d;
                if (p->w != L_RUNNING && (int64_t)p->w + p->shift > b->w)
                    b->w = checked(v, (int64_t)p->w + p->shift);
            } else {
                size += p->w;
                if (p->h != L_RUNNING && (int64_t)p->h - p->shift > b->h)
                    b->h = checked(v, (int64_t)p->h - p->shift);
                if (p->d != L_RUNNING && (int64_t)p->d + p->shift > b->d)
                    b->d = checked(v, (int64_t)p->d + p->shift);
            }
        }
    }
    if (vertical && b->d > maxdepth) {
        size += (int64_t)b->d - maxdepth;
        b->d = maxdepth;
    }
    int32_t target = checked(v, (exact ? 0 : size) + amount);
    if (vertical) b->h = target;
    else b->w = target;
    int64_t delta = target - size;
    int64_t *flex = delta < 0 ? shrink : stretch;
    for (int i = 3; delta && i >= 0; i--) {
        if (!flex[i]) continue;
        b->box.order = (i + 1) * (delta < 0 ? -1 : 1);
        b->box.ratio = (double)delta / flex[i];
        if (!i && delta < 0 && b->box.ratio < -1) b->box.ratio = -1;
        break;
    }
    return b;
}
static void ship_page(VM *, CvmNode *);
static void build_page(VM *);
typedef struct { Glue baseline, line; int32_t limit; } LineSpacing;
static LineSpacing line_spacing(VM *v) {
    return (LineSpacing){glue_at(v, GPARAM), glue_at(v, GPARAM + 1), v->im->eq[DPARAM + 8].val};
}
static void append_spaced(VM *v, CvmNode *p, const LineSpacing *saved) {
    CvmNest *n = v->layout->nest;
    if (!horizontal(v)) {
        if (is_box(p)) {
            int32_t prev = v->im->eq[L_PREV].val;
            if (prev > L_IGNORE) {
                LineSpacing spacing = saved ? *saved : line_spacing(v);
                Glue g = spacing.baseline;
                int64_t gap = (int64_t)g.width - prev - p->h;
                if (gap < spacing.limit) g = spacing.line;
                else g.width = checked(v, gap);
                append(&n->nodes, glue_node(v, g));
            }
            v->im->eq[L_PREV].val = p->d;
        } else if (p->kind == L_RULE) v->im->eq[L_PREV].val = L_IGNORE;
    } else if (is_box(p) || p->kind == L_RULE) v->im->eq[L_SPACE].val = 1000;
    append(&n->nodes, p);
    update_last(v);
}
static void append_current(VM *v, CvmNode *p) {
    append_spaced(v, p, NULL);
}
static void finish_leader(VM *, CvmNode *, int);
static void deliver_box(VM *v, CvmNode *p, T slot, bool global, int32_t shift) {
    if (slot >= L_LEADER) {
        if (p) finish_leader(v, p, slot - L_LEADER);
    } else if (slot == L_SHIP) {
        if (p) ship_page(v, p);
    } else if (slot) store_box(v, slot, p, global);
    else if (p) {
        p->shift = shift;
        append_current(v, p);
        build_page(v);
    }
}
static void expand_output_group(VM *v) {
    if (v->layout) v->layout->expanding_output = true;
    full_group(v, true);
    if (v->layout) v->layout->expanding_output = false;
}
static void write_group(VM *v, int stream) {
    T mark = v->nb;
    expand_output_group(v);
    int newline = v->im->eq[PARAM + 4].val;
    if (v->layout && (unsigned)newline < 256)
        for (T i = mark; i < v->nb; i++)
            if (v->buf[i] == newline) v->buf[i] = '\n';
    put(v, '\n');
    if ((unsigned)stream < 16 && v->writing[stream]) {
        if (!v->host->output(v->host->context, stream, 1, v->buf + mark, v->nb - mark)) fail(v, FILE_ERROR);
    } else emit(v, v->buf + mark, v->nb - mark);
    v->nb = mark;
}
static void output_stream(VM *v, T stream, int action, const Byte *name, T len) {
    if (!v->host || !v->host->output || !v->host->output(v->host->context, stream, action, name, len))
        fail(v, FILE_ERROR);
    v->writing[stream] = action == 2;
}
static T deferred_group(VM *v) {
    group_start(v);
    T mark = v->nt;
    v->restricted++;
    balanced(v, true);
    v->restricted--;
    return store(v, mark, 0);
}
static void defer_write(VM *v) {
    CvmNode *p = node(v, L_WHATSIT);
    p->io.stream = number(v);
    p->io.action = L_WRITE;
    p->io.data = deferred_group(v);
    append_current(v, p);
}
static void do_write(VM *v, CvmNode *p) {
    if (p->io.action == L_WRITE) {
        back(v, ch(2, '}'));
        list(v, p->io.data, false);
        back(v, ch(1, '{'));
        write_group(v, p->io.stream);
    } else output_stream(v, p->io.stream, p->io.action, (Byte *)(v->im->pool + p->io.data), p->io.size);
}
static void layout_special(VM *v, bool literal) {
    bool deferred = keyword(v, "shipout");
    // The operand can inspect the new whatsit through \lastnodetype.
    CvmNode *p = node(v, L_WHATSIT);
    append_current(v, p);
    p->io.kind = !literal ? CVM_SPECIAL : keyword(v, "direct") ? CVM_LITERAL_DIRECT :
                 keyword(v, "page") ? CVM_LITERAL_PAGE : CVM_LITERAL;
    p->io.action = deferred ? L_SPECIAL_SHIPOUT : L_SPECIAL;
    if (deferred) p->io.data = deferred_group(v);
    else {
        T start = v->nt;
        full_group(v, false);
        p->io.data = store(v, start, 0);
    }
}
static void ship_special(VM *v, const CvmNode *p, int32_t x, int32_t y) {
    T mark = v->nb;
    if (p->io.action == L_SPECIAL_SHIPOUT) {
        // A malformed expansion must not consume input following the shipout.
        T closing[] = {ch(2, '}'), 0};
        T depth = v->top;
        Frame *end = frame(v);
        end->p = closing;
        end->n = 2;
        list(v, p->io.data, false);
        back(v, ch(1, '{'));
        expand_output_group(v);
        trim(v);
        if (v->top != depth + 1 || end->p != closing + 1) fail(v, BAD);
        pop(v);
    } else {
        // Expansion is complete. Escape characters and control word separators
        // still depend on the settings at each individual shipout.
        const T *tokens = v->im->pool + p->io.data;
        charge(v, *tokens);
        for (T i = 0; i < *tokens; i++) spell(v, tokens[i + 2], true, true);
    }
    v->layout->special_bytes += v->nb - mark;
    if (v->layout->special_bytes > 16u * 1024 * 1024) fail(v, CAPACITY);
    cvm_page_special(v->pages, p->io.kind, x, y, v->buf + mark, v->nb - mark);
    v->nb = mark;
}
static void walk_box(VM *, CvmNode *, int64_t, int64_t, int, bool);
#include "cvm_controls.h"
static const char *layout_font_name(VM *v, T font) {
    const char **name = &v->layout->names[font];
    if (!*name) {
        T *s = v->im->pool + v->font[font].name;
        char *bytes = layout_alloc(v, (size_t)*s + 1);
        memcpy(bytes, s + 1, *s);
        *name = bytes;
    }
    return *name;
}

static void walk_leader(VM *v, CvmNode *b, CvmNode *p, int64_t x, int64_t y, int64_t anchor, int64_t width, int level) {
    CvmNode *body = p->leader;
    bool vertical = b->kind == L_VBOX;
    if (width <= 0) return;
    if (body->kind == L_RULE) {
        int64_t w = vertical ? (body->w == L_RUNNING ? b->w : body->w) : width;
        int64_t h = body->h == L_RUNNING ? b->h : body->h;
        int64_t d = body->d == L_RUNNING ? b->d : body->d;
        int64_t height = vertical ? width : h + d;
        if (w > 0 && height > 0)
            cvm_page_rule(v->pages, checked(v, x), checked(v, vertical ? y : y - h), checked(v, w), checked(v, height));
        return;
    }
    int64_t extent = vertical ? (int64_t)body->h + body->d : body->w;
    // TeX allows 10sp of rounding error for fitting copies, without advancing the pen by it.
    int64_t span = width + 10;
    if (extent <= 0 || extent > span) return;
    int64_t count = span / extent, rem = span % extent, gap = 0, offset;
    if (!p->placement) {
        int64_t phase = ((vertical ? y : x) - anchor) % extent;
        offset = phase > 0 ? extent - phase : -phase;
    } else {
        if (p->placement == 2) gap = rem / (count + 1);
        offset = (rem - (count - 1) * gap) / 2;
    }
    for (int64_t at = offset; at + extent <= span; at += extent + gap) {
        charge(v, 1);
        walk_box(v, body, vertical ? x + body->shift : x + at,
                 vertical ? y + at : y - body->h + body->shift, level + 1, true);
    }
}
static void walk_box(VM *v, CvmNode *b, int64_t x, int64_t y, int level, bool leaders) {
    if (level > 512) fail(v, DEPTH_ERROR);
    if (b->box.missing_contents) fail(v, UNSUPPORTED);
    bool vertical = b->kind == L_VBOX;
    if (!vertical) y += b->h;
    int64_t flex = 0, applied = 0, anchor = vertical ? y : x;
    for (CvmNode *p = b->box.contents.first; p; p = p->next) {
        charge(v, 1);
        int64_t w = p->w == L_RUNNING ? b->w : p->w;
        int64_t h = p->h == L_RUNNING ? b->h : p->h;
        int64_t d = p->d == L_RUNNING ? b->d : p->d;
        if (p->kind == L_CHAR || p->kind == L_LIG) {
            T id = p->glyph.font;
            if (p->glyph.expansion)
                cvm_page_special(v->pages, CVM_EXPANSION, p->glyph.expansion, 0, NULL, 0);
            cvm_page_glyph(v->pages, layout_font_name(v, id), v->font[id].size,
                           p->glyph.code, checked(v, x), checked(v, y));
            x += w;
        } else if (p->kind == L_RULE || is_box(p)) {
            int64_t left = x + (vertical ? p->shift : 0);
            int64_t top = y + (vertical ? 0 : p->shift - h);
            if (is_box(p)) walk_box(v, p, left, top, level + 1, leaders);
            else if (w > 0 && h + d > 0)
                cvm_page_rule(v->pages, checked(v, left), checked(v, top), checked(v, w), checked(v, h + d));
            if (vertical) y += h + d;
            else x += w;
        } else if (p->kind == L_GLUE || p->kind == L_KERN || p->kind == L_MATH) {
            if (p->kind == L_GLUE && b->box.order) {
                if (b->box.order == p->glue.grow + 1) flex += p->glue.stretch;
                if (b->box.order == -p->glue.reduce - 1) flex += p->glue.shrink;
                // Round cumulative glue so fractions left over at one space carry into the next.
                double exact = flex * b->box.ratio;
                if (exact < -1e9) exact = -1e9;
                if (exact > 1e9) exact = 1e9;
                int64_t total = (int64_t)(exact + (exact < 0 ? -0.5 : 0.5));
                w += total - applied;
                applied = total;
            }
            if (p->kind == L_GLUE && p->leader) walk_leader(v, b, p, x, y, anchor, w, level);
            if (vertical) y += w;
            else x += w;
        } else if (p->kind == L_WHATSIT) {
            if (p->io.action == L_SPECIAL || p->io.action == L_SPECIAL_SHIPOUT)
                ship_special(v, p, checked(v, x), checked(v, y));
            else if (p->io.action == L_CONTROL)
                ship_control(v, p, b, checked(v, x), checked(v, y), level);
            else if (!leaders) do_write(v, p);
        }
        if (v->pages->failed) fail(v, CAPACITY);
    }
}
static void ship_page(VM *v, CvmNode *p) {
    if (v->im->eq[PARAM + 1].val != 1000) fail(v, UNSUPPORTED);
    Eq *d = v->im->eq + DPARAM;
    int64_t x = (int64_t)d[22].val + d[18].val, y = (int64_t)d[23].val + d[19].val;
    int32_t w = d[21].val ? d[21].val : checked(v, 2 * x + p->w);
    int32_t h = d[20].val ? d[20].val : checked(v, 2 * y + p->h + p->d);
    if (w <= 0 || h <= 0) fail(v, BAD);
    cvm_page_begin(v->pages, w, h);
    v->layout->page_height = h;
    for (T i = 0; i <= v->layout->stacks; i++) {
        ColorStack *stack = &v->layout->colors[i];
        if (stack->page && stack->top) control_record(v, stack->top, stack->kind, 0, 0);
    }
    for (T i = 0; i < 3; i++) {
        T id = v->im->eq[TPARAM + 10 + i].val;
        if (!id || !v->im->pool[id]) continue;
        CvmNode attr = {.io = {.action = L_SPECIAL, .kind = CVM_PAGE_ATTR + i, .data = id}};
        ship_special(v, &attr, 0, 0);
    }
    walk_box(v, p, x, y, 0, false);
    cvm_page_end(v->pages);
    if (v->pages->failed) fail(v, CAPACITY);
    set(v, PARAM + 79, (Eq){}, true);
}
static void update_marks(VM *v, CvmList list, bool split) {
    CvmMarks *m = v->layout->marks;
    for (T i = 0; i < v->layout->mark_count; i++) {
        if (split) m[i].split_first = m[i].split_bottom = 0;
        else {
            m[i].top = m[i].bottom;
            m[i].first = 0;
        }
    }
    for (CvmNode *p = list.first; p; p = p->next) {
        if (p->kind != L_MARK) continue;
        if (p->mark.index >= v->layout->mark_count) v->layout->mark_count = p->mark.index + 1;
        CvmMarks *k = &m[p->mark.index];
        if (split) {
            if (!k->split_first) k->split_first = p->mark.tokens;
            k->split_bottom = p->mark.tokens;
        } else {
            if (!k->first) k->first = p->mark.tokens;
            k->bottom = p->mark.tokens;
        }
    }
}
static void expand_mark(VM *v, int code) {
    T index = code >= 5 ? bounded(v, 32768) : 0;
    CvmMarks *m = v->layout->marks + index;
    T tokens[] = {m->top, m->first ? m->first : m->top, m->bottom, m->split_first, m->split_bottom};
    list(v, tokens[code % 5], false);
}
static bool page_break(CvmPage *s, CvmNode *p, int penalty) {
    if (penalty >= 10000) return false;
    int64_t remaining = s->goal - s->total;
    int badness = 0;
    if (remaining < 0)
        badness = -remaining > s->shrink ? INT_MAX : cvm_badness(-remaining, s->shrink);
    else if (!s->stretch[1] && !s->stretch[2] && !s->stretch[3])
        badness = cvm_badness(remaining, s->stretch[0]);
    int cost = badness == INT_MAX ? INT_MAX : penalty <= -10000 ? penalty :
               badness == 10000 ? 100000 : badness + penalty;
    if (!s->best || cost <= s->cost) {
        s->cost = cost;
        s->best = p;
    }
    return cost == INT_MAX || penalty <= -10000;
}
static void page_add(CvmPage *s, CvmNode *p) {
    if (p->kind == L_GLUE || p->kind == L_KERN) {
        s->total += s->depth + p->w;
        s->depth = 0;
        if (p->kind == L_GLUE) {
            s->stretch[p->glue.grow] += p->glue.stretch;
            s->shrink += p->glue.shrink;
        }
    } else if (is_box(p) || p->kind == L_RULE) {
        s->total += s->depth + p->h;
        s->depth = p->d;
        if (s->depth > s->maxdepth) {
            s->total += s->depth - s->maxdepth;
            s->depth = s->maxdepth;
        }
    }
}
static void page_dimensions(VM *v, CvmPage *s) {
    Eq *d = v->im->eq + L_GOAL;
    d[0].val = s->started ? s->goal : 1073741823;
    d[1].val = checked(v, s->total);
    for (int i = 0; i < 4; i++) d[i + 2].val = checked(v, s->stretch[i]);
    d[6].val = checked(v, s->shrink);
    d[7].val = checked(v, s->depth);
}
static void layout_group(VM *v, CvmNest *n) {
    if (v->depth == DEPTH) fail(v, DEPTH_ERROR);
    v->group[v->depth++] = v->ns << 1;
    n->level = v->depth;
}
static void normal_paragraph(VM *v) {
    Eq *eq = v->im->eq;
    if (eq[PARAM + 35].val) set(v, PARAM + 35, (Eq){}, false);
    if (eq[DPARAM + 17].val) set(v, DPARAM + 17, (Eq){}, false);
    if (eq[PARAM + 11].val != 1) set(v, PARAM + 11, (Eq){.val = 1}, false);
    if (eq[SHAPE].val) set(v, SHAPE, (Eq){}, false);
}
static void fire_page(VM *v) {
    Layout *l = v->layout;
    CvmPage *s = &l->state;
    CvmNode *best = s->best;
    CvmList body = {l->page.first, best->prev};
    if (body.last) body.last->next = NULL;
    else body.first = NULL;
    best->prev = NULL;
    prepend(&l->outer.nodes, (CvmList){best, l->page.last});
    int penalty = best->kind == L_PENALTY ? best->penalty : 10000;
    if (best->kind == L_PENALTY) best->penalty = 10000;
    if (!v->im->eq[PARAM + 37].val) {
        CvmList main = {};
        while (body.first) {
            CvmNode *item = take_first(&body);
            if (item->kind != L_INSERT) {
                append(&main, item);
                continue;
            }
            T slot = BOXES + item->shift;
            CvmNode *old = stored_box(v, slot);
            CvmList contents = {};
            if (old) {
                if (old->kind != L_VBOX || old->box.missing_contents) fail(v, BAD);
                for (CvmNode *q = old->box.contents.first; q; q = q->next) append(&contents, duplicate(v, q));
            }
            for (CvmNode *q = item->box.contents.first; q; q = q->next) append(&contents, duplicate(v, q));
            store_box(v, slot, pack(v, contents, true, false, 0, INT_MAX), true);
        }
        body = main;
    }
    update_marks(v, body, false);
    CvmNode *box = pack(v, body, true, true, s->goal, s->maxdepth);
    s->depth = 0;
    page_dimensions(v, s);
    *s = (CvmPage){};
    l->page = (CvmList){};
    set(v, PARAM + 31, (Eq){.val = penalty}, true);
    T routine = v->im->eq[TPARAM + 8].val;
    if (!routine || !v->im->pool[routine]) {
        ship_page(v, box);
        return;
    }
    int cycles = v->im->eq[PARAM + 79].val;
    if (cycles >= v->im->eq[PARAM + 10].val || v->im->eq[BOXES + 255].val) fail(v, BAD);
    set(v, PARAM + 79, (Eq){.val = cycles + 1}, true);
    store_box(v, BOXES + 255, box, true);
    layout_group(v, push_nest(v, L_OUTPUT));
    normal_paragraph(v);
    back(v, ch(2, '}'));
    list(v, routine, false);
}
static int break_penalty(CvmNode *p, CvmNode *prev, CvmNode *next) {
    if (p->kind == L_PENALTY) return p->penalty;
    if (p->kind == L_GLUE && prev && prev->kind < L_GLUE) return 0;
    if (p->kind == L_KERN && next && next->kind == L_GLUE) return 0;
    return 10000;
}
static CvmNode *top_skip(VM *v, CvmNode *p, int index) {
    Glue g = glue_at(v, GPARAM + index);
    g.width = g.width > p->h ? checked(v, (int64_t)g.width - p->h) : 0;
    return glue_node(v, g);
}
static void build_contributions(VM *v) {
    Layout *l = v->layout;
    CvmNest *start = l->nest;
    CvmPage *s = &l->state;
    CvmList *queue = &l->outer.nodes;
    while (queue->first) {
        if (queue->first->kind == L_KERN && !queue->first->next) break;
        CvmNode *p = take_first(queue);
        if (!s->top_added) {
            if (p->kind >= L_GLUE) continue;
            if ((is_box(p) && !p->box.reference) || p->kind == L_RULE) {
                if (!s->started) {
                    s->started = true;
                    s->goal = v->im->eq[DPARAM + 4].val;
                    s->maxdepth = v->im->eq[DPARAM + 5].val;
                }
                s->top_added = true;
                CvmNode *top = top_skip(v, p, 9);
                append(&l->page, top);
                page_add(s, top);
            }
        }
        if (p->kind == L_INSERT) {
            T slot = p->shift;
            if (!s->started) {
                s->started = true;
                s->goal = v->im->eq[DPARAM + 4].val;
                s->maxdepth = v->im->eq[DPARAM + 5].val;
            }
            if (!s->inserted[slot]) {
                Glue skip = glue_at(v, SKIPS + slot);
                s->goal = checked(v, (int64_t)s->goal - skip.width);
                s->stretch[skip.grow] += skip.stretch;
                s->shrink += skip.shrink;
                s->inserted[slot] = true;
            }
            int64_t height = (int64_t)p->h + p->d;
            if (height > v->im->eq[DIMENS + slot].val) fail(v, UNSUPPORTED);
            s->goal = checked(v, s->goal - height * v->im->eq[COUNTS + slot].val / 1000);
        }
        int penalty = break_penalty(p, l->page.last, queue->first);
        append(&l->page, p);
        if (s->started && page_break(s, p, penalty)) {
            fire_page(v);
            if (l->nest != start) return;
        } else page_add(s, p);
    }
    page_dimensions(v, s);
    update_last(v);
}
static void build_page(VM *v) {
    if (v->layout->nest == &v->layout->outer) build_contributions(v);
}
static CvmNode *split_box(VM *v) {
    T slot = BOXES + bounded(v, 32768);
    if (!keyword(v, "to")) fail(v, BAD);
    CvmPage s = {.goal = dimension(v), .maxdepth = v->im->eq[DPARAM + 6].val};
    CvmNode *box = stored_box(v, slot);
    if (box && box->kind != L_VBOX) fail(v, BAD);
    if (box && box->box.missing_contents) fail(v, UNSUPPORTED);
    CvmList body = {}, rest = {};
    if (box) {
        CvmNode *p = box->box.contents.first;
        for (; p; p = p->next) {
            if (page_break(&s, p, break_penalty(p, p->prev, p->next))) break;
            page_add(&s, p);
        }
        if (!p) {
            CvmNode end = {};
            page_break(&s, &end, -10000);
            if (s.best == &end) s.best = NULL;
        }
        p = box->box.contents.first;
        for (; p && p != s.best; p = p->next) append(&body, duplicate(v, p));
        bool started = false;
        for (; p; p = p->next) {
            if (!started && p->kind >= L_GLUE) continue;
            if (!started && (is_box(p) || p->kind == L_RULE)) {
                append(&rest, top_skip(v, p, 10));
                started = true;
            }
            append(&rest, duplicate(v, p));
        }
        v->im->eq[slot].val = rest.first ? box_index(v, pack(v, rest, true, false, 0, INT_MAX)) : 0;
    }
    update_marks(v, body, true);
    return box ? pack(v, body, true, true, s.goal, s.maxdepth) : NULL;
}
static bool is_glyph(CvmNode *p) {
    return p && (p->kind == L_CHAR || p->kind == L_LIG);
}
static CvmNode *make_glyph(VM *v, T id, T code) {
    const T *m = glyph(v, id, code);
    if (!m) return NULL;
    CvmNode *p = node(v, L_CHAR);
    p->glyph.font = id;
    p->glyph.code = p->glyph.chars[0] = code;
    p->glyph.len = 1;
    p->w = m[0];
    p->h = m[1];
    p->d = m[2];
    return p;
}
static void layout_space(VM *v, bool explicit) {
    int32_t sf = explicit ? 1000 : v->im->eq[L_SPACE].val;
    if (sf < 1 || sf > 32767) fail(v, BAD);
    Glue g = sf >= 2000 ? glue_at(v, GPARAM + 13) : (Glue){};
    if (!g.width && !g.stretch && !g.shrink) {
        g = glue_at(v, GPARAM + 12);
        int32_t *params = v->font[v->im->eq[CURRENT_FONT].val].param;
        if (!g.width && !g.stretch && !g.shrink)
            g = (Glue){.width = params[2], .stretch = params[3], .shrink = params[4]};
        if (sf >= 2000) g.width = checked(v, (int64_t)g.width + params[7]);
        g.stretch = checked(v, (int64_t)g.stretch * sf / 1000);
        g.shrink = checked(v, (int64_t)g.shrink * 1000 / sf);
    }
    append_current(v, glue_node(v, g));
}
static void layout_character(VM *v, Byte code) {
    if (v->math_mode) fail(v, UNSUPPORTED);
    T id = v->im->eq[CURRENT_FONT].val;
    CvmNode *p = make_glyph(v, id, code);
    if (!p) fail(v, UNSUPPORTED);
    int32_t sf = v->im->eq[SF + code].val;
    int32_t *factor = &v->im->eq[L_SPACE].val;
    if (sf) *factor = sf > 1000 && *factor < 1000 ? 1000 : sf;
    CvmList *list = &v->layout->nest->nodes;
    CvmNode *prev = list->last;
    if (prev && prev->kind == L_DISC && !prev->glyph.len) prev = prev->prev;
    if (is_glyph(prev) && prev->glyph.font == id) {
        int32_t value;
        int pair = cvm_pair(v, id, prev->glyph.code, code, &value);
        if (pair == 1) {
            CvmNode *lig = make_glyph(v, id, value);
            if (!lig) fail(v, FILE_ERROR);
            lig->kind = L_LIG;
            if (prev->glyph.len < sizeof lig->glyph.chars) {
                memcpy(lig->glyph.chars, prev->glyph.chars, prev->glyph.len);
                lig->glyph.chars[prev->glyph.len] = code;
                lig->glyph.len = prev->glyph.len + 1;
            }
            if (list->last != prev) take_last(list);
            take_last(list);
            p = lig;
        } else if (pair == 2) {
            CvmNode *kern = node(v, L_KERN);
            kern->w = value;
            kern->shift = 1;
            append(list, kern);
        }
    }
    append_current(v, p);
    if (v->layout->nest->mode == L_PAR && code == v->font[id].hyphen)
        append_current(v, node(v, L_DISC));
}
static void start_paragraph(VM *v, bool indent) {
    bool starting = !horizontal(v);
    if (starting) {
        CvmNest *n = v->layout->nest;
        if (n->mode == L_OUTER || n->nodes.first)
            append_current(v, glue_node(v, glue_at(v, GPARAM + 2)));
        push_nest(v, L_PAR);
        list(v, v->im->eq[TPARAM + 4].val, false);
    }
    if (indent) {
        CvmNode *p = node(v, L_HBOX);
        p->w = v->im->eq[DPARAM + 16].val;
        append_current(v, p);
    }
    if (starting && v->layout->nest->parent == &v->layout->outer) build_contributions(v);
}
static void discretionary_breaks(VM *v, CvmList *list) {
    bool math = false;
    for (CvmNode *space = list->first; space; space = space->next) {
        if (space->kind == L_MATH) math = !math;
        if (math || space->kind != L_GLUE) continue;
        CvmNode *p = space->next;
        while (p && (p->kind == L_WHATSIT || (is_glyph(p) && !v->im->eq[LC + p->glyph.chars[0]].val)))
            p = p->next;
        if (!is_glyph(p)) continue;
        T font = p->glyph.font, len = 0;
        int32_t hyphen = v->font[font].hyphen;
        if ((unsigned)hyphen > 255 || !glyph(v, font, hyphen)) continue;
        Byte word[63];
        CvmNode *after[64] = {};
        for (; p && len < 63; p = p->next) {
            if (p->kind == L_KERN && p->shift) continue;
            if (!is_glyph(p) || p->glyph.font != font || len + p->glyph.len > 63) break;
            T i = 0;
            while (i < p->glyph.len && v->im->eq[LC + p->glyph.chars[i]].val) i++;
            if (i < p->glyph.len) break;
            memcpy(word + len, p->glyph.chars, i);
            len += i;
            after[len] = p;
        }
        if (!len || (v->im->eq[LC + word[0]].val != word[0] && v->im->eq[PARAM + 47].val <= 0)) continue;
        uint64_t points = cvm_hyphens(v, word, len);
        for (T i = 1; i < len; i++) {
            if (!after[i] || !(points & (1ull << i))) continue;
            CvmNode *disc = make_glyph(v, font, hyphen);
            disc->kind = L_DISC;
            disc->prev = after[i];
            disc->next = after[i]->next;
            disc->next->prev = disc;
            after[i]->next = disc;
        }
    }
}
#include "cvm_microtype.h"
static bool break_paragraph(VM *v, bool before_display) {
    CvmList nodes = pop_nest(v)->nodes;
    if (!nodes.first) return false;
    if (nodes.last->kind == L_GLUE) take_last(&nodes);
    append(&nodes, penalty_node(v, 10000));
    append(&nodes, glue_node(v, glue_at(v, GPARAM + 14)));
    discretionary_breaks(v, &nodes);
    int n = 0;
    for (CvmNode *p = nodes.first; p; p = p->next) n++;
    CvmItem *items = layout_alloc(v, n * sizeof *items);
    int *ends = layout_alloc(v, (n + 1) * sizeof *ends);
    int i = 0;
    bool math = false;
    for (CvmNode *p = nodes.first; p; p = p->next) {
        CvmItem item = {.kind = CVM_BOX, .width = p->kind == L_WHATSIT ? 0 : p->w};
        if (p->kind == L_MATH) math = !math;
        if (p->kind == L_GLUE) {
            Glue g = p->glue;
            item = (CvmItem){.kind = math ? CVM_MATH_GLUE : CVM_GLUE, .width = g.width, .stretch = g.stretch, .shrink = g.shrink,
                             .grow = g.grow, .reduce = g.reduce};
        } else if (p->kind == L_KERN) item.kind = CVM_KERN;
        else if (p->kind == L_PENALTY) {
            item.kind = CVM_PENALTY;
            item.penalty = p->penalty;
        } else if (p->kind == L_DISC) item.kind = p->glyph.len ? CVM_HYPHEN : CVM_EXPLICIT_HYPHEN;
        if (v->im->eq[PARAM + 67].val > 1) {
            FontAdjustment *a = expansion_capacity(v, p, &item.expand, &item.contract);
            if (a) {
                item.steps_up = a->stretch / a->step;
                item.steps_down = a->shrink / a->step;
            }
        }
        if (v->im->eq[PARAM + 68].val > 1) {
            item.left = margin_width(v, p, false);
            item.right = item.kind == CVM_HYPHEN ? protrusion(v, p, true) : margin_width(v, p, true);
        }
        items[i++] = item;
    }
    int lines = cvm_break_lines(v, items, n, ends);
    if (lines <= 0) fail(v, CAPACITY);
    Eq *eq = v->im->eq;
    T *shape = eq[SHAPE].val ? v->im->pool + eq[SHAPE].val : NULL;
    Glue left = glue_at(v, GPARAM + 7), right = glue_at(v, GPARAM + 8);
    i = 0;
    for (int line = 1; line <= lines; line++) {
        int end = ends[line - 1];
        CvmList row = {}, marks = {};
        if (left.width || left.stretch || left.shrink) append(&row, glue_node(v, left));
        CvmNode *first = nodes.first;
        while (i < end) {
            CvmNode *p = take_first(&nodes);
            if (p->kind == L_MARK || p->kind == L_INSERT) append(&marks, p);
            else if (p->kind == L_ADJUST) {
                for (CvmNode *q = p->box.contents.first; q; q = q->next) append(&marks, duplicate(v, q));
            } else if (p->kind != L_DISC) append(&row, p);
            i++;
        }
        bool broken = i < n && cvm_hyphen_break(items[i].kind);
        if (i < n) {
            CvmNode *p = take_first(&nodes);
            if (items[i].kind == CVM_HYPHEN) {
                p->kind = L_CHAR;
                append(&row, p);
            }
            i++;
            while (i < n && cvm_discardable(items[i].kind)) {
                take_first(&nodes);
                i++;
            }
        }
        CvmNode *last = row.last;
        if (last && last->kind == L_GLUE && line == lines) last = last->prev;
        append(&row, glue_node(v, right));
        int32_t width = checked(v, cvm_break_width(v, shape, line));
        if (v->im->eq[PARAM + 67].val || v->im->eq[PARAM + 68].val)
            adjust_line(v, &row, width, first, last);
        CvmNode *box = pack(v, row, false, true, width, 0);
        if (shape) box->shift = shape[2 * ((T)line < *shape ? (T)line : *shape) - 1];
        else if (width != eq[DPARAM + 3].val && eq[DPARAM + 17].val > 0) box->shift = eq[DPARAM + 17].val;
        if (line == lines) v->layout->last_line = box;
        append_current(v, box);
        while (marks.first) append(&v->layout->nest->nodes, take_first(&marks));
        update_last(v);
        if (line < lines) {
            int64_t penalty = eq[PARAM + 29].val;
            if (line == 1) penalty += eq[PARAM + 23].val;
            if (line == lines - 1) penalty += eq[PARAM + (before_display ? 25 : 24)].val;
            if (broken) penalty += eq[PARAM + 26].val;
            if (penalty) append_current(v, penalty_node(v, checked(v, penalty)));
        }
    }
    eq[L_GRAF].val = lines;
    return true;
}
static void end_paragraph(VM *v) {
    if (v->layout->nest->mode != L_PAR) {
        if (!horizontal(v)) normal_paragraph(v);
        return;
    }
    if (!break_paragraph(v, false)) return;
    normal_paragraph(v);
    build_page(v);
}
static void layout_kern(VM *v, int kind) {
    CvmList *list = &v->layout->nest->nodes;
    if (kind >= 12) {
        int type = kind == 12 ? L_GLUE : kind == 13 ? L_PENALTY : L_KERN;
        if (list->last && list->last->kind == type) take_last(list);
        update_last(v);
    } else if (kind == 11) {
        append_current(v, penalty_node(v, number(v)));
        build_page(v);
    } else if (!kind) {
        CvmNode *p = node(v, L_KERN);
        p->w = dimension(v);
        append_current(v, p);
    } else {
        Glue g;
        if (kind < 3) g = glue(v, false);
        else {
            g = (Glue){.stretch = kind >= 9 ? -65536 : 65536, .grow = kind == 4 || kind == 7 ? 2 : 1};
            if (kind == 5 || kind == 8) g.shrink = 65536, g.reduce = 1;
        }
        append_current(v, glue_node(v, g));
    }
}
static CvmNode *scan_rule(VM *v, bool horizontal_rule) {
    CvmNode *p = node(v, L_RULE);
    p->w = horizontal_rule ? L_RUNNING : 26214;
    p->h = horizontal_rule ? 26214 : L_RUNNING;
    p->d = horizontal_rule ? 0 : L_RUNNING;
    for (;;) {
        if (keyword(v, "width")) p->w = dimension(v);
        else if (keyword(v, "height")) p->h = dimension(v);
        else if (keyword(v, "depth")) p->d = dimension(v);
        else break;
    }
    return p;
}
static void layout_rule(VM *v, bool horizontal_rule) {
    append_current(v, scan_rule(v, horizontal_rule));
    if (horizontal_rule) build_page(v);
}
static Eq scan_box(VM *v) {
    Eq e;
    do e = meaning(v, skip(v)); while (e.op == Relax);
    return e;
}
static bool horizontal_glue(int kind) {
    return kind == 1 || (kind >= 3 && kind <= 5) || kind == 9;
}
static bool vertical_glue(int kind) {
    return kind == 2 || (kind >= 6 && kind <= 8) || kind == 10;
}
static void finish_leader(VM *v, CvmNode *body, int placement) {
    Eq glue = scan_box(v);
    if (glue.op != Kern || !(horizontal(v) ? horizontal_glue(glue.val) : vertical_glue(glue.val))) fail(v, BAD);
    layout_kern(v, glue.val);
    CvmNode *p = v->layout->nest->nodes.last;
    p->leader = body;
    p->placement = placement;
}
static void layout_box(VM *v, Eq e, T slot, bool global, int32_t shift) {
    if (e.op == Unsupported && e.val == 39) {
        deliver_box(v, split_box(v), slot, global, shift);
        return;
    }
    if (e.op != Box) fail(v, UNSUPPORTED);
    if (e.val >= 3) {
        CvmNode *p = NULL;
        CvmList *list = &v->layout->nest->nodes;
        if (e.val == 7) {
            if (is_box(list->last)) p = take_last(list);
            update_last(v);
        } else {
            T source = BOXES + bounded(v, 32768);
            p = stored_box(v, source);
            // Consumption empties the current binding without changing the level saved by setbox.
            if (e.val != 4 && e.val < 8) v->im->eq[source].val = 0;
            if (e.val >= 5) {
                if (slot || shift) fail(v, BAD);
                if (!p) return;
                if (p->box.missing_contents) fail(v, UNSUPPORTED);
                if ((p->kind == L_HBOX) != horizontal(v) || (p->kind == L_HBOX) != (e.val == 5 || e.val == 8))
                    fail(v, BAD);
                for (CvmNode *q = p->box.contents.first; q; q = q->next) append(list, duplicate(v, q));
                update_last(v);
                return;
            }
            if (p) p = duplicate(v, p);
        }
        deliver_box(v, p, slot, global, shift);
        return;
    }
    bool exact = keyword(v, "to");
    int32_t amount = exact || keyword(v, "spread") ? dimension(v) : 0;
    group_start(v);
    CvmNest *n = push_nest(v, e.val ? L_VERTICAL : L_HORIZONTAL);
    n->slot = slot;
    n->global = global;
    n->shift = shift;
    n->vtop = e.val == 2;
    n->amount = amount;
    n->exact = exact;
    layout_group(v, n);
    if (e.val) normal_paragraph(v);
    list(v, v->im->eq[TPARAM + (e.val ? 3 : 2)].val, false);
}
#include "cvm_math.h"
#include "cvm_alignment.h"
static void layout_close(VM *v) {
    CvmNest *n = v->layout->nest;
    if (n->mode == L_PAR && n->parent->level == v->depth) {
        end_paragraph(v);
        n = v->layout->nest;
    }
    if (n->level == v->depth && n->mode == L_VERTICAL) n->maxdepth = v->im->eq[DPARAM + 7].val;
}
static void layout_closed(VM *v) {
    CvmNest *n = v->layout->nest;
    if (n->level <= v->depth) return;
    pop_nest(v);
    if (n->formula) {
        math_close(v, n);
        return;
    }
    if (n->mode == L_INSERTION) {
        CvmNode *p = pack(v, n->nodes, true, false, 0, INT_MAX);
        p->kind = L_INSERT;
        p->shift = n->slot;
        p->w = 0;
        append_current(v, p);
        build_page(v);
        return;
    }
    if (n->mode == L_VADJUST) {
        CvmNode *p = node(v, L_ADJUST);
        p->box.contents = n->nodes;
        append_current(v, p);
        return;
    }
    if (n->mode == L_NOALIGN) {
        CvmNode *material = node(v, L_ADJUST);
        material->box.contents = n->nodes;
        append(&n->parent->alignment->rows, material);
        start_cell(v, true);
        return;
    }
    if (n->mode == L_CELL || n->mode == L_VCELL) {
        close_cell(v, n);
        return;
    }
    if (n->mode == L_ALIGNMENT) {
        close_alignment(v, n);
        return;
    }
    if (n->mode == L_OUTPUT) {
        if (v->im->eq[BOXES + 255].val) fail(v, BAD);
        prepend(&v->layout->outer.nodes, n->nodes);
        build_contributions(v);
        return;
    }
    if (n->mode != L_HORIZONTAL && n->mode != L_VERTICAL) fail(v, UNSUPPORTED);
    CvmNode *p = pack(v, n->nodes, n->mode == L_VERTICAL, n->exact, n->amount, n->maxdepth);
    if (n->center) {
        int64_t total = (int64_t)p->h + p->d;
        p->h = checked(v, math_param(v, n->parent->formula->style, 22) + (total + 1) / 2);
        p->d = checked(v, total - p->h);
    }
    if (n->vtop) {
        CvmNode *first = n->nodes.first;
        int32_t height = is_box(first) || (first && first->kind == L_RULE) ? first->h : 0;
        p->d = checked(v, (int64_t)p->d + p->h - height);
        p->h = height;
    }
    deliver_box(v, p, n->slot, n->global, n->shift);
}
static void layout_extra(VM *v, int code) {
    if (v->math_mode && math_command(v, code)) return;
    CvmNode *p;
    switch (code) {
    case 1:
    case 58: {
        p = node(v, L_MARK);
        p->mark.index = code == 1 ? bounded(v, 32768) : 0;
        T start = v->nt;
        full_group(v, false);
        p->mark.tokens = store(v, start, 0);
        append_current(v, p);
        break;
    }
    case 12: {
        if (!v->math_mode) fail(v, BAD);
        enter(v);
        int32_t mu = measure(v, true, NULL);
        v->rec--;
        int32_t quad = v->font[v->im->eq[FAMILY + 2].val].param[6];
        if (!quad) fail(v, BAD);
        p = node(v, L_KERN);
        p->w = checked(v, (int64_t)mu * (quad / 18) / 65536);
        append_current(v, p);
        break;
    }
    case 60:
    case 61:
    case 62: {
        Eq e = scan_box(v);
        if (e.op == Rule) finish_leader(v, scan_rule(v, e.val), code - 60);
        else layout_box(v, e, L_LEADER + code - 60, false, 0);
        break;
    }
    case 38:
        if (!v->math_mode) fail(v, BAD);
        layout_box(v, (Eq){.op = Box, .val = 1}, 0, false, 0);
        v->layout->nest->center = true;
        break;
    case 39: layout_box(v, (Eq){.op = Unsupported, .val = code}, 0, false, 0); break;
    case 45:
    case 46: end_cell(v, true, false); break;
    case 52: case 53: start_alignment(v, code == 53); break;
    case 56: end_cell(v, false, true); break;
    case 47: {
        T slot = bounded(v, 255);
        group_start(v);
        CvmNest *insert = push_nest(v, L_INSERTION);
        insert->slot = slot;
        layout_group(v, insert);
        normal_paragraph(v);
        break;
    }
    case 48: layout_box(v, scan_box(v), L_SHIP, false, 0); break;
    case 49: layout_special(v, false); break;
    case PDF_LITERAL_CODE: layout_special(v, true); break;
    case P_OBJ ... P_NO_BUILTIN_UNICODE: control(v, code); break;
    case 51: layout_character(v, bounded(v, 256)); break;
    case 71:
    case 72:
    case 73:
    case 74: {
        int32_t shift = dimension(v);
        layout_box(v, scan_box(v), 0, false, code & 1 ? -shift : shift);
        break;
    }
    case 59:
        if (!horizontal(v)) fail(v, BAD);
        group_start(v);
        layout_group(v, push_nest(v, L_VADJUST));
        normal_paragraph(v);
        break;
    case 100: {
        FontAdjustment *a = adjustment(v, font_id(v));
        a->stretch = bounded(v, 1001);
        a->shrink = bounded(v, 1001);
        a->step = bounded(v, 1001);
        if (!a->step || !keyword(v, "autoexpand")) fail(v, UNSUPPORTED);
        break;
    }
    case 76: layout_kern(v, 14); break;
    case 77: layout_space(v, true); break;
    case 78: {
        CvmNode *last = v->layout->nest->nodes.last;
        if (is_glyph(last)) {
            p = node(v, L_KERN);
            p->w = glyph(v, last->glyph.font, last->glyph.code)[3];
            append_current(v, p);
        }
        break;
    }
    default: fail(v, UNSUPPORTED);
    }
}
static bool layout_switch(VM *v, T t, Eq e) {
    bool horizontal_command = (e.op == Kern && horizontal_glue(e.val)) ||
                              (e.op == Box && (e.val == 5 || e.val == 8)) || (e.op == Rule && !e.val) ||
                              (e.op == Unsupported && (e.val == 51 || e.val == 71 || e.val == 72 || e.val == 77));
    bool vertical_command = (e.op == Kern && vertical_glue(e.val)) ||
                            (e.op == Box && (e.val == 6 || e.val == 9)) || (e.op == Rule && e.val) ||
                            (e.op == Unsupported && (e.val == 73 || e.val == 74));
    if (horizontal_command && !horizontal(v)) {
        back(v, t);
        start_paragraph(v, true);
        return true;
    }
    if (vertical_command && horizontal(v)) {
        if (v->layout->nest->mode != L_PAR) fail(v, BAD);
        back(v, t);
        end_paragraph(v);
        return true;
    }
    return false;
}
static bool layout_end(VM *v, T t) {
    Layout *l = v->layout;
    if (!t) t = l->end_token;
    if (l->nest->mode == L_PAR) {
        back(v, t);
        end_paragraph(v);
        return false;
    }
    if (l->nest != &l->outer) fail(v, BAD);
    if (!l->page.first && !l->outer.nodes.first && !v->im->eq[PARAM + 79].val) return true;
    back(v, t);
    CvmNode *box = node(v, L_HBOX);
    box->w = v->im->eq[DPARAM + 3].val;
    append_current(v, box);
    append_current(v, glue_node(v, (Glue){.stretch = 65536, .grow = 2}));
    append_current(v, penalty_node(v, -1073741824));
    build_page(v);
    return false;
}
static void layout_init(VM *v, bool load) {
    Layout *l = v->layout = calloc(1, sizeof *l);
    if (!l) fail(v, CAPACITY);
    l->nest = &l->outer;
    l->colors[0] = (ColorStack){.page = true, .kind = CVM_LITERAL_DIRECT};
    page_dimensions(v, &l->state);
    Eq *eq = v->im->eq;
    eq[L_PREV].val = L_IGNORE;
    eq[L_SPACE].val = 1000;
    if (!load) {
        eq[DPARAM + 22].val = eq[DPARAM + 23].val = 4736286;
        eq[DPARAM + 7].val = 1073741823;
    }
    static const struct { const char *name; int op, val; } extensions[] = {
        {"pdfliteral", Unsupported, PDF_LITERAL_CODE},
        {"pdfescapehex", PdfString, 2}, {"pdfunescapehex", PdfString, 3},
        {"leftmarginkern", Internal, 19}, {"rightmarginkern", Internal, 20},
        {"lpcode", FontParam, 3}, {"rpcode", FontParam, 4}, {"efcode", FontParam, 5},
        {"pdffontexpand", Unsupported, 100},
        {"fontcharwd", Internal, 15}, {"fontcharht", Internal, 16},
        {"fontchardp", Internal, 17}, {"fontcharic", Internal, 18},
        {"pdflinkmargin", Alias, DPARAM + 36}, {"pdffontattr", Unsupported, P_FONTATTR},
        {"pdfnobuiltintounicode", Unsupported, P_NO_BUILTIN_UNICODE},
        {"pdfximage", Unsupported, P_XIMAGE}, {"pdfrefximage", Unsupported, P_REFXIMAGE},
        {"pdflastximage", Internal, 22}, {"pdflastobj", Internal, 12}, {"pdflastlink", Internal, 21},
        {"pdflastxpos", Internal, 13}, {"pdflastypos", Internal, 14},
        {"pdfobj", Unsupported, P_OBJ},
        {"pdfrefobj", Unsupported, P_REFOBJ},
        {"pdfcatalog", Unsupported, P_CATALOG},
        {"pdfinfo", Unsupported, P_INFO},
        {"pdfnames", Unsupported, P_NAMES},
        {"pdfdest", Unsupported, P_DEST},
        {"pdfstartlink", Unsupported, P_STARTLINK},
        {"pdfendlink", Unsupported, P_ENDLINK},
        {"pdfoutline", Unsupported, P_OUTLINE},
        {"pdfsavepos", Unsupported, P_SAVEPOS},
        {"pdfcolorstack", Unsupported, P_COLORSTACK},
        {"pdfcolorstackinit", PdfString, 4},
        {"pdfxform", Unsupported, P_XFORM}, {"pdfrefxform", Unsupported, P_REFXFORM},
        {"pdflastxform", Internal, 23},
        {"pdfsave", Unsupported, P_SAVE},
        {"pdfrestore", Unsupported, P_RESTORE},
        {"pdfsetmatrix", Unsupported, P_SETMATRIX},
        {"currentgrouptype", Internal, 11},
        {"gluestretchorder", Internal, 7}, {"glueshrinkorder", Internal, 8},
        {"gluestretch", Internal, 9}, {"glueshrink", Internal, 10},
        {"spacefactor", Alias, L_SPACE}, {"prevgraf", Alias, L_GRAF}, {"lastkern", Internal, 6},
        {"pagegoal", Alias, L_GOAL}, {"pagetotal", Alias, L_GOAL + 1}, {"pagestretch", Alias, L_GOAL + 2},
        {"pagefilstretch", Alias, L_GOAL + 3}, {"pagefillstretch", Alias, L_GOAL + 4},
        {"pagefilllstretch", Alias, L_GOAL + 5}, {"pageshrink", Alias, L_GOAL + 6},
        {"pagedepth", Alias, L_GOAL + 7}, {"insertpenalties", Alias, PARAM + 82},
        {"topmark", MarkValue, 0}, {"firstmark", MarkValue, 1}, {"botmark", MarkValue, 2},
        {"splitfirstmark", MarkValue, 3}, {"splitbotmark", MarkValue, 4}, {"topmarks", MarkValue, 5},
        {"firstmarks", MarkValue, 6}, {"botmarks", MarkValue, 7}, {"splitfirstmarks", MarkValue, 8},
        {"splitbotmarks", MarkValue, 9}, {" ", Unsupported, 77}, {"/", Unsupported, 78}, {"@@italiccorr", Unsupported, 78}
    };
    for (size_t i = 0; i < sizeof extensions / sizeof *extensions; i++) {
        const char *name = extensions[i].name;
        T key = intern(v, (const Byte *)name, strlen(name), true) - CS;
        Eq e = {.op = extensions[i].op, .val = extensions[i].val};
        if (!eq[key].op) eq[key] = e;
        char alias[64];
        int len = snprintf(alias, sizeof alias, "tex_%s:D", name);
        T t = intern(v, (const Byte *)alias, len, false);
        if (t && !eq[t - CS].op) eq[t - CS] = e;
    }
    for (T i = 256; i < v->im->count; i++)
        if (eq[i].op == End) {
            l->end_token = i + CS;
            break;
        }
}
static bool layout_mode(VM *v, int test) {
    if (v->layout->expanding_output) return false;
    if (test != 3) return test == (v->math_mode ? 2 : horizontal(v));
    if (v->math_mode) return !v->display;
    int mode = v->layout->nest->mode;
    return mode != L_OUTER && mode != L_PAR;
}

static int layout_group_type(VM *v) {
    if (!v->depth) return 0;
    CvmNest *n = v->layout->nest;
    if (v->math_mode && n->math_level == v->depth) return 15;
    if (n->mode == L_PAR) n = n->parent;
    if (n->level != v->depth) return v->group[v->depth - 1] & 1 ? 14 : 1;
    switch (n->mode) {
    case L_OUTPUT: return 8;
    case L_INSERTION:
    case L_VADJUST: return 11;
    case L_VERTICAL: return n->vtop ? 5 : 4;
    case L_HORIZONTAL: return 2;
    case L_ALIGNMENT:
    case L_VCELL:
    case L_CELL: return 6;
    default: return 0;
    }
}
