#include "../native/cvm_driver.c"

int main(int argc, char **argv) {
    unsigned passes = 1;
    const char *cache = NULL;
    int i = 1;
    while (i + 1 < argc) {
        if (!strcmp(argv[i], "--passes")) {
            if (strcmp(argv[i+1], "1") && strcmp(argv[i+1], "2") && strcmp(argv[i+1], "3")) return 10;
            passes = argv[i+1][0] - '0';
        } else if (!strcmp(argv[i], "--cache-dir")) {
            cache = argv[i+1];
        } else break;
        i += 2;
    }
    const char *dirs[PATHS];
    unsigned count = 0;
    while (i + 1 < argc && !strcmp(argv[i], "-I") && count < PATHS - 5) {
        dirs[count++] = argv[i+1];
        i += 2;
    }
    if (argc - i != 3 || !strcmp(argv[i], "-I")) {
        fprintf(stderr, "usage: compile [--passes 1|2|3] [--cache-dir private-dir] [-I directory]... format.cvm input.tex output.pdf\n");
        return 10;
    }
    return compile_document(argv[i], argv[i+1], argv[i+2], dirs, count, passes, cache, true);
}
