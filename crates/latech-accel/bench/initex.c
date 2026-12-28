#define _GNU_SOURCE
#include "../native/cvm_host.h"
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

enum { PATHS = 1024, FILES_MAX = 4096, CAP = 272 << 20, OUT = 16 << 20 };
typedef struct {
    const char *path[PATHS];
    unsigned paths, count;
    CvmFile files[FILES_MAX];
    char names[FILES_MAX][4096];
    FILE *stream[16];
} Job;
static Job job;

static CvmFile open_file(Job *j, const char *path) {
    if (j->count >= FILES_MAX || strlen(path) >= 4096) return (CvmFile){};
    int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return (CvmFile){};
    struct stat s;
    if (fstat(fd, &s) || !S_ISREG(s.st_mode) || s.st_size > UINT32_MAX) {
        close(fd);
        return (CvmFile){};
    }
    const void *p = s.st_size ? mmap(NULL, s.st_size, PROT_READ, MAP_PRIVATE, fd, 0) : (const void *)"";
    close(fd);
    if (p == MAP_FAILED) return (CvmFile){};
    unsigned id = j->count++;
    strcpy(j->names[id], path);
    return j->files[id] = (CvmFile){p, s.st_size, id, s.st_mtime};
}
static CvmFile lookup(void *ctx, const uint8_t *name, size_t n, const char *suffix) {
    Job *j = ctx;
    char path[4096];
    if (n >= 2 && name[0] == '.' && name[1] == '/') {
        name += 2;
        n -= 2;
    }
    if (!n || n > 4000 || memchr(name, '/', n) || memchr(name, 0, n)) return (CvmFile){};
    for (unsigned i = 0; i < j->paths; i++) {
        for (unsigned k = 0; k < 2; k++) {
            if (snprintf(path, sizeof path, "%s/%.*s%s", j->path[i], (int)n, name, k ? suffix : "") >=
                (int)sizeof path)
                continue;
            CvmFile f = open_file(j, path);
            if (f.data) return f;
        }
    }
    return (CvmFile){};
}
static void diagnose(void *ctx, unsigned id, unsigned line, int err, const uint8_t *name, size_t n) {
    Job *j = ctx;
    fprintf(stderr, "%s:%u: CVM error %d near \\%.*s\n", j->names[id], line, err, (int)n, name);
}
static int output(void *ctx, unsigned i, int action, const uint8_t *p, size_t n) {
    Job *j = ctx;
    if (action == 1) return j->stream[i] && fwrite(p, 1, n, j->stream[i]) == n && fflush(j->stream[i]) == 0;
    if (j->stream[i]) {
        int rc = fclose(j->stream[i]);
        j->stream[i] = NULL;
        if (rc) return 0;
    }
    if (!action) return 1;
    if (!n || n >= 4096 || p[0] == '.' || memchr(p, '/', n) || memchr(p, 0, n)) return 0;
    char name[4096];
    memcpy(name, p, n);
    name[n] = 0;
    int fd = open(name, O_CREAT | O_WRONLY | O_EXCL | O_NOFOLLOW, 0600);
    if (fd < 0) return 0;
    j->stream[i] = fdopen(fd, "wb");
    if (!j->stream[i]) close(fd);
    return j->stream[i] != NULL;
}
static uint64_t nanos(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}
int main(int argc, char **argv) {
    int i = 1;
    job.path[job.paths++] = ".";
    while (i + 1 < argc && !strcmp(argv[i], "-I") && job.paths < PATHS) {
        job.path[job.paths++] = argv[i + 1];
        i += 2;
    }
    if (argc - i != 1 && argc - i != 3) {
        fprintf(stderr, "usage: initex [-I directory]... job.tex [save|load image.cvm]\n");
        return 10;
    }
    CvmFile src = open_file(&job, argv[i]);
    if (!src.data) return 11;
    char jobname[4096];
    const char *base = strrchr(argv[i], '/');
    strcpy(jobname, base ? base + 1 : argv[i]);
    char *ext = strrchr(jobname, '.');
    if (ext) *ext = 0;
    CvmHost host = {.context = &job, .lookup = lookup, .diagnose = diagnose, .output = output, .jobname = jobname};
    uint64_t stats[3] = {}, load = 0, start = nanos();
    uint8_t *out = mmap(NULL, OUT, PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
    uint8_t *image = mmap(NULL, CAP, PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
    if (out == MAP_FAILED || image == MAP_FAILED) return 12;
    if (argc - i == 3) {
        if (!strcmp(argv[i + 1], "load")) {
            struct stat st;
            int fd = open(argv[i + 2], O_RDONLY);
            if (fd < 0 || fstat(fd, &st) || st.st_size <= 0 || st.st_size > CAP) return 13;
            load = st.st_size;
            if (mmap(image, load, PROT_READ | PROT_WRITE, MAP_FIXED | MAP_PRIVATE, fd, 0) == MAP_FAILED)
                return 14;
            close(fd);
        } else if (strcmp(argv[i + 1], "save"))
            return 15;
    }
    int rc = latech_accel_cvm_host(src.data, src.size, NULL, 0, out, OUT, image, CAP, load, 2000000000, stats,
                                   3, &host);
    for (int k = 0; k < 16; k++)
        if (!output(&job, k, 0, NULL, 0)) return 18;
    if (!rc && argc - i == 3 && !load) {
        if (!stats[1]) return 16;
        FILE *f = fopen(argv[i + 2], "wb");
        if (!f || fwrite(image, 1, stats[1], f) != stats[1] || fclose(f)) return 17;
    }
    fprintf(stderr, "tokens=%lu ns=%lu bytes=%lu files=%u\n", stats[2], nanos() - start, stats[1], job.count);
    fwrite(out, 1, stats[0], stdout);
    for (unsigned k = 0; k < job.count; k++)
        if (job.files[k].size) munmap((void *)job.files[k].data, job.files[k].size);
    munmap(out, OUT);
    munmap(image, CAP);
    return rc;
}
