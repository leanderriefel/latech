#define _GNU_SOURCE
#include "cvm_host.h"
#include "cvm_pdf_emit.h"
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include "cvm_tree.h"

enum { PATHS = 1024, FILES_MAX = 4096, CAP = 272 << 20, OUT = 16 << 20 };

typedef struct {
    const char *path;
    char temp[4096];
    FILE *file;
    int staged_fd, previous_fd;
} Output;

enum { PRE_MAGIC = 0x32525043 };
typedef struct {
    dev_t dev;
    ino_t ino;
    off_t size;
    struct timespec modified, changed;
} Stamp;
static Stamp stamp(const struct stat *);
typedef struct {
    Stamp file;
    uint32_t name, suffix;
} Query;
typedef struct {
    uint64_t check;
    uint32_t magic, prefix, queries;
    Stamp format, binary;
    uint32_t observed_clock;
    CvmClock clock;
} CacheHeader;
typedef struct {
    int dir, fd;
    bool local;
    char name[256];
} Cache;

typedef struct {
    TreeIndex *index;
    const CvmClock *clock;
    const char *scratch;
    char bbl[4096];
    bool quiet, resumed, destination_read;
    const struct stat *destination;
    size_t pages;
    Cache *cache;
    Stamp stamps[FILES_MAX], format, binary;
    bool recording, checking;
    uint8_t queries[1 << 20];
    size_t used, mapped;
    void *mapping;
    const char *path[PATHS];
    unsigned paths, count;
    uint64_t names_present[PATHS][128];
    bool indexed[PATHS];
    int root;
    CvmFile files[FILES_MAX];
    char names[FILES_MAX][4096];
    Output aux, toc, bookmarks, nav, snm, spl, notes;
    Output *stream[16];
} Job;


static CvmFile map_file(Job *j, const char *path, int fd) {
    if (fd < 0) return (CvmFile){};
    struct stat s;
    if (j->count >= FILES_MAX || strlen(path) >= sizeof j->names[0] ||
        fstat(fd, &s) || !S_ISREG(s.st_mode) || s.st_size < 0 || s.st_size > UINT32_MAX) {
        close(fd);
        return (CvmFile){};
    }
    const void *p = !j->checking && s.st_size ? mmap(NULL, s.st_size, PROT_READ, MAP_PRIVATE, fd, 0) : (const void *)"";
    close(fd);
    if (p == MAP_FAILED) return (CvmFile){};
    // Preamble validation releases each lookup slot immediately. Remember
    // input conflicts here so a resumed pass protects the same files.
    if (j->destination && s.st_dev == j->destination->st_dev && s.st_ino == j->destination->st_ino)
        j->destination_read = true;
    unsigned id = j->count++;
    j->stamps[id] = stamp(&s);
    strcpy(j->names[id], path);
    return j->files[id] = (CvmFile){p, s.st_size, id, s.st_mtime};
}

static CvmFile open_file(Job *j, const char *path) {
    return map_file(j, path, open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK));
}

static Output *generated(Job *j, const uint8_t *name, size_t n) {
    Output *all[] = {&j->aux, &j->nav, &j->snm, &j->bookmarks, &j->toc, &j->spl, &j->notes};
    for (unsigned i = 0; i < sizeof all / sizeof *all; i++) {
        if (!all[i]->path) continue;
        const char *base = strrchr(all[i]->path, '/');
        base = base ? base + 1 : all[i]->path;
        if (strlen(base) == n && !memcmp(name, base, n)) return all[i];
    }
    return NULL;
}

// Each directory component is opened relative to its verified parent. Never
// resolve a document-supplied subpath through a symlink or an include tree.
static CvmFile project_file(Job *j, const char *path) {
    int dir = j->root;
    const char *part = path, *slash;
    while ((slash = strchr(part, '/'))) {
        size_t len = slash - part;
        if (!len || len > 255 || (len == 1 && *part == '.') || (len == 2 && !memcmp(part, "..", 2))) {
            if (dir != j->root) close(dir);
            return (CvmFile){};
        }
        char component[256];
        memcpy(component, part, len);
        component[len] = 0;
        int next = openat(dir, component, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
        if (dir != j->root) close(dir);
        if (next < 0) return (CvmFile){};
        dir = next;
        part = slash + 1;
    }
    int fd = openat(dir, part, O_RDONLY | O_NONBLOCK | O_CLOEXEC | O_NOFOLLOW);
    if (dir != j->root) close(dir);
    return map_file(j, path, fd);
}

// Build a small negative filter on first use of each TeX directory. A
// collision still goes through open and fstat. Project inputs and generated
// files are always checked directly, including files created during the job.
static unsigned name_bit(const char *s) {
    return tree_bucket(s) & 8191;
}
static void index_dir(Job *j, unsigned i) {
    DIR *dir = opendir(j->path[i]);
    j->indexed[i] = true;
    if (dir) {
        errno = 0;
        struct dirent *entry;
        while ((entry = readdir(dir))) {
            unsigned bit = name_bit(entry->d_name);
            j->names_present[i][bit / 64] |= UINT64_C(1) << (bit % 64);
        }
        int error = errno;
        closedir(dir);
        if (!error) return;
    }
    memset(j->names_present[i], 255, sizeof j->names_present[i]);
}

static CvmFile resolve(void *ctx, const uint8_t *name, size_t n, const char *suffix) {
    Job *j = ctx;
    if (n >= 2 && name[0] == '.' && name[1] == '/') {
        name += 2;
        n -= 2;
    }
    if (!n || n > 4000 || *name == '/' || memchr(name, '\\', n) || memchr(name, 0, n))
        return (CvmFile){};
    // LaTeX reads old files before openout and the staged replacements afterwards.
    Output *out = generated(j, name, n);
    if (j->scratch && j->bbl[0]) {
        const char *base = strrchr(j->bbl, '/') + 1;
        if (strlen(base) == n && !memcmp(name, base, n)) {
            CvmFile bbl = open_file(j, j->bbl);
            if (bbl.data) return bbl;
        }
    }
    if (out) {
        const char *path = out->temp[0] ? out->temp : out->path;
        int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK | O_NOFOLLOW);
        if (fd >= 0 || out != &j->notes || out->temp[0] || errno != ENOENT)
            return map_file(j, out->path, fd);
    }
    char path[4096];
    for (unsigned k = 0; k < 2; k++) {
        if (snprintf(path, sizeof path, "%.*s%s", (int)n, name, k ? suffix : "") >= (int)sizeof path)
            continue;
        if (j->root < 0) continue;
        CvmFile f = project_file(j, path);
        if (f.data) return f;
    }
    if (memchr(name, '/', n)) return (CvmFile){};
    unsigned bits[2];
    bits[1] = name_bit(path);
    path[n] = 0;
    bits[0] = name_bit(path);
    for (unsigned i = 1; i < j->paths; i++) {
        if (!j->index && !j->indexed[i]) index_dir(j, i);
        for (unsigned k = 0; k < 2; k++) {
            if (!j->index && !(j->names_present[i][bits[k] / 64] & (UINT64_C(1) << (bits[k] % 64)))) continue;
            if (snprintf(path, sizeof path, "%s/%.*s%s", j->path[i], (int)n, name, k ? suffix : "") >=
                (int)sizeof path)
                continue;
            CvmFile f = open_file(j, path);
            if (f.data) return f;
        }
    }
    if (j->index) {
        char file[4096];
        for (unsigned k = 0; k < 2; k++) {
            if (snprintf(file, sizeof file, "%.*s%s", (int)n, name, k ? suffix : "") >= (int)sizeof file) continue;
            int fd = tree_open(j->index, file, path, sizeof path);
            if (fd >= 0) return map_file(j, path, fd);
        }
    }
    return (CvmFile){};
}

#include "cvm_cache.h"

static void diagnose(void *ctx, unsigned id, unsigned line, int err, const uint8_t *name, size_t n) {
    Job *j = ctx;
    if (j->quiet) return;
    const char *file = id < j->count ? j->names[id] : "<input>";
    fprintf(stderr, "%s:%u: CVM error %d near \\%.*s\n", file, line, err, (int)n, name);
}

static int stage(Output *out) {
    char path[sizeof out->temp];
    if (snprintf(path, sizeof path, "%s.XXXXXX", out->path) >= (int)sizeof path) return 0;
    // Keep the inode alive through rollback even if another writer replaces the path.
    out->staged_fd = mkstemp(path);
    if (out->staged_fd < 0) return 0;
    out->previous_fd = -1;
    strcpy(out->temp, path);
    int fd = dup(out->staged_fd);
    if (fd < 0) return 0;
    out->file = fdopen(fd, "wb");
    if (!out->file) close(fd);
    return out->file != NULL;
}

static int finish(Output *out) {
    FILE *f = out->file;
    out->file = NULL;
    return !f || !fclose(f);
}

static int same_file(int fd, const struct stat *expected) {
    struct stat st;
    return !fstat(fd, &st) && st.st_dev == expected->st_dev && st.st_ino == expected->st_ino;
}

static int owns_path(int fd, const char *path) {
    struct stat st;
    return fd >= 0 && !lstat(path, &st) && same_file(fd, &st);
}

static void discard(Output *out, int published) {
    if (!out->temp[0]) return;
    finish(out);
    if (owns_path(published ? out->previous_fd : out->staged_fd, out->temp)) unlink(out->temp);
    close(out->staged_fd);
    if (out->previous_fd >= 0) close(out->previous_fd);
}

static int output(void *ctx, unsigned i, int action, const uint8_t *p, size_t n) {
    Job *j = ctx;
    if (action) j->recording = false;
    if (i >= 16) return 0;
    Output *out = j->stream[i];
    if (action == 1) return out && fwrite(p, 1, n, out->file) == n && !fflush(out->file);
    j->stream[i] = NULL;
    if (out && !finish(out)) return 0;
    if (action == 0) return 1;
    out = generated(j, p, n);
    if (action != 2 || !out || out->temp[0]) {
        if (!j->quiet) fprintf(stderr, "compile: unsupported or duplicate auxiliary output %.*s\n", (int)n, p);
        return 0;
    }
    if (!stage(out)) return 0;
    j->stream[i] = out;
    return 1;
}

static int replaceable(Output *out, const char *marker, const struct stat *input,
                       const struct stat *format, int allow_empty) {
    if (!out->temp[0]) return 1;
    struct stat st;
    if (lstat(out->path, &st)) return errno == ENOENT;
    if (!S_ISREG(st.st_mode) || st.st_nlink != 1 ||
        (st.st_dev == input->st_dev && st.st_ino == input->st_ino) ||
        (st.st_dev == format->st_dev && st.st_ino == format->st_ino)) return 0;
    int empty = allow_empty && !st.st_size;
    out->previous_fd = open(out->path, (empty ? O_PATH : O_RDONLY) | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (out->previous_fd < 0 || !same_file(out->previous_fd, &st)) return 0;
    if (empty) return 1;
    char prefix[64];
    size_t n = strlen(marker);
    return n <= sizeof prefix && read(out->previous_fd, prefix, n) == (ssize_t)n && !memcmp(prefix, marker, n);
}

static int move_staged(Output *out, const char *from, const char *to) {
    unsigned flags = out->previous_fd >= 0 ? RENAME_EXCHANGE : RENAME_NOREPLACE;
    return owns_path(out->staged_fd, from) && !renameat2(AT_FDCWD, from, AT_FDCWD, to, flags);
}

static int publish(Output **outputs, size_t count) {
    size_t done = 0;
    for (size_t i = 0; i < count; i++) {
        Output *out = outputs[i];
        if (!out->temp[0]) continue;
        if (!move_staged(out, out->temp, out->path)) goto rollback;
        done = i + 1;
        if (out->previous_fd >= 0 && !owns_path(out->previous_fd, out->temp)) goto rollback;
    }
    return 1;

rollback:
    while (done) {
        Output *out = outputs[--done];
        if (!out->temp[0] || move_staged(out, out->path, out->temp)) continue;
        fprintf(stderr, "compile: rollback failed for %s\n", out->path);
        if (out->previous_fd >= 0) fprintf(stderr, "compile: check %s for the previous output\n", out->temp);
    }
    return 0;
}

static uint64_t nanos(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

static int compile_pass(Job *j, const char *format, const char *input, const char *output_path,
                        const char **dirs, unsigned count, Cache *cache, bool verbose) {
    j->paths = 1;
    for (unsigned i = 0; i < count; i++) j->path[j->paths++] = dirs[i];
    Output pdf = {.path = output_path};
    Output *outputs[] = {&pdf, &j->aux, &j->toc, &j->bookmarks, &j->nav, &j->snm, &j->spl, &j->notes};
    const size_t output_count = sizeof outputs / sizeof outputs[0];
    const char *base = strrchr(input, '/');
    base = base ? base + 1 : input;
    char jobname[4096], aux[4096], toc[4096], bookmarks[4096], nav[4096], snm[4096], root[4096] = ".";
    if (!*base || strlen(input) >= sizeof root) return 11;
    if (base != input) {
        size_t len = base - input;
        memcpy(root, input, len);
        root[len] = 0;
    }
    j->path[0] = root;
    strcpy(jobname, base);
    char *ext = strrchr(jobname, '.');
    if (ext) *ext = 0;
    const char *prefix = j->scratch ? j->scratch : "";
    const char *sep = j->scratch ? "/" : "";
    if (!*jobname || strlen(prefix) + strlen(jobname) + 6 > sizeof aux) return 11;
    snprintf(aux, sizeof aux, "%s%s%s.aux", prefix, sep, jobname);
    snprintf(nav, sizeof nav, "%s%s%s.nav", prefix, sep, jobname);
    snprintf(snm, sizeof snm, "%s%s%s.snm", prefix, sep, jobname);
    snprintf(bookmarks, sizeof bookmarks, "%s%s%s.out", prefix, sep, jobname);
    snprintf(toc, sizeof toc, "%s%s%s.toc", prefix, sep, jobname);
    snprintf(j->bbl, sizeof j->bbl, "%s%s%s.bbl", prefix, sep, jobname);
    char spl[4096], notes[4096];
    if (j->scratch) {
        snprintf(spl, sizeof spl, "%s/%s.spl", prefix, jobname);
        j->spl.path = spl;
        if (snprintf(notes, sizeof notes, "%s/%sNotes.bib", prefix, jobname) >= (int)sizeof notes) return 11;
        j->notes.path = notes;
    }
    j->aux.path = aux;
    j->toc.path = toc;
    j->bookmarks.path = bookmarks;
    j->nav.path = nav;
    j->snm.path = snm;

    // Format capture does not usually read the backend or Type 1 programs.
    // Prefer the same TeX Live installation as the supplied -I paths.
    const char *tree = "/usr/share/texlive/texmf-dist";
    size_t tree_len = strlen(tree);
    for (unsigned k = 1; k < j->paths; k++) {
        const char *dir = strstr(j->path[k], "/texmf-dist/");
        if (!dir) continue;
        tree = j->path[k];
        tree_len = (size_t)(dir - tree) + strlen("/texmf-dist");
        break;
    }
    const char *extra[] = {"tex/latex/base", "tex/latex/l3backend", "fonts/tfm/public/cm",
                           "fonts/type1/public/amsfonts/cm"};
    char fallback[4][4096];
    for (unsigned k = 0; !j->index && k < 4; k++) {
        if (tree_len < 4096 && snprintf(fallback[k], 4096, "%.*s/%s", (int)tree_len, tree, extra[k]) < 4096)
            j->path[j->paths++] = fallback[k];
    }

    struct stat src_stat, fmt_stat;
    if (stat(input, &src_stat) || !S_ISREG(src_stat.st_mode)) {
        if (!j->quiet) fprintf(stderr, "compile: cannot open input %s\n", input);
        return 11;
    }
    int fd = open(format, O_RDONLY | O_CLOEXEC | O_NONBLOCK | (j->index ? O_NOFOLLOW : 0));
    if (fd < 0 || fstat(fd, &fmt_stat) || !S_ISREG(fmt_stat.st_mode) || fmt_stat.st_size <= 0 ||
        fmt_stat.st_size > CAP) {
        if (fd >= 0) close(fd);
        if (!j->quiet) fprintf(stderr, "compile: cannot open format %s\n", format);
        return 13;
    }
    j->root = open(root, O_RDONLY | O_CLOEXEC | O_DIRECTORY);
    if (j->root < 0) {
        close(fd);
        if (!j->quiet) fprintf(stderr, "compile: cannot open project directory %s\n", root);
        return 11;
    }
    int rc = 12;
    CvmPageStream pages = {};
    CvmPdfDocument doc = {};
    uint8_t *out = mmap(NULL, OUT, PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
    uint8_t *image = mmap(NULL, CAP, PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
    size_t load = fmt_stat.st_size;
    if (out == MAP_FAILED || image == MAP_FAILED ||
        mmap(image, load, PROT_READ | PROT_WRITE, MAP_FIXED | MAP_PRIVATE, fd, 0) == MAP_FAILED) {
        if (!j->quiet) fprintf(stderr, "compile: cannot map format or job buffers\n");
        goto done;
    }
    CvmFile src = open_file(j, input);
    if (!src.data) {
        if (!j->quiet) fprintf(stderr, "compile: cannot read input %s\n", input);
        goto done;
    }
    CvmHost host = {.context = j, .lookup = lookup, .diagnose = diagnose, .output = output,
                    .jobname = jobname, .clock = j->clock};
    uint64_t start = nanos();
    struct stat binary;
    if (cache && !stat("/proc/self/exe", &binary) &&
        snprintf(cache->name, sizeof cache->name, "%s.cvmpre", jobname) < (int)sizeof cache->name) {
        j->cache = cache;
        j->format = stamp(&fmt_stat);
        j->binary = stamp(&binary);
        j->checking = true;
        bool hit = load_cache(j, &host);
        j->checking = false;
        if (!hit) {
            if (j->mapping) munmap(j->mapping, j->mapped);
            j->mapping = NULL;
            if (cache->fd >= 0) close(cache->fd);
            cache->fd = -1;
            cache->local = false;
            j->recording = true;
            host.capture = capture;
        }
    }
    uint64_t stats[3] = {}, validation = nanos() - start;
    rc = latech_accel_cvm_pages_host(src.data, src.size, NULL, 0, out, OUT, image, CAP, load, 2000000000,
                                     stats, 3, &host, &pages);
    if (verbose && stats[0]) fwrite(out, 1, stats[0], stdout);
    if (rc) {
        if (!j->quiet) fprintf(stderr, "compile: CVM failed with status %d\n", rc);
        goto done;
    }
    CvmPdfOptions options = {.dirs = j->path, .dir_count = j->paths, .compression = 6,
        .index = j->index, .indexed_open = j->index ? tree_open : NULL};
    char error[512] = {};
    if (!cvm_pdf_emit(&pages, &options, &doc, error, sizeof error)) {
        if (!j->quiet) fprintf(stderr, "compile: PDF serialization failed: %s\n", error);
        rc = 20;
        goto done;
    }
    rc = 21;
    if (!finish(&j->aux) || !finish(&j->toc) || !finish(&j->bookmarks) ||
        !finish(&j->nav) || !finish(&j->snm) || !finish(&j->spl) || !finish(&j->notes) || !stage(&pdf) ||
        fwrite(doc.data, 1, doc.len, pdf.file) != doc.len || !finish(&pdf)) {
        if (!j->quiet) fprintf(stderr, "compile: cannot stage outputs for %s\n", pdf.path);
        goto done;
    }
    if (j->scratch) {
        // Only this invocation can write here. A later pass may replace an
        // empty auxiliary or one with a class-specific header.
        for (size_t k = 0; k < output_count; k++) {
            Output *o = outputs[k];
            if (o->temp[0]) {
                if (rename(o->temp, o->path)) goto done;
            } else if (unlink(o->path) && errno != ENOENT) goto done;
        }
    } else if (!replaceable(&pdf, CVM_PDF_HEADER, &src_stat, &fmt_stat, 0) ||
        !replaceable(&j->aux, "\\relax \n", &src_stat, &fmt_stat, 0) ||
        !replaceable(&j->nav, "\\headcommand ", &src_stat, &fmt_stat, pdf.previous_fd >= 0) ||
        !replaceable(&j->snm, "\\beamer@slide ", &src_stat, &fmt_stat, pdf.previous_fd >= 0) ||
        !replaceable(&j->bookmarks, "\\BOOKMARK ", &src_stat, &fmt_stat, pdf.previous_fd >= 0) ||
        !replaceable(&j->toc, "\\contentsline ", &src_stat, &fmt_stat, pdf.previous_fd >= 0)) {
        if (!j->quiet) fprintf(stderr, "compile: refusing to replace an input, link, or unrelated output (%s, %s, %s)\n",
                pdf.path, aux, toc);
        goto done;
    } else if (!publish(outputs, output_count)) {
        if (!j->quiet) fprintf(stderr, "compile: cannot publish %s, %s or %s\n", pdf.path, aux, toc);
        goto done;
    }
    j->pages = doc.pages;
    j->resumed = host.resume != NULL;
    if (j->mapping && !host.resume) commit_cache(j);
    if (verbose)
        fprintf(stderr, "tokens=%" PRIu64 " ns=%" PRIu64 " bytes=%zu pages=%zu files=%u "
                        "preamble=%s validation_ns=%" PRIu64 "\n",
                stats[2], nanos() - start, doc.len, doc.pages, j->count,
                host.resume ? "hit" : j->mapping ? "saved" : "none", validation);
    rc = 0;
done:
    close(fd);
    close(j->root);
    if (j->mapping) munmap(j->mapping, j->mapped);
    for (size_t k = 0; k < output_count; k++) discard(outputs[k], rc == 0);
    cvm_pdf_free(&doc);
    cvm_pages_free(&pages);
    for (unsigned k = 0; k < j->count; k++)
        if (j->files[k].size) munmap((void *)j->files[k].data, j->files[k].size);
    if (out != MAP_FAILED) munmap(out, OUT);
    if (image != MAP_FAILED) munmap(image, CAP);
    return rc;
}

static int compile_document(const char *format, const char *input, const char *pdf,
                            const char **dirs, unsigned count, unsigned passes,
                            const char *directory, bool verbose) {
    if (!passes || passes > 3 || count > PATHS - 5 || strlen(pdf) < 4 ||
        strcmp(pdf + strlen(pdf) - 4, ".pdf")) return 10;
    Cache cache = {.fd = -1, .dir = -1};
    if (directory && *directory) {
        struct stat st;
        cache.dir = open(directory, O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC | O_RDONLY);
        if (cache.dir < 0 || fstat(cache.dir, &st) || st.st_uid != geteuid() || (st.st_mode & 077)) {
            if (cache.dir >= 0) close(cache.dir);
            fprintf(stderr, "compile: cache directory must be private and owned by the current user\n");
            return 10;
        }
    }
    int rc = 0;
    for (unsigned i = 0; i < passes && !rc; i++) {
        Job *job = calloc(1, sizeof *job);
        if (!job) { rc = 12; break; }
        rc = compile_pass(job, format, input, pdf, dirs, count,
                          passes > 1 || cache.dir >= 0 ? &cache : NULL, verbose);
        free(job);
    }
    if (cache.fd >= 0) close(cache.fd);
    if (cache.dir >= 0) close(cache.dir);
    return rc;
}

// Blood owns the NUL-separated directory list for the duration of this call.
uint32_t latech_accel_cvm_compile_document(const char *format, const char *input, const char *pdf,
                                          const uint8_t *paths, size_t length, uint32_t passes,
                                          const char *cache_dir) {
    const char *dirs[PATHS];
    unsigned count = 0;
    while (length) {
        const uint8_t *end = memchr(paths, 0, length);
        if (!end || end == paths || count >= PATHS - 5) return 10;
        dirs[count++] = (const char *)paths;
        length -= (size_t)(end - paths) + 1;
        paths = end + 1;
    }
    return compile_document(format, input, pdf, dirs, count, passes, cache_dir, false);
}

typedef struct {
    TreeIndex index;
    Cache cache;
    CvmClock clock;
    bool quiet;
} Session;

void latech_accel_cvm_close(Session *s) {
    if (s->cache.fd >= 0) close(s->cache.fd);
    if (s->cache.dir >= 0) close(s->cache.dir);
    tree_free(&s->index);
    free(s);
}

static bool private_dir(const char *path) {
    struct stat st;
    return !lstat(path, &st) && S_ISDIR(st.st_mode) && st.st_uid == geteuid() && !(st.st_mode & 077);
}

Session *latech_accel_cvm_open(const uint8_t *roots, size_t length, const char *cache, uint32_t quiet,
                              uint32_t year, uint32_t month, uint32_t day, uint32_t minute, const char *creation) {
    if (!year || year > 9999 || !month || month > 12 || !day || day > 31 || minute >= 1440 ||
        !creation || !*creation || strlen(creation) >= sizeof(((CvmClock *)0)->timestamp)) return NULL;
    Session *s = calloc(1, sizeof *s);
    if (!s) return NULL;
    s->clock = (CvmClock){.registers = {minute, day, month, year}};
    memcpy(s->clock.timestamp, creation, strlen(creation) + 1);
    s->cache.dir = s->cache.fd = -1;
    s->quiet = quiet;
    if (*cache && (!private_dir(cache) ||
        (s->cache.dir = open(cache, O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC | O_RDONLY)) < 0)) goto fail;
    while (length) {
        const uint8_t *end = memchr(roots, 0, length);
        if (!end || end == roots || !tree_add(&s->index, (const char *)roots)) goto fail;
        length -= (size_t)(end - roots) + 1;
        roots = end + 1;
    }
    return s;
fail:
    latech_accel_cvm_close(s);
    return NULL;
}

// INITEX sees only the installation trees, never the project or the caller's cwd.
uint32_t latech_accel_cvm_build_format(Session *s, const char *ini, const char *dir, uint32_t fresh,
                                       uint8_t *reused, size_t count) {
    if (count != 1) return 10;
    *reused = 0;
    char format[4096];
    if (!private_dir(dir) || snprintf(format, sizeof format, "%s/pdflatex.cvm", dir) >= (int)sizeof format) return 10;
    if (!fresh) {
        int fd = open(format, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
        struct stat st;
        uint32_t magic;
        bool hit = private_file(fd, &st) && st.st_size >= 32 && st.st_size <= CAP &&
                   read(fd, &magic, sizeof magic) == sizeof magic && magic == 0x324d5643;
        if (fd >= 0) close(fd);
        if (hit) {
            *reused = 1;
            return 0;
        }
    }
    Job *j = calloc(1, sizeof *j);
    if (!j) return 12;
    j->quiet = s->quiet;
    j->index = &s->index;
    j->root = -1;
    char probe[4096];
    snprintf(probe, sizeof probe, "%s/texsys.aux", dir);
    j->aux.path = probe;
    CvmFile src = open_file(j, ini);
    CvmHost host = {.context = j, .lookup = lookup, .diagnose = diagnose, .output = output, .jobname = "pdflatex"};
    uint64_t stats[3] = {};
    uint8_t *out = mmap(NULL, OUT, PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
    uint8_t *image = mmap(NULL, CAP, PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
    Output file = {.path = format};
    int rc = 12;
    if (src.data && out != MAP_FAILED && image != MAP_FAILED) {
        rc = latech_accel_cvm_host(src.data, src.size, NULL, 0, out, OUT, image, CAP, 0, 2000000000, stats, 3, &host);
        if (!rc && (!stats[1] || !stage(&file) || fwrite(image, 1, stats[1], file.file) != stats[1] ||
                    !finish(&file) || rename(file.temp, format))) rc = 17;
    }
    discard(&file, 0);
    discard(&j->aux, 0);
    for (unsigned i = 0; i < j->count; i++)
        if (j->files[i].size) munmap((void *)j->files[i].data, j->files[i].size);
    if (out != MAP_FAILED) munmap(out, OUT);
    if (image != MAP_FAILED) munmap(image, CAP);
    free(j);
    return rc;
}

uint32_t latech_accel_cvm_pass(Session *s, const char *format, const char *input, const char *scratch,
                               const char *destination, const uint8_t *paths, size_t length,
                               uint64_t *stats, size_t count) {
    const char *dirs[64];
    unsigned n = 0;
    while (length) {
        const uint8_t *end = memchr(paths, 0, length);
        if (!end || end == paths || n >= 64) return 10;
        dirs[n++] = (const char *)paths;
        length -= (size_t)(end - paths) + 1;
        paths = end + 1;
    }
    char pdf[4096];
    if (count != 2 || !private_dir(scratch) || snprintf(pdf, sizeof pdf, "%s/result.pdf", scratch) >= (int)sizeof pdf)
        return 10;
    Job *j = calloc(1, sizeof *j);
    if (!j) return 12;
    j->index = &s->index;
    j->quiet = s->quiet;
    j->clock = &s->clock;
    j->scratch = scratch;
    struct stat st;
    if (!stat(destination, &st)) j->destination = &st;
    int rc = compile_pass(j, format, input, pdf, dirs, n, &s->cache, false);
    if (!rc && j->destination_read) rc = 22;
    stats[0] = j->pages;
    stats[1] = j->resumed;
    free(j);
    return rc;
}
