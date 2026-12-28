typedef struct {
    T before, after;
    Glue skip;
    int32_t width;
} CvmColumn;
typedef struct CvmAlignment {
    CvmColumn *columns;
    CvmList row, rows, partial;
    Glue left;
    T count, index, repeat, capacity;
    T span;
    bool row_end, omit, spanning, vertical;
} CvmAlignment;
static CvmColumn *new_column(VM *v, CvmAlignment *a) {
    if (a->count >= 32768) fail(v, CAPACITY);
    if (a->count == a->capacity) {
        a->capacity = a->capacity ? a->capacity * 2 : 4;
        CvmColumn *next = layout_alloc(v, a->capacity * sizeof *next);
        if (a->count) memcpy(next, a->columns, a->count * sizeof *next);
        a->columns = next;
    }
    return &a->columns[a->count++];
}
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
        if (e.op == Unsupported && e.val == 54) {
            group_start(v);
            layout_group(v, push_nest(v, L_NOALIGN));
            normal_paragraph(v);
            return;
        }
        if (e.op == Character && cat(e.val) == 2) {
            back(v, t);
            return;
        }
    }
    if (a->index >= a->count) {
        if (!a->repeat || a->repeat > a->count) fail(v, BAD);
        CvmColumn col = a->columns[a->repeat++ - 1];
        col.width = 0;
        *new_column(v, a) = col;
    }
    CvmNest *cell = push_nest(v, a->vertical ? L_VCELL : L_CELL);
    layout_group(v, cell);
    cell->alignment = a;
    a->omit = e.op == Unsupported && e.val == 55;
    if (!a->omit) {
        back(v, t);
        list(v, a->columns[a->index].before, false);
    }
}
static void end_cell(VM *v, bool row_end, bool spanning) {
    CvmNest *cell = v->layout->nest;
    while (cell->parent && cell->mode != L_CELL && cell->mode != L_VCELL) cell = cell->parent;
    if (cell->mode != L_CELL && cell->mode != L_VCELL) fail(v, BAD);
    cell->alignment->spanning = spanning;
    CvmAlignment *a = cell->alignment;
    a->row_end = row_end;
    back(v, ch(2, '}'));
    if (!a->omit) list(v, a->columns[a->index].after, false);
}
static void close_cell(VM *v, CvmNest *n) {
    CvmAlignment *a = n->alignment;
    a->index++;
    a->span++;
    prepend(&n->nodes, a->partial);
    if (a->spanning) {
        a->partial = n->nodes;
        start_cell(v, false);
        return;
    }
    CvmNode *cell = pack(v, n->nodes, a->vertical, false, 0, 0);
    cell->shift = a->span;
    append(&a->row, cell);
    CvmColumn *column = &a->columns[a->index - 1];
    int32_t size = a->vertical ? cell->h : cell->w;
    if (a->span == 1 && size > column->width) column->width = size;
    a->span = 0;
    a->partial = (CvmList){};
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
    if (n->parent->formula && n->parent->formula->display) {
        n->parent->formula->aligned = true;
        n->parent->formula->spacing = line_spacing(v);
    }
    // Resolve each spanned cell's residual width at its last column, after
    // all constraints ending at earlier columns have been applied.
    CvmList *spans = layout_alloc(v, a->count * sizeof *spans);
    for (CvmNode *row = a->rows.first; row; row = row->next) {
        if (row->kind == L_ADJUST) continue;
        T end = 0;
        for (CvmNode *p = row->box.contents.first; p; p = p->next) {
            end += p->shift;
            if (end > a->count) fail(v, BAD);
            if (p->shift > 1) append(&spans[end - 1], duplicate(v, p));
        }
    }
    for (T end = 0; end < a->count; end++) {
        for (CvmNode *p = spans[end].first; p; p = p->next) {
            int64_t rest = a->vertical ? p->h : p->w;
            for (T j = end + 1 - p->shift; j < end; j++)
                rest -= (int64_t)a->columns[j].width + a->columns[j].skip.width;
            if (rest > a->columns[end].width) a->columns[end].width = checked(v, rest);
        }
    }
    for (CvmNode *row = a->rows.first; row; row = row->next) {
        if (row->kind == L_ADJUST) {
            while (row->box.contents.first) append_current(v, take_first(&row->box.contents));
            continue;
        }
        CvmList cells = {};
        append(&cells, glue_node(v, a->left));
        T i = 0;
        for (CvmNode *p = row->box.contents.first; p; p = p->next) {
            int64_t size = 0;
            for (int j = 1; j < p->shift; j++, i++)
                size += (int64_t)a->columns[i].width + a->columns[i].skip.width;
            CvmColumn *c = &a->columns[i++];
            append(&cells, pack(v, p->box.contents, a->vertical, true, checked(v, size + c->width), 0));
            append(&cells, glue_node(v, c->skip));
        }
        append_current(v, pack(v, cells, a->vertical, n->exact, n->amount, 0));
    }
    build_page(v);
}
static void start_alignment(VM *v, bool vertical) {
    bool exact = keyword(v, "to");
    int32_t amount = exact || keyword(v, "spread") ? dimension(v) : 0;
    group_start(v);
    CvmNest *align = push_nest(v, L_ALIGNMENT);
    layout_group(v, align);
    align->exact = exact;
    align->amount = amount;
    CvmAlignment *a = align->alignment = layout_alloc(v, sizeof *a);
    a->vertical = vertical;
    a->left = glue_at(v, GPARAM + 11);
    T mark = v->nt, before = 0;
    for (;;) {
        T t = need(v);
        Eq e = meaning(v, t);
        if (e.op == Unsupported && e.val == 56) {
            T u = need(v);
            Eq a = meaning(v, u);
            if (expandable(a, NORMAL)) expand(v, a, NORMAL);
            else back(v, u);
            continue;
        }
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
        } else if ((e.op == Unsupported && (e.val == 45 || e.val == 46)) || (e.op == Character && cat(e.val) == 4)) {
            if (!before && e.op == Character && !a->repeat && v->nt == mark) {
                a->repeat = a->count + 1;
                continue;
            }
            if (!before) fail(v, UNSUPPORTED);
            *new_column(v, a) = (CvmColumn){before, store(v, mark, 0), glue_at(v, GPARAM + 11), 0};
            before = 0;
            if (e.op == Unsupported) break;
        } else if (t != SP || before || mark != v->nt) tmp(v, t);
    }
    list(v, v->im->eq[TPARAM + 7].val, false);
    start_cell(v, true);
}
