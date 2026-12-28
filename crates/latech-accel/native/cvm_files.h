#pragma once
#include <string.h>

static T cvm_file_le32(const Byte *p) {
    return p[0] | ((T)p[1] << 8) | ((T)p[2] << 16) | ((T)p[3] << 24);
}

static CvmFile cvm_binary_lookup(VM *v, const Byte *name, T n, const char *suffix) {
    if (v->files_len < 8 || cvm_file_le32(v->files + 4) != 1) fail(v, FILE_ERROR);
    CvmFile found = {};
    size_t at = 8, suffix_len = strlen(suffix);
    while (at < v->files_len) {
        if (v->files_len - at < 8) fail(v, FILE_ERROR);
        size_t name_len = cvm_file_le32(v->files + at);
        size_t data_len = cvm_file_le32(v->files + at + 4);
        at += 8;
        if (!name_len || name_len > v->files_len - at || data_len > v->files_len - at - name_len)
            fail(v, FILE_ERROR);
        const Byte *entry = v->files + at;
        if (memchr(entry, 0, name_len)) fail(v, FILE_ERROR);
        if (!found.data && name_len >= n && !memcmp(entry, name, n) &&
            (name_len == n || (name_len - n == suffix_len && !memcmp(entry + n, suffix, suffix_len))))
            found = (CvmFile){entry + name_len, data_len, 1, 0};
        at += name_len + data_len;
    }
    return found;
}
