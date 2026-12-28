#define _GNU_SOURCE
#include <fcntl.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
extern uint32_t latech_accel_bench(const uint8_t *, size_t, uint8_t *, size_t, uint8_t *, size_t, uint64_t,
                                   uint64_t *, size_t);
static uint64_t nanos(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}
int main(int argc, char **argv) {
    uint8_t src[8192], out[4096], *image = NULL;
    uint64_t load = 0, cap = 0, stats[3] = {};
    if (argc != 2 && argc != 4) return 10;
    FILE *f = fopen(argv[1], "r");
    if (!f) return 11;
    size_t n = fread(src, 1, sizeof(src), f);
    if (!feof(f)) return 12;
    fclose(f);
    uint64_t start = nanos();
    if (argc == 4) {
        if (!strcmp(argv[2], "load")) {
            int fd = open(argv[3], O_RDONLY);
            struct stat st;
            if (fd < 0 || fstat(fd, &st)) return 13;
            cap = load = st.st_size;
            image = mmap(NULL, cap, PROT_READ | PROT_WRITE, MAP_PRIVATE, fd, 0);
            close(fd);
        } else if (!strcmp(argv[2], "save")) {
            cap = 1 << 22;
            image = mmap(NULL, cap, PROT_READ | PROT_WRITE, MAP_ANONYMOUS | MAP_PRIVATE, -1, 0);
        } else
            return 14;
        if (image == MAP_FAILED) return 15;
    }
    int ret = latech_accel_bench(src, n, out, sizeof(out), image, cap, load, stats, 3);
    if (ret) return ret;
    if (!stats[2] || stats[0] > sizeof(out)) return 17;
    if (argc == 4 && !load) {
        if (!stats[1] || stats[1] > cap) return 16;
        f = fopen(argv[3], "wb");
        if (!f || fwrite(image, 1, stats[1], f) != stats[1] || fclose(f)) return 16;
    }
    fprintf(stderr, "tokens=%" PRIu64 " ns=%" PRIu64 "\n", stats[2], nanos() - start);
    if (image) munmap(image, cap);
    fwrite(out, 1, stats[0], stdout);
    return 0;
}
