// The CLI supplies ordered TeX Live roots. Keep ls-R in memory for all passes.
// A bucket points into the owned, split database, never into Blood's buffers.
typedef struct {
    const char *root, *dir, *name;
    unsigned next;
} TreeEntry;
typedef struct {
    char *text[16];
    TreeEntry *entries;
    unsigned first[65536], last[65536], used, capacity, trees;
} TreeIndex;

static void tree_free(TreeIndex *index) {
    for (unsigned i = 0; i < index->trees; i++) free(index->text[i]);
    free(index->entries);
}

static unsigned tree_bucket(const char *s) {
    unsigned h = 2166136261u;
    while (*s) h = (h ^ (unsigned char)*s++) * 16777619u;
    return h & 65535;
}

static bool tree_add(TreeIndex *index, const char *root) {
    char path[4096];
    if (index->trees == 16 || snprintf(path, sizeof path, "%s/ls-R", root) >= (int)sizeof path) return false;
    int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return false;
    struct stat s;
    if (fstat(fd, &s) || !S_ISREG(s.st_mode) || s.st_size <= 0 || s.st_size > 32 << 20) {
        close(fd);
        return false;
    }
    size_t n = strlen(root) + 1;
    char *base = index->text[index->trees++] = malloc(n + s.st_size + 1);
    if (!base) { close(fd); return false; }
    memcpy(base, root, n);
    char *p = base + n;
    ssize_t got = read(fd, p, s.st_size);
    close(fd);
    if (got != s.st_size || memchr(p, 0, got)) return false;
    p[got] = 0;
    char *line = strsep(&p, "\n");
    line[strcspn(line, "\r")] = 0;
    if (strcmp(line, "% ls-R -- filename database for kpathsea; do not change this line.")) return false;
    const char *dir = NULL;
    while ((line = strsep(&p, "\n"))) {
        size_t len = strlen(line);
        if (len && line[len - 1] == '\r') line[--len] = 0;
        if (!len) continue;
        if (line[len - 1] == ':') {
            dir = NULL;
            line[len - 1] = 0;
            if (strncmp(line, "./", 2) || strstr(line, "/../") || (len >= 4 && !strcmp(line + len - 4, "/.."))) continue;
            line += 2;
            if (!strncmp(line, "tex/latex/", 10) || !strncmp(line, "tex/generic/", 12) ||
                !strncmp(line, "tex/plain/", 10) || !strncmp(line, "fonts/tfm/", 10) ||
                !strncmp(line, "fonts/type1/", 12) || !strncmp(line, "fonts/enc/", 10) ||
                !strncmp(line, "fonts/map/pdftex/", 17)) dir = line;
            continue;
        }
        if (!dir || strchr(line, '/')) continue;
        if (index->used + 1 >= index->capacity) {
            if (index->capacity >= 1u << 20) return false;
            index->capacity = index->capacity ? 2 * index->capacity : 65536;
            TreeEntry *entries = realloc(index->entries, index->capacity * sizeof *entries);
            if (!entries) return false;
            index->entries = entries;
        }
        unsigned slot = tree_bucket(line), id = ++index->used;
        index->entries[id] = (TreeEntry){base, dir, line, 0};
        if (index->last[slot]) index->entries[index->last[slot]].next = id;
        else index->first[slot] = id;
        index->last[slot] = id;
    }
    return true;
}

static int tree_open(void *ctx, const char *name, char *path, size_t size) {
    TreeIndex *index = ctx;
    for (unsigned id = index->first[tree_bucket(name)]; id; id = index->entries[id].next) {
        TreeEntry e = index->entries[id];
        if (strcmp(e.name, name) || snprintf(path, size, "%s/%s/%s", e.root, e.dir, name) >= (int)size) continue;
        int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
        if (fd >= 0) return fd;
    }
    return -1;
}
