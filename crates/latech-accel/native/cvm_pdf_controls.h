typedef struct {
    const uint8_t *data;
    size_t len, page;
    int32_t x;
    int64_t y;
    bool fit;
} PdfDest;
typedef struct {
    const uint8_t *data;
    size_t len, parent, prev, next, first, last, visible;
    int32_t count;
    int closed;
} PdfBookmark;

typedef struct PdfControls {
    PdfBuffer catalog, info, names, page_attr, pages_attr, resources, links;
    PdfDest *dest;
    PdfBookmark *outline;
    size_t destinations, bookmarks;
} PdfControls;

static void pdf_controls_free(PdfControls *c) {
    cvm_pages_free(&c->catalog);
    cvm_pages_free(&c->info);
    cvm_pages_free(&c->names);
    cvm_pages_free(&c->page_attr);
    cvm_pages_free(&c->pages_attr);
    cvm_pages_free(&c->resources);
    cvm_pages_free(&c->links);
    free(c->dest);
    free(c->outline);
}

static int pdf_dest_order(const void *a, const void *b) {
    const PdfDest *x = a, *y = b;
    int cmp = memcmp(x->data, y->data, x->len < y->len ? x->len : y->len);
    return cmp ? cmp : (x->len > y->len) - (x->len < y->len);
}

static int pdf_control(PdfWriter *pdf, int kind, int32_t x, int32_t y, int32_t height,
                       const uint8_t *data, size_t len) {
    PdfControls *c = pdf->controls;
    if (kind >= CVM_CATALOG && kind <= CVM_RESOURCES) {
        PdfBuffer *fields[] = {&c->catalog, &c->info, &c->names, &c->page_attr, &c->pages_attr, &c->resources};
        PdfBuffer *field = fields[kind - CVM_CATALOG];
        if (kind == CVM_PAGES_ATTR) field->len = 0;
        pdf_put(field, " ");
        pdf_append(field, data, len);
        return !field->failed || pdf_error(pdf, "cannot store PDF attributes");
    }
    switch (kind) {
    case CVM_FONT_ATTR:
        if (x <= 0 || (size_t)x > len || pdf->attribute_count >= 1024)
            return pdf_error(pdf, "invalid font attributes");
        pdf->attributes[pdf->attribute_count].name = data;
        pdf->attributes[pdf->attribute_count].length = x;
        pdf->attributes[pdf->attribute_count++].size = len - x;
        break;
    case CVM_OBJECT: {
        if (pdf->have_first_fonts || x < 3 || x >= 8192 || (size_t)x != pdf->base - 1 || (y < -2 && y != -4) || (y >= 0 && (size_t)y > len))
            return pdf_error(pdf, "invalid explicit object %d", x);
        pdf->base++;
        if (y == -4) {
            if (len) return pdf_error(pdf, "invalid form reservation");
            pdf->forms[x] = true;
            return 1;
        }
        if (y == -2) {
            if (len) return pdf_error(pdf, "invalid annotation reservation");
            pdf->annotations[x] = true;
            return 1;
        }
        pdf_object(pdf, x);
        if (y >= 0) {
            pdf_printf(&pdf->out, "<< /Length %zu ", len - y);
            pdf_append(&pdf->out, data, y);
            pdf_put(&pdf->out, " >>\nstream\n");
            pdf_append(&pdf->out, data + y, len - y);
            pdf_put(&pdf->out, "\nendstream");
        } else pdf_append(&pdf->out, data, len);
        pdf_put(&pdf->out, "\nendobj\n");
        break;
    }
    case CVM_OPEN_PAGE:
        if (x < 1) return pdf_error(pdf, "invalid open action page");
        pdf_printf(&c->catalog, " /OpenAction [%zu 0 R ", pdf->base + 2 * (size_t)(x - 1));
        pdf_append(&c->catalog, data, len);
        pdf_put(&c->catalog, "]");
        if (c->catalog.failed) return pdf_error(pdf, "cannot store open action");
        break;
    case CVM_LINK: {
        if (len < 12) return pdf_error(pdf, "short link rectangle");
        uint32_t id = pdf_le32(data + 8);
        if (id >= 8192 || !pdf->annotations[id]) return pdf_error(pdf, "invalid annotation number");
        pdf->annotations[id] = false;
        pdf_printf(&c->links, "%u 0 R ", id);
        if (c->links.failed) return pdf_error(pdf, "cannot store link reference");
        pdf_object(pdf, id);
        PdfBuffer *b = &pdf->out;
        pdf_put(b, " << /Type /Annot /Rect [");
        pdf_bp(b, x);
        pdf_put(b, " ");
        pdf_bp(b, (int64_t)height - (int32_t)pdf_le32(data + 4));
        pdf_put(b, " ");
        pdf_bp(b, (int32_t)pdf_le32(data));
        pdf_put(b, " ");
        pdf_bp(b, (int64_t)height - y);
        pdf_put(b, "] ");
        pdf_append(b, data + 12, len - 12);
        pdf_put(b, " >>\nendobj\n");
        if (b->failed) return pdf_error(pdf, "cannot store link");
        break;
    }
    case CVM_DEST_FIT:
    case CVM_DEST:
        if (!(c->destinations % 64)) {
            PdfDest *d = realloc(c->dest, (c->destinations + 64) * sizeof *d);
            if (!d) return pdf_error(pdf, "cannot store destinations");
            c->dest = d;
        }
        c->dest[c->destinations++] = (PdfDest){data, len, pdf->base + 2 * pdf->pages, x, (int64_t)height - y, kind == CVM_DEST_FIT};
        break;
    case CVM_OUTLINE:
        if (!(c->bookmarks % 64)) {
            PdfBookmark *b = realloc(c->outline, (c->bookmarks + 65) * sizeof *b);
            if (!b) return pdf_error(pdf, "cannot store bookmarks");
            c->outline = b;
            if (!c->bookmarks) b[0] = (PdfBookmark){};
        }
        c->outline[++c->bookmarks] = (PdfBookmark){.data = data, .len = len, .count = x, .closed = x < 0};
        break;
    default: return pdf_error(pdf, "unknown special kind %u", kind);
    }
    return 1;
}

static int pdf_outlines(PdfWriter *pdf, size_t base) {
    PdfControls *c = pdf->controls;
    PdfBookmark *b = c->outline;
    size_t parent = 0;
    for (size_t i = 1; i <= c->bookmarks; i++) {
        while (parent && !b[parent].count) parent = b[parent].parent;
        b[i].parent = parent;
        b[i].prev = b[parent].last;
        if (b[i].prev) b[b[i].prev].next = i;
        else b[parent].first = i;
        b[parent].last = i;
        if (parent) b[parent].count += b[parent].count > 0 ? -1 : 1;
        if (b[i].count) parent = i;
    }
    for (size_t i = c->bookmarks; i; i--) {
        if (b[i].count) return pdf_error(pdf, "incomplete outline tree");
        b[b[i].parent].visible += 1 + (b[i].closed ? 0 : b[i].visible);
    }
    for (size_t i = 0; i <= c->bookmarks; i++) {
        PdfBuffer *out = &pdf->out;
        pdf_object(pdf, base + i);
        if (!i) pdf_put(out, "<< /Type /Outlines");
        else {
            pdf_printf(out, "<< /Parent %zu 0 R ", base + b[i].parent);
            pdf_append(out, b[i].data, b[i].len);
        }
        if (b[i].prev) pdf_printf(out, " /Prev %zu 0 R", base + b[i].prev);
        if (b[i].next) pdf_printf(out, " /Next %zu 0 R", base + b[i].next);
        if (b[i].first) pdf_printf(out, " /First %zu 0 R /Last %zu 0 R /Count %s%zu",
                                   base + b[i].first, base + b[i].last, b[i].closed ? "-" : "", b[i].visible);
        pdf_put(out, " >>\nendobj\n");
    }
    return 1;
}

static int pdf_catalog(PdfWriter *pdf, size_t *count, size_t *info) {
    PdfControls *c = pdf->controls;
    PdfBuffer *out = &pdf->out;
    size_t outlines = *count;
    if (c->bookmarks) {
        if (!pdf_outlines(pdf, outlines)) return 0;
        *count += c->bookmarks + 1;
    }
    if (c->info.len) {
        *info = (*count)++;
        pdf_object(pdf, *info);
        pdf_put(out, "<<");
        pdf_append(out, c->info.data, c->info.len);
        pdf_put(out, " >>\nendobj\n");
    }
    pdf_object(pdf, 1);
    pdf_put(out, "<< /Type /Catalog /Pages 2 0 R");
    pdf_append(out, c->catalog.data, c->catalog.len);
    if (c->bookmarks) pdf_printf(out, " /Outlines %zu 0 R", outlines);
    if (c->destinations || c->names.len) {
        pdf_put(out, " /Names <<");
        pdf_append(out, c->names.data, c->names.len);
        if (c->destinations) {
            qsort(c->dest, c->destinations, sizeof *c->dest, pdf_dest_order);
            pdf_put(out, " /Dests << /Names [");
            for (size_t i = 0; i < c->destinations; i++) {
                PdfDest *d = &c->dest[i];
                if (i && !pdf_dest_order(d, d - 1)) continue;
                pdf_put(out, "(");
                pdf_append(out, d->data, d->len);
                if (d->fit) {
                    pdf_printf(out, ") [%zu 0 R /Fit] ", d->page);
                    continue;
                }
                pdf_printf(out, ") [%zu 0 R /XYZ ", d->page);
                pdf_bp(out, d->x);
                pdf_put(out, " ");
                pdf_bp(out, d->y);
                pdf_put(out, " null] ");
            }
            pdf_put(out, "] >>");
        }
        pdf_put(out, " >>");
    }
    pdf_put(out, " >>\nendobj\n");
    return 1;
}
