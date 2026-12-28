#pragma once
#include "cvm_host.h"

CvmPageStream *latech_accel_cvm_pages_run(const uint8_t *src, size_t n, const uint8_t *files, size_t files_len,
                                          uint8_t *out, size_t out_max, uint8_t *image, size_t size, uint64_t load,
                                          uint64_t limit, uint64_t *stats, size_t count, uint32_t *status) {
    if (!status) return NULL;
    if (!stats || count < 4) {
        *status = BAD;
        return NULL;
    }
    stats[3] = 0;
    CvmPageStream *pages = calloc(1, sizeof *pages);
    if (!pages) {
        *status = CAPACITY;
        return NULL;
    }
    *status = latech_accel_cvm_pages_host(src, n, files, files_len, out, out_max, image, size, load, limit,
                                         stats, count, NULL, pages);
    if (!*status && pages->failed) *status = CAPACITY;
    if (*status || !pages->len) {
        cvm_pages_free(pages);
        free(pages);
        return NULL;
    }
    stats[3] = pages->len;
    return pages;
}

uint32_t latech_accel_cvm_pages_take(CvmPageStream *pages, uint8_t *out, size_t len) {
    if (!pages) return BAD;
    uint32_t status = out && pages->data && len == pages->len ? 0 : BAD;
    if (!status) memcpy(out, pages->data, len);
    cvm_pages_free(pages);
    free(pages);
    return status;
}
