static int64_t micro_round(int64_t value, int64_t divisor) {
    return (value + (value < 0 ? -divisor / 2 : divisor / 2)) / divisor;
}

static int32_t protrusion(VM *v, CvmNode *p, bool right) {
    if (!is_glyph(p) && (!p || p->kind != L_DISC)) return 0;
    FontAdjustment *a = v->layout->adjust[p->glyph.font];
    if (!a) return 0;
    int64_t product = (int64_t)v->font[p->glyph.font].param[6] * a->code[right][p->glyph.code];
    return checked(v, (product + (product > 0 ? 500 : 0)) / 1000);
}
static bool margin_transparent(CvmNode *p) {
    return p->kind == L_WHATSIT || p->kind == L_PENALTY || p->kind == L_MARK ||
           p->kind == L_DISC || p->kind == L_ADJUST || p->kind == L_INSERT ||
           (p->kind == L_KERN && (!p->w || p->shift == 1)) ||
           (p->kind == L_MATH && !p->w) ||
           (p->kind == L_HBOX && !p->w && !p->h && !p->d && !p->box.contents.first);
}
static int32_t margin_width(VM *v, CvmNode *p, bool right) {
    while (p && margin_transparent(p)) p = right ? p->prev : p->next;
    if (p && p->kind == L_HBOX && p->box.contents.first) {
        enter(v);
        int32_t width = margin_width(v, right ? p->box.contents.last : p->box.contents.first, right);
        v->rec--;
        return width;
    }
    return protrusion(v, p, right);
}
static FontAdjustment *expansion_capacity(VM *v, CvmNode *p, int64_t *stretch, int64_t *shrink) {
    CvmNode *glyph = p;
    if (p->kind == L_KERN && p->shift == 1 && is_glyph(p->prev) && is_glyph(p->next) &&
        p->prev->glyph.font == p->next->glyph.font) glyph = p->prev;
    if (!is_glyph(glyph) || glyph->glyph.expansion) return NULL;
    FontAdjustment *a = v->layout->adjust[glyph->glyph.font];
    if (!a || !a->step) return NULL;
    int64_t factor = a->code[2][glyph->glyph.code];
    int64_t w = p->w;
    *stretch += micro_round(micro_round(w * a->stretch, 1000) * factor, 1000);
    *shrink += micro_round(micro_round(w * a->shrink, 1000) * factor, 1000);
    return a;
}
static void adjust_line(VM *v, CvmList *row, int32_t width, CvmNode *first, CvmNode *last) {
    if (v->im->eq[PARAM + 68].val > 0) {
        int32_t left = margin_width(v, first, false);
        int32_t right = margin_width(v, last, true);
        if (left) {
            CvmNode *kern = node(v, L_KERN);
            kern->w = -left;
            kern->shift = 2;
            prepend(row, (CvmList){kern,kern});
        }
        if (right) {
            CvmNode *kern = node(v, L_KERN);
            kern->w = -right;
            kern->shift = 2;
            append(row, kern);
        }
    }
    if (v->im->eq[PARAM + 67].val <= 0) return;
    int64_t delta = width, stretch = 0, shrink = 0, plus[4] = {}, minus[4] = {};
    for (CvmNode *p = row->first; p; p = p->next) {
        if (p->kind <= L_RULE || p->kind == L_LIG || p->kind == L_MATH ||
            p->kind == L_GLUE || p->kind == L_KERN) delta -= p->w;
        if (p->kind == L_GLUE) {
            plus[p->glue.grow] += p->glue.stretch;
            minus[p->glue.reduce] += p->glue.shrink;
        }
        expansion_capacity(v, p, &stretch, &shrink);
    }
    int64_t *flex = delta > 0 ? plus : minus;
    int64_t available = delta > 0 ? stretch : shrink;
    if (flex[1] || flex[2] || flex[3] || available <= 0 || !delta) return;
    int64_t ratio = micro_round(delta * 1000, available);
    if (ratio > 1000) ratio = 1000;
    if (ratio < -1000) ratio = -1000;
    for (CvmNode *p = row->first; p; p = p->next) {
        if (!is_glyph(p) || p->glyph.expansion) continue;
        FontAdjustment *a = v->layout->adjust[p->glyph.font];
        if (!a || !a->step) continue;
        int64_t limit = ratio > 0 ? a->stretch : a->shrink;
        int64_t amount = micro_round(ratio * a->code[2][p->glyph.code] * limit, 1000000);
        int64_t expansion = micro_round(amount, a->step) * a->step;
        if (expansion <= -1000 || expansion > 1000) fail(v, ARITH);
        p->glyph.expansion = expansion;
        p->w = checked(v, micro_round(p->w * (1000 + expansion), 1000));
    }
}
