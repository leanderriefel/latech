// The private cache is trusted native state, never a project input. Record the
// exact lookup requests, including misses, and replay them in search order.
static Stamp stamp(const struct stat *s) {
    return (Stamp){s->st_dev, s->st_ino, s->st_size, s->st_mtim, s->st_ctim};
}

static CvmFile lookup(void *ctx, const uint8_t *name, size_t n, const char *suffix) {
    Job *j = ctx;
    CvmFile f = resolve(ctx, name, n, suffix);
    if (j->recording) {
        size_t k = strlen(suffix) + 1;
        size_t len = sizeof(Query) + n + k;
        if (len > sizeof j->queries - j->used || n > 4000) {
            j->recording = false;
        } else {
            Query q = {.name = n, .suffix = k};
            if (f.data) q.file = j->stamps[f.id];
            uint8_t *p = j->queries + j->used;
            memcpy(p, &q, sizeof q);
            memcpy(p + sizeof q, name, n);
            memcpy(p + sizeof q + n, suffix, k);
            j->used += len;
        }
    }
    return f;
}

static bool unchanged(Job *j, const uint8_t *p, size_t len) {
    while (len) {
        Query q;
        if (len < sizeof q) return false;
        memcpy(&q, p, sizeof q);
        p += sizeof q;
        len -= sizeof q;
        size_t bytes = (size_t)q.name + q.suffix;
        if (!q.suffix || bytes > len || p[bytes - 1]) return false;
        CvmFile f = resolve(j, p, q.name, (const char *)p + q.name);
        Stamp found = {};
        if (f.data) {
            found = j->stamps[f.id];
            j->count--;
        }
        if (memcmp(&found, &q.file, sizeof found)) return false;
        p += bytes;
        len -= bytes;
    }
    return true;
}

#if defined(__x86_64__)
#include <immintrin.h>
__attribute__((target("sse4.2")))
static uint64_t cache_crc(const uint8_t *p, size_t n) {
    uint64_t a = 0, b = 1, c = 2;
    while (n >= 24) {
        uint64_t words[3];
        memcpy(words, p, 24);
        a = _mm_crc32_u64(a, words[0]);
        b = _mm_crc32_u64(b, words[1]);
        c = _mm_crc32_u64(c, words[2]);
        p += 24;
        n -= 24;
    }
    while (n--) a = _mm_crc32_u8(a, *p++);
    return (a << 32) | _mm_crc32_u64(b, c);
}
#endif

static uint64_t checksum(const uint8_t *p, size_t len) {
#if defined(__x86_64__)
    if (__builtin_cpu_supports("sse4.2")) return cache_crc(p, len);
#endif
    uint64_t hash = 14695981039346656037ull;
    for (size_t i = 0; i < len; i++) hash = (hash ^ p[i]) * 1099511628211ull;
    return hash;
}

static bool private_file(int fd, struct stat *s) {
    return fd >= 0 && !fstat(fd, s) && S_ISREG(s->st_mode) && s->st_uid == geteuid() &&
           !(s->st_mode & 077) && s->st_nlink == 1;
}

static bool load_cache(Job *j, CvmHost *host) {
    Cache *c = j->cache;
    struct stat s;
    if (c->fd < 0 && c->dir >= 0) {
        c->fd = openat(c->dir, c->name, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
        if (!private_file(c->fd, &s)) return false;
    }
    if (c->fd < 0 || fstat(c->fd, &s) || s.st_size < (off_t)sizeof(CacheHeader) || s.st_size > CAP + OUT)
        return false;
    uint8_t *map = mmap(NULL, s.st_size + CAP, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (map == MAP_FAILED) return false;
    j->mapping = map;
    j->mapped = s.st_size + CAP;
    if (mmap(map, s.st_size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_FIXED, c->fd, 0) == MAP_FAILED)
        return false;
    CacheHeader *h = (CacheHeader *)map;
    if (h->magic != PRE_MAGIC || h->prefix > j->files[0].size || h->queries > sizeof j->queries ||
        memcmp(&h->format, &j->format, sizeof j->format) || memcmp(&h->binary, &j->binary, sizeof j->binary))
        return false;
    size_t off = (sizeof *h + h->prefix + h->queries + 7) & ~(size_t)7;
    if (off >= (size_t)s.st_size || memcmp(h + 1, j->files[0].data, h->prefix)) return false;
    if (!c->local && h->check != checksum(map + 8, s.st_size - 8)) return false;
    if ((host->clock != NULL) != (h->clock.timestamp[0] != 0)) return false;
    if (host->clock) {
        for (unsigned i = 0; i < CVM_CLOCK_FIELDS; i++)
            if ((h->observed_clock & (1u << i)) && h->clock.registers[i] != host->clock->registers[i]) return false;
        if (strnlen(h->clock.timestamp, sizeof h->clock.timestamp) != strlen(host->clock->timestamp)) return false;
        if ((h->observed_clock & CVM_CREATION_DATE) &&
            memcmp(h->clock.timestamp, host->clock->timestamp, sizeof h->clock.timestamp)) return false;
    }
    if (!unchanged(j, map + sizeof *h + h->prefix, h->queries)) return false;
    host->observed_clock = h->observed_clock;
    host->resume = map + off;
    host->length = s.st_size - off;
    host->prefix = h->prefix;
    return true;
}

static uint8_t *capture(void *ctx, size_t prefix, size_t length, uint32_t observed_clock) {
    Job *j = ctx;
    if (!j->recording || prefix > OUT) return NULL;
    j->recording = false;
    Cache *c = j->cache;
    size_t offset = (sizeof(CacheHeader) + prefix + j->used + 7) & ~(size_t)7;
    size_t size = offset + length;
    if (size > CAP + OUT) return NULL;
    int fd = c->dir < 0 ? memfd_create("latech-preamble", MFD_CLOEXEC) :
             openat(c->dir, ".", O_RDWR | O_TMPFILE | O_CLOEXEC, 0600);
    if (fd < 0) return NULL;
    if (c->fd >= 0) close(c->fd);
    c->fd = fd;
    if (posix_fallocate(fd, 0, size)) return NULL;
    uint8_t *map = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (map == MAP_FAILED) return NULL;
    j->mapping = map;
    j->mapped = size;
    CacheHeader *h = (CacheHeader *)map;
    *h = (CacheHeader){.magic = PRE_MAGIC, .prefix = prefix, .queries = j->used,
                       .format = j->format, .binary = j->binary, .observed_clock = observed_clock};
    if (j->clock) h->clock = *j->clock;
    memcpy(h + 1, j->files[0].data, prefix);
    memcpy(map + sizeof *h + prefix, j->queries, j->used);
    return map + offset;
}

static void commit_cache(Job *j) {
    Cache *c = j->cache;
    c->local = true;
    if (c->dir < 0) return;
    CacheHeader *h = j->mapping;
    h->check = checksum((uint8_t *)h + 8, j->mapped - 8);
    char tmp[128];
    snprintf(tmp, sizeof tmp, ".cvmpre-%ld-%d", (long)getpid(), c->fd);
    int old = openat(c->dir, c->name, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    unsigned flags = RENAME_NOREPLACE;
    if (old >= 0) {
        struct stat st;
        CacheHeader previous;
        bool ours = private_file(old, &st) && read(old, &previous, sizeof previous) == sizeof previous &&
                    previous.magic == PRE_MAGIC;
        close(old);
        if (!ours) return;
        flags = 0;
    }
    if (linkat(c->fd, "", c->dir, tmp, AT_EMPTY_PATH)) return;
    if (renameat2(c->dir, tmp, c->dir, c->name, flags)) unlinkat(c->dir, tmp, 0);
}
