static void hex_byte(VM *v, Byte b) {
    const char *digits = "0123456789ABCDEF";
    put(v, digits[b >> 4]);
    put(v, digits[b & 15]);
}

// pdfTeX's legacy checksum primitive, for file identity only.
static void md5_hex(VM *v, const Byte *src, size_t len) {
    static const T constants[] = {
        0xd76aa478u, 0xe8c7b756u, 0x242070dbu, 0xc1bdceeeu, 0xf57c0fafu, 0x4787c62au, 0xa8304613u,
        0xfd469501u, 0x698098d8u, 0x8b44f7afu, 0xffff5bb1u, 0x895cd7beu, 0x6b901122u, 0xfd987193u,
        0xa679438eu, 0x49b40821u, 0xf61e2562u, 0xc040b340u, 0x265e5a51u, 0xe9b6c7aau, 0xd62f105du,
        0x02441453u, 0xd8a1e681u, 0xe7d3fbc8u, 0x21e1cde6u, 0xc33707d6u, 0xf4d50d87u, 0x455a14edu,
        0xa9e3e905u, 0xfcefa3f8u, 0x676f02d9u, 0x8d2a4c8au, 0xfffa3942u, 0x8771f681u, 0x6d9d6122u,
        0xfde5380cu, 0xa4beea44u, 0x4bdecfa9u, 0xf6bb4b60u, 0xbebfbc70u, 0x289b7ec6u, 0xeaa127fau,
        0xd4ef3085u, 0x04881d05u, 0xd9d4d039u, 0xe6db99e5u, 0x1fa27cf8u, 0xc4ac5665u, 0xf4292244u,
        0x432aff97u, 0xab9423a7u, 0xfc93a039u, 0x655b59c3u, 0x8f0ccc92u, 0xffeff47du, 0x85845dd1u,
        0x6fa87e4fu, 0xfe2ce6e0u, 0xa3014314u, 0x4e0811a1u, 0xf7537e82u, 0xbd3af235u, 0x2ad7d2bbu,
        0xeb86d391u,
    };
    static const Byte shift[] = {7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21};
    T state[] = {0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476};
    size_t padded = (len + 72) & ~(size_t)63;
    for (size_t pos = 0; pos < padded; pos += 64) {
        T block[16] = {};
        for (T j = 0; j < 64; j++) {
            size_t k = pos + j;
            T x = k < len          ? src[k]
                  : k == len       ? 128
                  : k < padded - 8 ? 0
                                   : (len * 8 >> ((k - padded + 8) * 8)) & 255;
            block[j / 4] |= x << (8 * (j % 4));
        }
        T a = state[0], b = state[1], c = state[2], d = state[3];
        for (T i = 0; i < 64; i++) {
            T f, k;
            if (i < 16) {
                f = (b & c) | (~b & d);
                k = i;
            } else if (i < 32) {
                f = (d & b) | (~d & c);
                k = (5 * i + 1) % 16;
            } else if (i < 48) {
                f = b ^ c ^ d;
                k = (3 * i + 5) % 16;
            } else {
                f = c ^ (b | ~d);
                k = (7 * i) % 16;
            }
            T x = a + f + constants[i] + block[k], r = shift[4 * (i / 16) + i % 4];
            a = d;
            d = c;
            c = b;
            b += (x << r) | (x >> (32 - r));
        }
        state[0] += a;
        state[1] += b;
        state[2] += c;
        state[3] += d;
    }
    for (T i = 0; i < 16; i++)
        hex_byte(v, state[i / 4] >> (8 * (i % 4)));
}
static void pdf_string(VM *v, int kind) {
    T start = v->nb;
    full_group(v, true);
    T end = v->nb;
    if (kind == 3) {
        v->nb = start;
        int high = -1;
        for (T i = start; i < end; i++) {
            int c = v->buf[i];
            int digit = c >= '0' && c <= '9' ? c - '0' :
                        (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1;
            if (digit < 0) continue;
            if (high < 0) high = digit;
            else {
                put(v, high * 16 + digit);
                high = -1;
            }
        }
        if (high >= 0) put(v, high * 16);
        return;
    }
    for (T i = start; i < end; i++) {
        Byte c = v->buf[i];
        if (kind == 2) hex_byte(v, c);
        else if (kind) {
            if (!c) continue;
            if (c <= 32 || c >= 127 || strchr("#%()<>[]{}/", c)) {
                put(v, '#');
                hex_byte(v, c);
            } else
                put(v, c);
        } else if (c < 33 || c >= 127) {
            put(v, 92);
            put(v, '0' + (c >> 6));
            put(v, '0' + ((c >> 3) & 7));
            put(v, '0' + (c & 7));
        } else {
            if (c == 92 || c == '(' || c == ')') put(v, 92);
            put(v, c);
        }
    }
    memmove(v->buf + start, v->buf + end, v->nb - end);
    v->nb -= end - start;
}
static void file_info(VM *v, int kind) {
    T offset = 0, len = 0, mark = v->nb;
    if (kind == 2) {
        if (keyword(v, "offset")) offset = bounded(v, INT_MAX);
        if (keyword(v, "length")) len = bounded(v, INT_MAX);
    }
    bool file = kind != 3 || keyword(v, "file");
    full_group(v, true);
    T n = v->nb - mark;
    v->nb = mark;
    if (!file) {
        md5_hex(v, v->buf + mark, n);
        return;
    }
    CvmFile f = lookup(v, v->buf + mark, n, ".tex");
    if (!f.data) return;
    switch (kind) {
    case 0:
        decimal(v, f.size);
        break;
    case 1: {
        struct tm date;
        time_t t = f.modified;
        char buf[40];
        if (t && gmtime_r(&t, &date)) {
            strftime(buf, sizeof buf, "D:%Y%m%d%H%M%SZ", &date);
            text(v, buf);
        }
        break;
    }
    case 2:
        for (size_t i = offset; i < f.size && i - offset < len; i++)
            hex_byte(v, f.data[i]);
        break;
    case 3:
        md5_hex(v, f.data, f.size);
        break;
    }
}
static void pdf_match(VM *v) {
    int flags = REG_EXTENDED | REG_NOSUB;
    if (keyword(v, "icase")) flags |= REG_ICASE;
    if (keyword(v, "subcount")) number(v);
    T mark = v->nb;
    full_group(v, true);
    put(v, 0);
    T second = v->nb;
    full_group(v, true);
    put(v, 0);
    regex_t re;
    int result = -1;
    if (!regcomp(&re, (const char *)v->buf + mark, flags)) {
        int rc = regexec(&re, (const char *)v->buf + second, 0, NULL, 0);
        result = rc == 0 ? 1 : rc == REG_NOMATCH ? 0 : -1;
        regfree(&re);
    }
    v->nb = mark;
    decimal(v, result);
}
