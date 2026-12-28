#define _GNU_SOURCE
#include "../native/cvm_host.h"
#include "../native/cvm_pdf_emit.h"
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

enum { PATHS = 1024, FILES_MAX = 4096, CAP = 272 << 20, OUT = 16 << 20 };

typedef struct {
    const char *path;
    char temp[4096];
    FILE *file;
    int staged_fd, previous_fd;
} Output;

typedef struct {
    const char *path[PATHS];
    unsigned paths, count;
    uint64_t names_present[PATHS][128];
    bool indexed[PATHS];
    int root;
    CvmFile files[FILES_MAX];
    char names[FILES_MAX][4096];
    Output aux, toc, bookmarks, nav, snm;
    Output *stream[16];
} Job;

static Job job;

static CvmFile map_file(Job *j, const char *path, int fd) {
    if (fd < 0) return (CvmFile){};
    struct stat s;
    if (j->count >= FILES_MAX || strlen(path) >= sizeof j->names[0] ||
        fstat(fd, &s) || !S_ISREG(s.st_mode) || s.st_size < 0 || s.st_size > UINT32_MAX) {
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

static CvmFile open_file(Job *j, const char *path) {
    return map_file(j, path, open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK));
}

static Output *generated(Job *j, const uint8_t *name, size_t n) {
    if (strlen(j->aux.path) == n && !memcmp(name, j->aux.path, n)) return &j->aux;
    if (strlen(j->nav.path) == n && !memcmp(name, j->nav.path, n)) return &j->nav;
    if (strlen(j->snm.path) == n && !memcmp(name, j->snm.path, n)) return &j->snm;
    if (strlen(j->bookmarks.path) == n && !memcmp(name, j->bookmarks.path, n)) return &j->bookmarks;
    if (strlen(j->toc.path) == n && !memcmp(name, j->toc.path, n)) return &j->toc;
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
    unsigned h = 2166136261u;
    while (*s) h = (h ^ (unsigned char)*s++) * 16777619u;
    return h & 8191;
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

static CvmFile lookup(void *ctx, const uint8_t *name, size_t n, const char *suffix) {
    Job *j = ctx;
    if (n >= 2 && name[0] == '.' && name[1] == '/') {
        name += 2;
        n -= 2;
    }
    if (!n || n > 4000 || *name == '/' || memchr(name, '\\', n) || memchr(name, 0, n))
        return (CvmFile){};
    // LaTeX reads old files before openout and the staged replacements afterwards.
    Output *out = generated(j, name, n);
    if (out) {
        const char *path = out->temp[0] ? out->temp : out->path;
        return map_file(j, out->path, open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK | O_NOFOLLOW));
    }
    char path[4096];
    for (unsigned k = 0; k < 2; k++) {
        if (snprintf(path, sizeof path, "%.*s%s", (int)n, name, k ? suffix : "") >= (int)sizeof path)
            continue;
        CvmFile f = project_file(j, path);
        if (f.data) return f;
    }
    if (memchr(name, '/', n)) return (CvmFile){};
    unsigned bits[2];
    bits[1] = name_bit(path);
    path[n] = 0;
    bits[0] = name_bit(path);
    for (unsigned i = 1; i < j->paths; i++) {
        if (!j->indexed[i]) index_dir(j, i);
        for (unsigned k = 0; k < 2; k++) {
            if (!(j->names_present[i][bits[k] / 64] & (UINT64_C(1) << (bits[k] % 64)))) continue;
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
    if (i >= 16) return 0;
    Output *out = j->stream[i];
    if (action == 1) return out && fwrite(p, 1, n, out->file) == n && !fflush(out->file);
    j->stream[i] = NULL;
    if (out && !finish(out)) return 0;
    if (action == 0) return 1;
    out = generated(j, p, n);
    if (action != 2 || !out || out->temp[0]) {
        fprintf(stderr, "compile: unsupported or duplicate auxiliary output %.*s\n", (int)n, p);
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

int main(int argc, char **argv) {
    int i = 1;
    job.paths = 1;
    while (i + 1 < argc && !strcmp(argv[i], "-I") && job.paths < PATHS - 4) {
        job.path[job.paths++] = argv[i + 1];
        i += 2;
    }
    if (argc - i != 3 || !strcmp(argv[i], "-I") || strlen(argv[i + 2]) < 4 ||
        strcmp(argv[i + 2] + strlen(argv[i + 2]) - 4, ".pdf")) {
        fprintf(stderr, "usage: compile [-I directory]... format.cvm input.tex output.pdf\n");
        return 10;
    }
    const char *format = argv[i], *input = argv[i + 1];
    Output pdf = {.path = argv[i + 2]};
    Output *outputs[] = {&pdf, &job.aux, &job.toc, &job.bookmarks, &job.nav, &job.snm};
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
    job.path[0] = root;
    strcpy(jobname, base);
    char *ext = strrchr(jobname, '.');
    if (ext) *ext = 0;
    if (!*jobname || snprintf(aux, sizeof aux, "%s.aux", jobname) >= (int)sizeof aux ||
        snprintf(nav, sizeof nav, "%s.nav", jobname) >= (int)sizeof nav ||
        snprintf(snm, sizeof snm, "%s.snm", jobname) >= (int)sizeof snm ||
        snprintf(bookmarks, sizeof bookmarks, "%s.out", jobname) >= (int)sizeof bookmarks ||
        snprintf(toc, sizeof toc, "%s.toc", jobname) >= (int)sizeof toc) return 11;
    job.aux.path = aux;
    job.toc.path = toc;
    job.bookmarks.path = bookmarks;
    job.nav.path = nav;
    job.snm.path = snm;

    // Format capture does not usually read the backend or Type 1 programs.
    // Prefer the same TeX Live installation as the supplied -I paths.
    const char *tree = "/usr/share/texlive/texmf-dist";
    size_t tree_len = strlen(tree);
    for (unsigned k = 1; k < job.paths; k++) {
        const char *dir = strstr(job.path[k], "/texmf-dist/");
        if (!dir) continue;
        tree = job.path[k];
        tree_len = (size_t)(dir - tree) + strlen("/texmf-dist");
        break;
    }
    const char *extra[] = {"tex/latex/base", "tex/latex/l3backend", "fonts/tfm/public/cm",
                           "fonts/type1/public/amsfonts/cm"};
    char fallback[4][4096];
    for (unsigned k = 0; k < 4; k++) {
        if (tree_len < 4096 && snprintf(fallback[k], 4096, "%.*s/%s", (int)tree_len, tree, extra[k]) < 4096)
            job.path[job.paths++] = fallback[k];
    }

    struct stat src_stat, fmt_stat;
    if (stat(input, &src_stat) || !S_ISREG(src_stat.st_mode)) {
        fprintf(stderr, "compile: cannot open input %s\n", input);
        return 11;
    }
    int fd = open(format, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0 || fstat(fd, &fmt_stat) || !S_ISREG(fmt_stat.st_mode) || fmt_stat.st_size <= 0 ||
        fmt_stat.st_size > CAP) {
        if (fd >= 0) close(fd);
        fprintf(stderr, "compile: cannot open format %s\n", format);
        return 13;
    }
    job.root = open(root, O_RDONLY | O_CLOEXEC | O_DIRECTORY);
    if (job.root < 0) {
        close(fd);
        fprintf(stderr, "compile: cannot open project directory %s\n", root);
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
        fprintf(stderr, "compile: cannot map format or job buffers\n");
        goto done;
    }
    CvmFile src = open_file(&job, input);
    if (!src.data) {
        fprintf(stderr, "compile: cannot read input %s\n", input);
        goto done;
    }
    CvmHost host = {&job, lookup, diagnose, output, jobname};
    uint64_t stats[3] = {}, start = nanos();
    rc = latech_accel_cvm_pages_host(src.data, src.size, NULL, 0, out, OUT, image, CAP, load, 2000000000,
                                     stats, 3, &host, &pages);
    if (stats[0]) fwrite(out, 1, stats[0], stdout);
    if (rc) {
        fprintf(stderr, "compile: CVM failed with status %d\n", rc);
        goto done;
    }
    CvmPdfOptions options = {.dirs = job.path, .dir_count = job.paths, .compression = 6};
    char error[512] = {};
    if (!cvm_pdf_emit(&pages, &options, &doc, error, sizeof error)) {
        fprintf(stderr, "compile: PDF serialization failed: %s\n", error);
        rc = 20;
        goto done;
    }
    rc = 21;
    if (!finish(&job.aux) || !finish(&job.toc) || !finish(&job.bookmarks) ||
        !finish(&job.nav) || !finish(&job.snm) || !stage(&pdf) ||
        fwrite(doc.data, 1, doc.len, pdf.file) != doc.len || !finish(&pdf)) {
        fprintf(stderr, "compile: cannot stage outputs for %s\n", pdf.path);
        goto done;
    }
    if (!replaceable(&pdf, CVM_PDF_HEADER, &src_stat, &fmt_stat, 0) ||
        !replaceable(&job.aux, "\\relax \n", &src_stat, &fmt_stat, 0) ||
        !replaceable(&job.nav, "\\headcommand ", &src_stat, &fmt_stat, pdf.previous_fd >= 0) ||
        !replaceable(&job.snm, "\\beamer@slide ", &src_stat, &fmt_stat, pdf.previous_fd >= 0) ||
        !replaceable(&job.bookmarks, "\\BOOKMARK ", &src_stat, &fmt_stat, pdf.previous_fd >= 0) ||
        !replaceable(&job.toc, "\\contentsline ", &src_stat, &fmt_stat, pdf.previous_fd >= 0)) {
        fprintf(stderr, "compile: refusing to replace an input, link, or unrelated output (%s, %s, %s)\n",
                pdf.path, aux, toc);
        goto done;
    }
    if (!publish(outputs, output_count)) {
        fprintf(stderr, "compile: cannot publish %s, %s or %s\n", pdf.path, aux, toc);
        goto done;
    }
    fprintf(stderr, "tokens=%" PRIu64 " ns=%" PRIu64 " bytes=%zu pages=%zu files=%u\n",
            stats[2], nanos() - start, doc.len, doc.pages, job.count);
    rc = 0;
done:
    close(fd);
    close(job.root);
    for (size_t k = 0; k < output_count; k++) discard(outputs[k], rc == 0);
    cvm_pdf_free(&doc);
    cvm_pages_free(&pages);
    for (unsigned k = 0; k < job.count; k++)
        if (job.files[k].size) munmap((void *)job.files[k].data, job.files[k].size);
    if (out != MAP_FAILED) munmap(out, OUT);
    if (image != MAP_FAILED) munmap(image, CAP);
    return rc;
}
