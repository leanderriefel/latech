typedef struct {
    T before, after;
    Glue skip;
    int32_t width;
} CvmColumn;
typedef struct CvmAlignment {
    CvmColumn *columns;
    CvmList row, rows;
    Glue left;
    T count, index;
    bool row_end, omit;
} CvmAlignment;
static void start_cell(VM *v, bool next_row) {
    CvmNest *align = v->layout->nest;
    CvmAlignment *a = align->alignment;
    T t = skip(v);
    Eq e = meaning(v, t);
    if (next_row) {
        while (e.op == Unsupported && e.val == 46) {
            t = skip(v);
            e = meaning(v, t);
        }
        if (e.op == Character && cat(e.val) == 2) {
            back(v, t);
            return;
        }
    }
    if (a->index >= a->count) fail(v, BAD);
    CvmNest *cell = push_nest(v, L_CELL);
    layout_group(v, cell);
    cell->alignment = a;
    a->omit = e.op == Unsupported && e.val == 55;
    if (!a->omit) {
        back(v, t);
        list(v, a->columns[a->index].before, false);
    }
}
static void end_cell(VM *v, bool row_end) {
    CvmNest *cell = v->layout->nest;
    if (cell->mode != L_CELL) fail(v, BAD);
    CvmAlignment *a = cell->alignment;
    a->row_end = row_end;
    back(v, ch(2, '}'));
    if (!a->omit) list(v, a->columns[a->index].after, false);
}
static void close_cell(VM *v, CvmNest *n) {
    CvmAlignment *a = n->alignment;
    CvmNode *cell = pack(v, n->nodes, false, false, 0, 0);
    append(&a->row, cell);
    CvmColumn *column = a->columns + a->index++;
    if (cell->w > column->width) column->width = cell->w;
    if (a->row_end) {
        CvmNode *row = node(v, L_HBOX);
        row->box.contents = a->row;
        append(&a->rows, row);
        a->row = (CvmList){};
        a->index = 0;
        list(v, v->im->eq[TPARAM + 7].val, false);
    }
    start_cell(v, a->row_end);
}
static void close_alignment(VM *v, CvmNest *n) {
    CvmAlignment *a = n->alignment;
    for (CvmNode *row = a->rows.first; row; row = row->next) {
        CvmList cells = {};
        append(&cells, glue_node(v, a->left));
        T i = 0;
        for (CvmNode *p = row->box.contents.first; p; p = p->next) {
            CvmColumn *c = &a->columns[i++];
            append(&cells, pack(v, p->box.contents, false, true, c->width, 0));
            append(&cells, glue_node(v, c->skip));
        }
        append_current(v, pack(v, cells, false, n->exact, n->amount, 0));
    }
    build_page(v);
}
static void start_alignment(VM *v) {
    bool exact = keyword(v, "to");
    int32_t amount = exact || keyword(v, "spread") ? dimension(v) : 0;
    group_start(v);
    CvmNest *align = push_nest(v, L_ALIGNMENT);
    layout_group(v, align);
    align->exact = exact;
    align->amount = amount;
    CvmAlignment *a = align->alignment = layout_alloc(v, sizeof *a);
    a->left = glue_at(v, GPARAM + 11);
    T mark = v->nt, before = 0, cap = 0;
    for (;;) {
        T t = need(v);
        Eq e = meaning(v, t);
        if (e.op == Alias && e.val == GPARAM + 11) {
            equals(v);
            Glue g = glue(v, false);
            set(v, GPARAM + 11, (Eq){.val = record(v, &g, sizeof g)}, false);
            if (!before && mark == v->nt) {
                if (a->count) a->columns[a->count - 1].skip = g;
                else a->left = g;
            }
        } else if (e.op == Character && cat(e.val) == 6) {
            if (before) fail(v, BAD);
            before = store(v, mark, 0);
        } else if ((e.op == Unsupported && e.val == 45) || (e.op == Character && cat(e.val) == 4)) {
            if (!before) fail(v, UNSUPPORTED);
            if (a->count == cap) {
                cap = cap ? cap * 2 : 4;
                CvmColumn *next = layout_alloc(v, cap * sizeof *next);
                if (a->count) memcpy(next, a->columns, a->count * sizeof *next);
                a->columns = next;
            }
            a->columns[a->count++] = (CvmColumn){before, store(v, mark, 0), glue_at(v, GPARAM + 11), 0};
            before = 0;
            if (e.op == Unsupported) break;
        } else if (t != SP || before || mark != v->nt) tmp(v, t);
    }
    list(v, v->im->eq[TPARAM + 7].val, false);
    start_cell(v, true);
}
