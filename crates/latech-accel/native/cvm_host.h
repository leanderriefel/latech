#pragma once
#include <stddef.h>
#include <stdint.h>
#include "cvm_pages.h"

typedef struct {
    const uint8_t *data;
    size_t size;
    uint32_t id;
    int64_t modified;
} CvmFile;

// Registers follow TeX's parameter order: time, day, month, year.
enum { CVM_CLOCK_FIELDS = 4, CVM_CREATION_DATE = 1u << CVM_CLOCK_FIELDS };
typedef struct {
    int32_t registers[CVM_CLOCK_FIELDS];
    char timestamp[40];
} CvmClock;

// A successful lookup borrows immutable bytes until the job returns.
typedef struct {
    void *context;
    CvmFile (*lookup)(void *, const uint8_t *, size_t, const char *);
    void (*diagnose)(void *, uint32_t, uint32_t, int, const uint8_t *, size_t);
    int (*output)(void *, unsigned, int, const uint8_t *, size_t);
    const char *jobname;
    const CvmClock *clock;
    uint32_t observed_clock;
    uint8_t *(*capture)(void *, size_t prefix, size_t length, uint32_t observed_clock);
    void *resume;
    size_t length, prefix;
} CvmHost;

uint32_t latech_accel_cvm_host(const uint8_t *, size_t, const uint8_t *, size_t, uint8_t *, size_t, uint8_t *,
                               size_t, uint64_t, uint64_t, uint64_t *, size_t, const CvmHost *);
uint32_t latech_accel_cvm_pages_host(const uint8_t *, size_t, const uint8_t *, size_t, uint8_t *, size_t,
                                     uint8_t *, size_t, uint64_t, uint64_t, uint64_t *, size_t,
                                     const CvmHost *, CvmPageStream *);
