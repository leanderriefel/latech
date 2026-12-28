static void image_dimension(VM *v, const char *key, int value) {
    text(v, key);
    decimal(v, value);
}
static void image_object(VM *v) {
    Layout *l = v->layout;
    int32_t w = L_RUNNING, h = L_RUNNING, d = 0;
    for (;;) {
        if (keyword(v, "width")) w = dimension(v);
        else if (keyword(v, "height")) h = dimension(v);
        else if (keyword(v, "depth")) d = dimension(v);
        else break;
    }
    T mark = v->nb;
    if (keyword(v, "attr")) full_group(v, true);
    if (keyword(v, "page") && number(v) != 1) fail(v, UNSUPPORTED);
    T length = filename(v);
    CvmFile file = lookup(v, v->buf + v->nb, length, ".pdf");
    const Byte *src = file.data;
    if (!src || file.size < 8) fail(v, FILE_ERROR);
    T id = 3 + l->object_count++;
    if (id >= 8192) fail(v, CAPACITY);
    int32_t width = 0, height = 0, components = 0;
    bool png = !memcmp(src, "\211PNG\r\n\032\n", 8);
    bool pdf = !memcmp(src, "%PDF-", 5);
    if (png) {
        if (file.size < 33 || memcmp(src + 12, "IHDR", 4)) fail(v, FILE_ERROR);
        width = be32(src + 16);
        height = be32(src + 20);
        if (src[24] != 8 || (src[25] != 0 && src[25] != 2) || src[26] || src[27] || src[28])
            fail(v, UNSUPPORTED);
        components = src[25] ? 3 : 1;
    } else if (src[0] == 255 && src[1] == 216) {
        size_t i = 2;
        while (i + 4 <= file.size && src[i] == 255) {
            int marker = src[i + 1];
            T size = be16(src + i + 2);
            if (size < 2 || size > file.size - i - 2) fail(v, FILE_ERROR);
            if (marker == 192 || marker == 193 || marker == 194) {
                if (size < 8 || src[i + 4] != 8) fail(v, UNSUPPORTED);
                height = be16(src + i + 5);
                width = be16(src + i + 7);
                components = src[i + 9];
                if (components != 1 && components != 3) fail(v, UNSUPPORTED);
                break;
            }
            i += size + 2;
        }
    } else if (pdf) {
        // Beamer declares icons even when no page uses them. Do not copy
        // arbitrary PDF object graphs into the output for unused declarations.
        if (w == L_RUNNING || h == L_RUNNING) fail(v, UNSUPPORTED);
    } else fail(v, UNSUPPORTED);
    if (!pdf) {
        if (width <= 0 || height <= 0) fail(v, FILE_ERROR);
        if (w == L_RUNNING && h == L_RUNNING) {
            int dpi = v->im->eq[PARAM + 73].val;
            if (dpi <= 0) dpi = 72;
            w = checked(v, ((int64_t)width * 4736287 + dpi / 2) / dpi);
        }
        if (h == L_RUNNING) h = checked(v, ((int64_t)w * height + width / 2) / width - d);
        if (w == L_RUNNING) w = checked(v, (((int64_t)h + d) * width + height / 2) / height);
        text(v, " /Type /XObject /Subtype /Image /BitsPerComponent 8 /ColorSpace ");
        text(v, components == 1 ? "/DeviceGray" : "/DeviceRGB");
        image_dimension(v, " /Width ", width);
        image_dimension(v, " /Height ", height);
        if (png) {
            text(v, " /Filter /FlateDecode /DecodeParms << /Predictor 15 /BitsPerComponent 8");
            image_dimension(v, " /Columns ", width);
            image_dimension(v, " /Colors ", components);
            text(v, " >>");
        } else text(v, " /Filter /DCTDecode");
    }
    T attr = v->nb - mark;
    if (png) {
        size_t i = 8;
        while (i + 12 <= file.size) {
            T size = be32(src + i);
            if (size > file.size - i - 12) fail(v, FILE_ERROR);
            if (!memcmp(src + i + 4, "tRNS", 4)) fail(v, UNSUPPORTED);
            if (!memcmp(src + i + 4, "IDAT", 4)) bytes(v, src + i + 8, size);
            i += size + 12;
        }
        if (v->nb == mark + attr) fail(v, FILE_ERROR);
    } else if (!pdf) bytes(v, src, file.size);
    CvmNode *image = l->objects[id] = control_data(v, P_XIMAGE, mark);
    image->shift = pdf ? -3 : (int32_t)attr;
    image->w = w;
    image->h = h;
    image->d = d;
    v->im->eq[PARAM + 87].val = id;
}
static void form_object(VM *v) {
    Layout *l = v->layout;
    T mark = v->nb;
    if (keyword(v, "attr")) full_group(v, true);
    T attr = v->nb - mark;
    if (keyword(v, "resources")) full_group(v, true);
    T slot = BOXES + bounded(v, 32768);
    CvmNode *box = stored_box(v, slot);
    if (!box) fail(v, BAD);
    v->im->eq[slot].val = 0;
    T id = 3 + l->object_count++;
    if (id >= 8192) fail(v, CAPACITY);
    CvmNode *form = l->objects[id] = control_data(v, P_XFORM, mark);
    form->shift = -4;
    form->io.object = attr;
    l->forms[id] = box;
    form->w = box->w;
    form->h = box->h;
    form->d = box->d;
    v->im->eq[PARAM + 88].val = id;
}
static void image_reference(VM *v, bool form) {
    T id = bounded(v, 8192);
    CvmNode *image = v->layout->objects[id];
    if (!image || image->io.stream != (form ? P_XFORM : P_XIMAGE)) fail(v, BAD);
    if (image->shift == -3) fail(v, UNSUPPORTED);
    T mark = v->nb;
    T fields[] = {id, image->w, checked(v, (int64_t)image->h + image->d)};
    for (T i = 0; i < 3; i++)
        for (T j = 0; j < 4; j++) put(v, fields[i] >> (j * 8));
    CvmNode *draw = control_data(v, form ? CVM_FORM_REF : CVM_IMAGE, mark);
    CvmNode *box = node(v, L_HBOX);
    box->box.reference = true;
    box->w = image->w;
    box->h = image->h;
    box->d = image->d;
    draw->shift = image->d;
    append(&box->box.contents, draw);
    // A reference advances by its own size in a vertical list. Unlike
    // an ordinary box, it does not trigger baseline glue or set prevdepth.
    if (horizontal(v)) append_current(v, box);
    else {
        append(&v->layout->nest->nodes, box);
        update_last(v);
    }
}
