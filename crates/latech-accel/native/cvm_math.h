typedef struct MathAtom {
    int type, code, decoration, left, right;
    enum { OP_DISPLAY_LIMITS, OP_LIMITS, OP_NO_LIMITS } limits;
    CvmList body, sub, sup;
} MathAtom;
typedef struct MathList {
    CvmList numerator, equation;
    int style, pending, forced, thickness, eqno;
    int decoration, operand, left, right;
    bool display, fraction, aligned, paired, closed;
    int64_t pre_display;
    LineSpacing spacing;
} MathList;

static void math_begin(VM *v, bool group, bool display) {
    CvmNest *parent = v->layout->nest;
    if (display && parent->mode == L_PAR) {
        v->layout->last_line = NULL;
        break_paragraph(v, true);
    }
    CvmNest *n = push_nest(v, group ? L_FIELD : L_FORMULA);
    layout_group(v, n);
    n->math_level = n->level;
    MathList *m = n->formula = layout_alloc(v, sizeof *m);
    m->style = group ? parent->formula->style : !display;
    if (group && parent->formula->pending) m->style = m->style >= 2 ? 3 : 2;
    m->forced = -1;
    m->display = display;
    if (display && v->layout->last_line) {
        CvmNode *line = v->layout->last_line;
        int64_t width = line->shift + 2LL * v->font[v->im->eq[CURRENT_FONT].val].param[6];
        for (CvmNode *p = line->box.contents.first; p; p = p->next) {
            if (p->kind == L_WHATSIT || p->kind == L_PENALTY) continue;
            if (p->kind == L_GLUE && ((p->glue.stretch && line->box.order == p->glue.grow + 1) ||
                                     (p->glue.shrink && line->box.order == -p->glue.reduce - 1)))
                width = INT_MAX;
            width += p->w;
            if (is_box(p) || is_glyph(p) || p->kind == L_RULE || (p->kind == L_GLUE && p->leader))
                m->pre_display = width;
        }
    }
    v->math_mode = true;
    v->display = display;
    if (!group) {
        set(v, PARAM + 48, (Eq){.val = -1}, false);
        if (display) {
            set(v, DPARAM + 14, (Eq){.val = v->im->eq[DPARAM + 3].val}, false);
            set(v, DPARAM + 15, (Eq){}, false);
        }
        list(v, v->im->eq[TPARAM + (display ? 6 : 5)].val, false);
        if (display && n->parent == &v->layout->outer) build_contributions(v);
    }
}
static MathAtom *math_add(VM *v, int code, CvmList body) {
    CvmNest *n = v->layout->nest;
    MathList *m = n->formula;
    if (!m) fail(v, BAD);
    int type = code < 0 ? 0 : code >> 12;
    if (type == 7) {
        type = 0;
        int family = v->im->eq[PARAM + 48].val;
        if ((unsigned)family < 16) code = (code & 255) + family * 256;
    }
    if (m->forced >= 0) type = m->forced;
    m->forced = -1;
    CvmNode *p = node(v, L_MATH);
    p->atom = layout_alloc(v, sizeof *p->atom);
    *p->atom = (MathAtom){.code = code, .type = type, .body = body};
    p->atom->decoration = m->decoration;
    p->atom->left = m->operand;
    m->decoration = 0;
    if (m->pending) {
        MathAtom *base = n->nodes.last->atom;
        CvmList *field = m->pending == 7 ? &base->sup : &base->sub;
        if (field->first) fail(v, BAD);
        append(field, p);
        m->pending = 0;
    } else append_current(v, p);
    return p->atom;
}
static void math_script(VM *v, int catcode) {
    CvmNest *n = v->layout->nest;
    if (!v->math_mode || !n->formula || n->formula->pending) fail(v, BAD);
    if (!n->nodes.last || n->nodes.last->kind != L_MATH || !n->nodes.last->atom ||
        n->nodes.last->atom->code == -3) math_add(v, -1, (CvmList){});
    n->formula->pending = catcode;
}
static void math_char(VM *v, T ch) {
    int code = v->im->eq[MC + (ch & 255)].val;
    if (code == 32768) back(v, CS + (ch & 255));
    else if ((unsigned)code > 32767) fail(v, BAD);
    else math_add(v, code, (CvmList){});
}
static CvmNode *math_kern(VM *v, int64_t width) {
    CvmNode *p = node(v, L_KERN);
    p->w = checked(v, width);
    return p;
}
static int math_font(VM *v, int style, int family) {
    int size = style > 1 ? style - 1 : 0;
    return v->im->eq[FAMILY + size * 16 + family].val;
}
static int32_t math_param(VM *v, int style, int index) {
    return v->font[math_font(v, style, 2)].param[index];
}
static int32_t math_mu(VM *v, int32_t amount, int64_t mu) {
    int64_t fraction = (mu % 65536 + 65536) % 65536;
    int64_t value = (mu - fraction) / 65536 * amount + fraction * amount / 65536;
    if (value <= -1073741824 || value >= 1073741824) fail(v, ARITH);
    return value;
}
static CvmNode *math_glue(VM *v, Glue g, int style) {
    int64_t mu = math_param(v, style, 6) / 18;
    g.width = math_mu(v, g.width, mu);
    if (!g.grow) g.stretch = math_mu(v, g.stretch, mu);
    if (!g.reduce) g.shrink = math_mu(v, g.shrink, mu);
    return glue_node(v, g);
}
static int32_t math_rule(VM *v, int style) {
    return v->font[math_font(v, style, 3)].param[8];
}
static CvmNode *math_box(VM *, CvmList, int, bool, bool);
static int64_t math_half(int64_t x) {
    return x / 2 + (x % 2 > 0);
}

static CvmNode *math_fraction(VM *v, CvmList numerator, CvmList denominator, int style, bool cramped, int32_t thickness) {
    int smaller = style < 3 ? style + 1 : 3;
    CvmNode *a = math_box(v, numerator, smaller, cramped, false);
    CvmNode *b = math_box(v, denominator, smaller, true, false);
    int32_t width = a->w > b->w ? a->w : b->w;
    int64_t axis = math_param(v, style, 22), rule = math_rule(v, style);
    int64_t t = thickness < 0 ? rule : thickness;
    int64_t half = math_half(t);
    int64_t up = math_param(v, style, !style ? 8 : t ? 9 : 10);
    int64_t down = math_param(v, style, !style ? 11 : 12);
    if (t) {
        int64_t gap = (!style ? 3 : 1) * t;
        if (up - a->d < axis + half + gap) up = axis + half + gap + a->d;
        if (down - b->h < half + gap - axis) down = half + gap - axis + b->h;
    } else {
        int64_t missing = (!style ? 7 : 3) * rule - (up - a->d + down - b->h);
        if (missing > 0) up += (missing + 1) / 2, down += (missing + 1) / 2;
    }
    CvmList row = {};
    int32_t pad = v->im->eq[DPARAM + 10].val;
    append(&row, math_kern(v, pad));
    a->shift = checked(v, -up);
    b->shift = checked(v, down);
    int64_t left = ((int64_t)width - a->w) / 2, right = ((int64_t)width - b->w) / 2;
    append(&row, math_kern(v, left));
    append(&row, a);
    append(&row, math_kern(v, -left - a->w));
    if (t) {
        CvmNode *line = node(v, L_RULE);
        line->w = width;
        line->h = checked(v, axis + half);
        line->d = checked(v, t - line->h);
        append(&row, line);
        append(&row, math_kern(v, -(int64_t)width));
    }
    append(&row, math_kern(v, right));
    append(&row, b);
    append(&row, math_kern(v, (int64_t)width - b->w - right + pad));
    return pack(v, row, false, false, 0, 0);
}
static int scan_delimiter(VM *v) {
    Eq e = meaning(v, skip(v));
    if (e.op == Unsupported && e.val == 14) return bounded(v, 1 << 27) & 0xffffff;
    if (e.op == Character) {
        int32_t code = v->im->eq[DC + (e.val & 255)].val;
        if (code >= 0) return code;
    }
    fail(v, BAD);
}

// Each half of a delimiter code gives a family and character. Follow the
// TFM next-larger chain in each family until the glyph covers the formula.
static CvmNode *math_delimiter(VM *v, int code, int style, int64_t minimum) {
    if (!code) return math_kern(v, v->im->eq[DPARAM + 10].val);
    T selected = 0, slot = 0;
    int64_t largest = -1;
    for (int offset = 12; offset >= 0; offset -= 12) {
        int spec = (code >> offset) & 4095;
        if (!spec) continue;
        for (int size = style; size >= 1; size--) {
            T font = math_font(v, size, spec >> 8);
            if (!font) continue;
            CvmPairFont *t = &cvm_shaping_get(v)->fonts[font];
            if (!t->info) cvm_pair_load(v, t, font);
            T ch = spec & 255;
            for (int count = 0; count <= 256; count++) {
                if (count == 256) fail(v, FILE_ERROR);
                const T *m = glyph(v, font, ch);
                if (!m || !cvm_pair_glyph(t, ch)) break;
                int64_t extent = (int32_t)m[1] + (int64_t)(int32_t)m[2];
                if (extent > largest) {
                    selected = font;
                    slot = ch;
                    largest = extent;
                    if (extent >= minimum) goto found;
                }
                const Byte *info = t->info + (ch - t->first) * 4;
                if ((info[2] & 3) == 3) fail(v, UNSUPPORTED);
                if ((info[2] & 3) != 2) break;
                ch = info[3];
            }
        }
    }
found:
    if (!selected) fail(v, FILE_ERROR);
    CvmList row = {};
    append(&row, make_glyph(v, selected, slot));
    return pack(v, row, false, false, glyph(v, selected, slot)[3], 0);
}
static CvmNode *math_decorate(VM *v, MathAtom *a, CvmNode *base, int style) {
    CvmList row = {};
    if (a->decoration == 25) {
        int64_t axis = math_param(v, style, 22);
        int64_t delta = base->h - axis;
        if (delta < base->d + axis) delta = base->d + axis;
        int64_t minimum = delta / 500 * v->im->eq[PARAM + 49].val;
        int64_t alternate = 2 * delta - v->im->eq[DPARAM + 9].val;
        if (alternate > minimum) minimum = alternate;
        for (int i = 0; i < 2; i++) {
            CvmNode *b = math_delimiter(v, i ? a->right : a->left, style ? style : 1, minimum);
            b->shift = checked(v, ((int64_t)b->h - b->d) / 2 - axis);
            append(&row, b);
            if (!i) append(&row, base);
        }
    } else if (a->decoration == 2) {
        T id = math_font(v, style, (a->left >> 8) & 15);
        CvmNode *accent = make_glyph(v, id, a->left & 255);
        if (!accent) fail(v, FILE_ERROR);
        int64_t x = ((int64_t)base->w - accent->w) / 2;
        MathAtom *nucleus = a;
        if (a->code < 0 && a->body.first && a->body.first == a->body.last &&
            a->body.first->kind == L_MATH && a->body.first->atom) nucleus = a->body.first->atom;
        if (nucleus->code >= 0) {
            T f = math_font(v, style, nucleus->code >> 8 & 15);
            int32_t kern;
            if ((unsigned)v->font[f].skew < 256 && cvm_pair(v, f, nucleus->code & 255, v->font[f].skew, &kern) == 2)
                x += kern;
        }
        CvmNode *top = pack(v, (CvmList){accent, accent}, false, false, 0, 0);
        int64_t ex = v->font[id].param[5];
        top->shift = checked(v, base->h > ex ? ex - base->h : 0);
        append(&row, math_kern(v, x));
        append(&row, top);
        append(&row, math_kern(v, -x - top->w));
        append(&row, base);
    } else {
        int64_t rule = math_rule(v, style);
        int64_t gap = 3 * rule;
        if (a->decoration == 24) {
            gap = rule + llabs(style ? rule : math_param(v, style, 5)) / 4;
            int64_t height = (int64_t)base->h + base->d;
            CvmNode *radical = math_delimiter(v, a->left, style ? style : 1, height + gap + rule);
            if (radical->d > height + gap) gap += math_half(radical->d - height - gap);
            radical->shift = checked(v, -((int64_t)base->h + gap));
            rule = radical->h;
            append(&row, radical);
        }
        CvmNode *line = node(v, L_RULE);
        line->w = base->w;
        line->h = checked(v, (int64_t)base->h + gap + rule);
        line->d = checked(v, rule - line->h);
        append(&row, line);
        append(&row, math_kern(v, -(int64_t)base->w));
        append(&row, base);
        CvmNode *box = pack(v, row, false, false, 0, 0);
        box->h = checked(v, (int64_t)line->h + rule);
        return box;
    }
    return pack(v, row, false, false, 0, 0);
}
static CvmNode *math_limits(VM *v, CvmNode *body, CvmNode *sup, CvmNode *sub, int style, int64_t italic) {
    const int32_t *spacing = v->font[math_font(v, style, 3)].param;
    if (body->shift) body = pack(v, (CvmList){body, body}, false, false, 0, 0);
    int32_t width = body->w;
    if (sup && sup->w > width) width = sup->w;
    if (sub && sub->w > width) width = sub->w;
    int64_t height = body->h, depth = body->d;
    CvmList column = {};
    if (sup) {
        int64_t gap = (int64_t)spacing[11] - sup->d;
        if (gap < spacing[9]) gap = spacing[9];
        height += gap + spacing[13] + sup->h + sup->d;
        sup->shift = checked(v, math_half((int64_t)width - sup->w) + math_half(italic));
        append(&column, math_kern(v, spacing[13]));
        append(&column, sup);
        append(&column, math_kern(v, gap));
    }
    body->shift = checked(v, math_half((int64_t)width - body->w));
    append(&column, body);
    if (sub) {
        int64_t gap = (int64_t)spacing[12] - sub->h;
        if (gap < spacing[10]) gap = spacing[10];
        depth += gap + spacing[13] + sub->h + sub->d;
        sub->shift = checked(v, math_half((int64_t)width - sub->w) - math_half(italic));
        append(&column, math_kern(v, gap));
        append(&column, sub);
        append(&column, math_kern(v, spacing[13]));
    }
    CvmNode *box = pack(v, column, true, false, 0, 0);
    box->w = width;
    box->h = checked(v, height);
    box->d = checked(v, depth);
    return box;
}

static void math_typeset(VM *v, CvmList *out, MathAtom *a, int style, bool cramped) {
    CvmNode *base;
    int64_t italic = 0;
    bool op = a->type == 1 && a->code != -2;
    bool stacked = op && (a->limits == OP_LIMITS || (a->limits == OP_DISPLAY_LIMITS && !style));
    if (a->code == -2) base = math_fraction(v, a->body, a->sub, style, cramped, a->type);
    else if (a->code < 0) {
        bool cramped_body = cramped || (a->decoration && a->decoration != 25);
        base = math_box(v, a->body, style, cramped_body, false);
    } else {
        int id = math_font(v, style, (a->code >> 8) & 15);
        T ch = a->code & 255;
        if (op && !style) {
            CvmPairFont *t = &cvm_shaping_get(v)->fonts[id];
            if (!t->info) cvm_pair_load(v, t, id);
            if (!cvm_pair_glyph(t, ch)) fail(v, FILE_ERROR);
            const Byte *info = t->info + (ch - t->first) * 4;
            if ((info[2] & 3) == 2 && cvm_pair_glyph(t, info[3])) ch = info[3];
        }
        base = make_glyph(v, id, ch);
        if (!base) fail(v, FILE_ERROR);
        italic = (int32_t)glyph(v, id, ch)[3];
        if (op) {
            base = pack(v, (CvmList){base, base}, false, false, 0, 0);
            if (stacked) base->w = checked(v, (int64_t)base->w + italic);
            base->shift = checked(v, math_half((int64_t)base->h - base->d) - math_param(v, style, 22));
        }
    }
    if (a->decoration) {
        if (italic && a->decoration != 2) {
            CvmList content = {base, base};
            append(&content, math_kern(v, italic));
            base = pack(v, content, false, false, 0, 0);
            italic = 0;
        }
        base = math_decorate(v, a, base, style);
    }
    if (a->code == -2) {
        append(out, base);
        return;
    }
    int small = style < 2 ? 2 : 3;
    CvmNode *sup = a->sup.first ? math_box(v, a->sup, small, cramped, false) : NULL;
    CvmNode *sub = a->sub.first ? math_box(v, a->sub, small, true, false) : NULL;
    if (stacked) {
        append(out, math_limits(v, base, sup, sub, style, italic));
        return;
    }
    append(out, base);
    if (italic && !sub) append(out, math_kern(v, italic));
    if (!sup && !sub) return;
    int64_t ex = math_param(v, style, 5);
    int64_t up = math_param(v, style, cramped ? 15 : style ? 14 : 13);
    int64_t down = math_param(v, style, sup ? 17 : 16);
    if (is_box(base)) {
        int64_t rise = (int64_t)base->h - base->shift - math_param(v, small, 18);
        int64_t drop = (int64_t)base->d + base->shift + math_param(v, small, 19);
        if (rise > up) up = rise;
        if (drop > down) down = drop;
    }
    if (sup && up < sup->d + ex / 4) up = sup->d + ex / 4;
    if (sub && !sup && down < sub->h - 4 * ex / 5) down = sub->h - 4 * ex / 5;
    if (sup && sub) {
        int64_t gap = 4LL * math_rule(v, style) - (up - sup->d + down - sub->h);
        if (gap > 0) {
            down += gap;
            int64_t correction = 4 * ex / 5 - (up - sup->d);
            if (correction > 0) up += correction, down -= correction;
        }
        append(out, math_kern(v, italic));
    }
    if (sup) {
        sup->shift = checked(v, -up);
        append(out, sup);
    }
    if (sub) {
        if (sup) append(out, math_kern(v, -italic - sup->w));
        sub->shift = checked(v, down);
        append(out, sub);
        if (sup && sup->w + italic > sub->w) append(out, math_kern(v, sup->w + italic - sub->w));
    }
    append(out, math_kern(v, v->im->eq[DPARAM + 11].val));
}
static CvmNode *math_box(VM *v, CvmList list, int style, bool cramped, bool penalties) {
    enter(v);
    static const char *spaces[] = {"01230001", "11030001", "22002002", "33003003",
                                   "00000000", "01230001", "11011111", "11231011"};
    CvmList out = {};
    int prev = -1;
    for (CvmNode *p = list.first; p; p = p->next) {
        if (p->kind != L_MATH) {
            append(&out, p->kind == L_GLUE && p->mu ? math_glue(v, p->glue, style) : duplicate(v, p));
            if (is_box(p)) prev = 0;
            continue;
        }
        MathAtom *a = p->atom;
        if (!a) fail(v, BAD);
        if (a->code == -3) {
            style = a->type;
            cramped = false;
            continue;
        }
        int type = a->code == -2 ? 7 : a->type;
        if (type == 2) {
            CvmNode *q = p->next;
            int next = q && q->kind == L_MATH && q->atom ? q->atom->type : -1;
            if (prev < 0 || (prev >= 1 && prev <= 4) || prev == 6 ||
                next < 0 || next == 3 || next == 5 || next == 6) type = 0;
        }
        if ((unsigned)type > 7) fail(v, BAD);
        if (prev >= 0 && style < 2) {
            int space = spaces[prev][type] - '0';
            if (space) append(&out, math_glue(v, glue_at(v, MUPARAM + space - 1), style));
        }
        math_typeset(v, &out, a, style, cramped);
        if (penalties && (type == 2 || type == 3) && p->next && p->next->kind != L_PENALTY &&
            !(p->next->kind == L_MATH && p->next->atom && p->next->atom->type == 3)) {
            int32_t penalty = v->im->eq[PARAM + (type == 2 ? 21 : 22)].val;
            if (penalty < 10000) append(&out, penalty_node(v, penalty));
        }
        if (!type && a->code >= 0 && !a->sup.first && !a->sub.first && p->next &&
            p->next->kind == L_MATH && p->next->atom) {
            MathAtom *next = p->next->atom;
            if (next->code >= 0 && next->type <= 6 && !((a->code ^ next->code) & 0xf00)) {
                T font = math_font(v, style, a->code >> 8 & 15);
                // TeX treats the first ordinary atom as a text character
                // while testing its neighbour for a ligature or kern.
                if (v->font[font].param[2] && out.last && out.last->kind == L_KERN && out.last->prev &&
                    is_glyph(out.last->prev)) take_last(&out);
                int32_t kern;
                if (cvm_pair(v, font, a->code & 255, next->code & 255, &kern) == 2)
                    append(&out, math_kern(v, kern));
            }
        }
        prev = type;
    }
    v->rec--;
    return pack(v, out, false, false, 0, 0);
}
static CvmList math_list(VM *v, CvmNest *n) {
    MathList *m = n->formula;
    if (m->pending || m->forced >= 0 || m->decoration || (m->paired && !m->closed)) fail(v, BAD);
    if (!m->fraction) return n->nodes;
    CvmNode *p = node(v, L_MATH);
    p->atom = layout_alloc(v, sizeof *p->atom);
    *p->atom = (MathAtom){.code = -2, .type = m->thickness, .body = m->numerator, .sub = n->nodes};
    return (CvmList){p,p};
}
static void math_close(VM *v, CvmNest *n) {
    MathList *m = n->formula;
    CvmList body = math_list(v, n);
    if (n->mode == L_FIELD) {
        MathAtom *a = math_add(v, -1, body);
        if (m->paired) {
            if (a->decoration) fail(v, UNSUPPORTED);
            a->type = 7;
            a->decoration = 25;
            a->left = m->left;
            a->right = m->right;
        }
        return;
    }
    if (m->aligned) {
        append_current(v, penalty_node(v, v->im->eq[PARAM + 27].val));
        append_current(v, glue_node(v, glue_at(v, GPARAM + 3)));
        while (body.first) append_spaced(v, take_first(&body), &m->spacing);
        append_current(v, penalty_node(v, v->im->eq[PARAM + 28].val));
        append_current(v, glue_node(v, glue_at(v, GPARAM + 5)));
        push_nest(v, L_PAR);
        return;
    }
    CvmNode *box = math_box(v, m->eqno ? m->equation : body, !m->display, false, !m->display);
    if (!m->display) {
        int32_t surround = v->im->eq[DPARAM + 12].val;
        CvmNode *start = node(v, L_MATH);
        start->w = surround;
        append_current(v, start);
        while (box->box.contents.first) append_current(v, take_first(&box->box.contents));
        append_current(v, duplicate(v, start));
        v->im->eq[L_SPACE].val = 1000;
        return;
    }
    int32_t width = v->im->eq[DPARAM + 3].val;
    CvmList row = {};
    CvmNode *num = m->eqno ? math_box(v, body, 1, false, false) : NULL;
    int64_t left = ((int64_t)width - box->w) / 2;
    if (num && m->eqno == 17) {
        append(&row, num);
        left -= num->w;
    }
    append(&row, math_kern(v, left));
    append(&row, box);
    if (num && m->eqno == 16) {
        append(&row, math_kern(v, (int64_t)width - left - box->w - num->w));
        append(&row, num);
    }
    append_current(v, penalty_node(v, v->im->eq[PARAM + 27].val));
    int short_skip = left >= m->pre_display && m->eqno != 17;
    append_current(v, glue_node(v, glue_at(v, GPARAM + 3 + short_skip)));
    append_current(v, pack(v, row, false, true, width, 0));
    append_current(v, penalty_node(v, v->im->eq[PARAM + 28].val));
    append_current(v, glue_node(v, glue_at(v, GPARAM + 5 + short_skip)));
    push_nest(v, L_PAR);
}
static bool math_command(VM *v, int code) {
    CvmNest *n = v->layout->nest;
    MathList *m = n->formula;
    if (!m) return false;
    switch (code) {
    case 2: case 24: case 37:
        if (m->decoration) fail(v, UNSUPPORTED);
        m->decoration = code;
        m->operand = code == 37 ? 0 : bounded(v, code == 2 ? 32768 : 1 << 24);
        break;
    case 13: {
        if (m->pending || m->forced >= 0 || m->decoration) fail(v, BAD);
        CvmNode *skip = glue_node(v, glue(v, true));
        skip->mu = true;
        append_current(v, skip);
        break;
    }
    case 14: math_add(v, bounded(v, 1 << 27) >> 12, (CvmList){}); break;
    case 25: {
        int left = scan_delimiter(v);
        math_begin(v, true, false);
        MathList *inner = v->layout->nest->formula;
        inner->paired = true;
        inner->left = left;
        break;
    }
    case 26:
        if (!m->paired || m->closed || n->level != v->depth) fail(v, BAD);
        m->right = scan_delimiter(v);
        m->closed = true;
        back(v, ch(2, '}'));
        break;
    case 27: case 28: case 31: {
        CvmNode *last = n->nodes.last;
        if (m->pending || m->forced >= 0 || m->decoration || !last || last->kind != L_MATH ||
            !last->atom || last->atom->code < -1 || last->atom->type != 1) fail(v, BAD);
        last->atom->limits = code == 27 ? OP_LIMITS : code == 28 ? OP_NO_LIMITS : OP_DISPLAY_LIMITS;
        break;
    }
    case 3: case 5 ... 11: {
        static const int classes[] = {0,0,0,2,0,5,7,1,4,0,6,3};
        m->forced = classes[code];
        break;
    }
    case 4: {
        T choice[4];
        for (int i = 0; i < 4; i++) choice[i] = deferred_group(v);
        list(v, choice[m->style], false);
        break;
    }
    case 16: case 17:
        if (!m->display || m->eqno) fail(v, BAD);
        m->equation = math_list(v, n);
        m->fraction = false;
        n->nodes = (CvmList){};
        m->eqno = code;
        m->style = 1;
        list(v, v->im->eq[TPARAM + 5].val, false);
        break;
    case 18: case 20: case 22:
        if (m->fraction) fail(v, BAD);
        m->fraction = true;
        m->thickness = code == 18 ? dimension(v) : code == 20 ? 0 : -1;
        m->numerator = n->nodes;
        n->nodes = (CvmList){};
        break;
    case 32 ... 35: {
        m->style = code - 32;
        CvmNode *style = node(v, L_MATH);
        style->atom = layout_alloc(v, sizeof *style->atom);
        *style->atom = (MathAtom){.code = -3, .type = m->style};
        append_current(v, style);
        break;
    }
    case 50: math_add(v, bounded(v, 32768), (CvmList){}); break;
    case 51: math_char(v, bounded(v, 256)); break;
    default: return false;
    }
    return true;
}
