// A checkpoint is local to this executable. Save only at a quiescent top-level
// token boundary. Index the live node graph so shared boxes stay shared across
// ASLR and private mappings. Shaping caches are rebuilt from font inputs.
enum { PRE_NODES = 4096 };
typedef struct {
    uint64_t remaining;
    char timestamp[40];
    T begin, line, data_start, rescanned, adjustments;
    int32_t last_penalty, last_type;
    Glue last_skip;
    BoxSize last_box;
    bool eof[16];
    T nodes, output, startup_body;
    Layout layout;
    Typeface font[FONTS];
    Image image;
    // Node indices for stored boxes, nodes, adjustments, log, then the growing pool.
} Preamble;

typedef struct {
    CvmNode *original[PRE_NODES];
    CvmNode nodes[PRE_NODES];
    T count;
    bool invalid;
    CvmNode *mapping;
} Graph;

static CvmNode *node_ref(Graph *g, CvmNode *p) {
    if (!p) return NULL;
    if (g->mapping) {
        uintptr_t id = (uintptr_t)p;
        if (id <= g->count) return &g->mapping[id - 1];
    } else {
        for (T i = 0; i < g->count; i++)
            if (g->original[i] == p) return (CvmNode *)(uintptr_t)(i + 1);
        if (g->count < PRE_NODES) {
            g->original[g->count] = p;
            g->nodes[g->count] = *p;
            return (CvmNode *)(uintptr_t)++g->count;
        }
    }
    g->invalid = true;
    return NULL;
}

static void list_refs(Graph *g, CvmList *list) {
    list->first = node_ref(g, list->first);
    list->last = node_ref(g, list->last);
}

static void graph_refs(Graph *g, Layout *l, CvmNode **stored) {
    list_refs(g, &l->page);
    list_refs(g, &l->outer.nodes);
    list_refs(g, &l->controls);
    l->state.best = node_ref(g, l->state.best);
    l->last_line = node_ref(g, l->last_line);
    for (T i = 0; i < 8192; i++) {
        l->objects[i] = node_ref(g, l->objects[i]);
        l->forms[i] = node_ref(g, l->forms[i]);
    }
    for (T i = 0; i < l->nstored; i++) stored[i] = node_ref(g, stored[i]);
    for (T i = 0; i < g->count; i++) {
        CvmNode *p = (g->mapping ? g->mapping : g->nodes) + i;
        p->next = node_ref(g, p->next);
        p->prev = node_ref(g, p->prev);
        if (p->kind == L_HBOX || p->kind == L_VBOX || p->kind == L_INSERT || p->kind == L_ADJUST)
            list_refs(g, &p->box.contents);
        else if (p->kind == L_GLUE)
            p->leader = node_ref(g, p->leader);
        else if (p->kind == L_MATH || p->kind == L_DISC)
            g->invalid = true;
    }
}

static size_t pool_offset(Preamble *p) {
    size_t n = sizeof *p + p->layout.nstored * sizeof(CvmNode *) + p->nodes * sizeof(CvmNode) +
               p->adjustments * sizeof(FontAdjustment) + p->output;
    return (n + 7) & ~(size_t)7;
}

static void checkpoint(VM *v, T begin) {
    Layout *l = v->layout;
    Frame *f = v->stack;
    if (!v->top || !f->src || f->file || f->pos < 6 || f->pos + 10 > f->next ||
        memcmp(f->src + f->pos - 6, "\\begin{document}", 16) ||
        v->depth || v->ns || v->ncond || v->nt || v->nb || v->rec || v->after ||
        v->na || v->restricted || v->box_depth || v->math_mode || v->paragraph || v->in_csname ||
        l->nest != &l->outer || l->outer.mode != L_OUTER || l->link || l->stacks ||
        l->colors[0].top || l->colors[0].initial || l->nstored > PRE_NODES || v->pages->len)
        return;
    for (int i = 0; i < 16; i++)
        if (v->in[i].data || v->writing[i]) return;
    trim(v);
    if (v->top != 1 || v->at) return;
    v->begin = 0;
    Graph *g = calloc(1, sizeof *g);
    Preamble *p = calloc(1, sizeof *p + l->nstored * sizeof(CvmNode *));
    if (!g || !p) goto done;
    p->layout = *l;
    p->layout.block = NULL;
    p->layout.nest = NULL;
    p->layout.stored = NULL;
    p->layout.cap = l->nstored;
    memset(p->layout.names, 0, sizeof p->layout.names);
    for (T i = 0; i < FONTS; i++)
        if (l->adjust[i]) p->layout.adjust[i] = (void *)(uintptr_t)++p->adjustments;
    CvmNode **stored = (CvmNode **)(p + 1);
    if (l->nstored) memcpy(stored, l->stored, l->nstored * sizeof *stored);
    graph_refs(g, &p->layout, stored);
    if (g->invalid) goto done;
    p->nodes = g->count;
    p->begin = begin;
    p->line = f->line;
    p->remaining = v->remaining + 1;
    memcpy(p->timestamp, v->timestamp, sizeof p->timestamp);
    p->data_start = v->data_start;
    p->rescanned = v->rescanned;
    p->last_penalty = v->last_penalty;
    p->last_type = v->last_type;
    p->last_skip = v->last_skip;
    p->last_box = v->last_box;
    memcpy(p->eof, v->eof, sizeof v->eof);
    memcpy(p->font, v->font, sizeof p->font);
    p->output = v->out_len;
    if (!(v->observed_clock & CVM_CREATION_DATE)) p->startup_body = v->startup_body;
    size_t len = pool_offset(p) + 4ull * v->im->used;
    Byte *data = v->host->capture(v->host->context, f->pos + 10, len, v->observed_clock);
    if (!data) goto done;
    size_t head = sizeof *p + l->nstored * sizeof *stored;
    memcpy(data, p, offsetof(Preamble, image));
    if (l->nstored) memcpy(data + sizeof *p, stored, l->nstored * sizeof *stored);
    ((Preamble *)data)->image = *v->im;
    ((Preamble *)data)->image.pool = NULL;
    Byte *dst = data + head;
    memcpy(dst, g->nodes, p->nodes * sizeof(CvmNode));
    dst += p->nodes * sizeof(CvmNode);
    for (T i = 0; i < FONTS; i++) {
        if (!l->adjust[i]) continue;
        memcpy(dst, l->adjust[i], sizeof(FontAdjustment));
        dst += sizeof(FontAdjustment);
    }
    memcpy(dst, v->out, p->output);
    memcpy(data + pool_offset(p), v->im->pool, 4ull * v->im->used);
done:
    free(g);
    free(p);
}

static void resume_preamble(VM *v, const Byte *src, size_t n) {
    const CvmHost *h = v->host;
    Preamble *p = h->resume;
    if (h->length < sizeof *p || h->prefix < 16 || h->prefix > n || p->layout.nstored > PRE_NODES ||
        p->nodes > PRE_NODES || p->adjustments > FONTS || p->output > v->out_max ||
        p->image.count > SYMBOLS || p->image.used > POOL || pool_offset(p) + 4ull * p->image.used != h->length ||
        p->remaining > v->remaining || p->begin < CS || p->begin >= CS + p->image.count)
        fail(v, FORMAT);
    v->im = &p->image;
    for (T i = 0; i < v->im->count; i++) v->outer |= (v->im->eq[i].flags & OUTER) != 0;
    v->im->pool = (T *)((Byte *)p + pool_offset(p));
    if (p->startup_body) {
        T id = p->startup_body;
        size_t len = h->clock ? strlen(h->clock->timestamp) : 0;
        if (!len || id >= v->im->used || len + 2 > v->im->used - id || v->im->pool[id] != len)
            fail(v, FORMAT);
        for (T i = 0; i < len; i++) v->im->pool[id + 2 + i] = other(h->clock->timestamp[i]);
    }
    v->remaining = p->remaining;
    memcpy(v->timestamp, p->timestamp, sizeof v->timestamp);
    v->custom = v->rebuild = true;
    v->data_start = p->data_start;
    v->rescanned = p->rescanned;
    v->last_penalty = p->last_penalty;
    v->last_type = p->last_type;
    v->last_skip = p->last_skip;
    v->last_box = p->last_box;
    memcpy(v->eof, p->eof, sizeof v->eof);
    memcpy(v->font, p->font, sizeof p->font);
    Layout *l = v->layout = malloc(sizeof *l);
    if (!l) fail(v, CAPACITY);
    *l = p->layout;
    l->nest = &l->outer;
    CvmNode **stored = (CvmNode **)(p + 1);
    if (l->nstored) {
        l->stored = malloc(l->nstored * sizeof *stored);
        if (!l->stored) fail(v, CAPACITY);
        memcpy(l->stored, stored, l->nstored * sizeof *stored);
    }
    CvmNode *nodes = (CvmNode *)(stored + l->nstored);
    Graph *g = calloc(1, sizeof *g);
    if (!g) fail(v, CAPACITY);
    g->mapping = nodes;
    g->count = p->nodes;
    graph_refs(g, l, l->stored);
    bool invalid = g->invalid;
    free(g);
    if (invalid) fail(v, FORMAT);
    FontAdjustment *adjust = (FontAdjustment *)(nodes + p->nodes);
    T j = 0;
    for (T i = 0; i < FONTS; i++)
        if (l->adjust[i]) l->adjust[i] = &adjust[j++];
    if (j != p->adjustments) fail(v, FORMAT);
    emit(v, (Byte *)(adjust + j), p->output);
    source(v, src, n);
    Frame *f = v->stack;
    f->line = p->line;
    f->pos = h->prefix - 10;
    f->end = h->prefix;
    while (f->end < n && src[f->end] != '\n' && src[f->end] != '\r') f->end++;
    while (f->end > h->prefix && src[f->end - 1] == ' ') f->end--;
    f->eol = v->im->eq[EOL].val;
    f->state = 1;
    back(v, p->begin);
}
