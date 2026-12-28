#define _GNU_SOURCE
#include "avx2.h"
#include <limits.h>
#include <setjmp.h>
#include <string.h>
#include <sys/mman.h>

// Characters pack category and byte. Arguments use category 16. Control sequences
// carry an interned index. LITERAL exists only on the expansion stack.
typedef uint32_t T;
typedef uint8_t Byte;
extern uint32_t latech_accel_available(void);
extern uint64_t latech_accel_letters(const Byte *, size_t);
extern uint64_t latech_accel_line(const Byte *, size_t);

enum {
    CS = 65536,
    ARG = 4096,
    SP = 10 * 256 + 32,
    LITERAL = 1u << 30,
    HASH = 32768,
    SYMBOLS = 16384,
    NAMES = 262144,
    POOL = 4194304,
    CAT = SYMBOLS,
    EOL = CAT + 256,
    ESC = EOL + 1,
    COUNTS = ESC + 1,
    DIMENS = COUNTS + 32768,
    TOKENS = DIMENS + 32768,
    SLOTS = TOKENS + 32768,
    DEPTH = 16384,
    TEMP = 1048576,
    MAGIC = 0x314d5643,
};
enum { BAD = 1, LIMIT, DEPTH_ERROR, CAPACITY, UNDEFINED, ARITH, FORMAT, FILE_ERROR, UNSUPPORTED };
enum { GLOBAL = 1, LONG = 2, OUTER = 4, PROTECTED = 8 };
enum {
    Undefined,
    Character,
    Relax,
    Par,
    Def,
    Prefix,
    Let,
    Futurelet,
    Register,
    Alias,
    Shorthand,
    Math,
    Begin,
    EndGroup,
    Aftergroup,
    Afterassignment,
    Message,
    Immediate,
    Write,
    End,
    Dump,
    Macro,
    Expandafter,
    Noexpand,
    Csname,
    Endcsname,
    String,
    Meaning,
    The,
    Number,
    Roman,
    Detokenize,
    Unexpanded,
    Input,
    Scantokens,
    Numexpr,
    Unless,
    If,
    Ifcat,
    Ifnum,
    Ifdim,
    Ifodd,
    Iftrue,
    Iffalse,
    Ifx,
    Ifcase,
    Ifdefined,
    Ifcsname,
    Else,
    Or,
    Fi,
    Ops
};
typedef struct {
    Byte op, flags;
    uint16_t level;
    int32_t val;
} Eq;
static const struct {
    const char *name;
    int op, val;
} prim[] = {{"relax", Relax, 0},
            {"par", Par, 0},
            {"def", Def, 0},
            {"gdef", Def, 1},
            {"edef", Def, 2},
            {"xdef", Def, 3},
            {"global", Prefix, GLOBAL},
            {"long", Prefix, LONG},
            {"outer", Prefix, OUTER},
            {"protected", Prefix, PROTECTED},
            {"let", Let, 0},
            {"futurelet", Futurelet, 0},
            {"catcode", Register, CAT},
            {"escapechar", Alias, ESC},
            {"endlinechar", Alias, EOL},
            {"count", Register, COUNTS},
            {"dimen", Register, DIMENS},
            {"toks", Register, TOKENS},
            {"countdef", Shorthand, COUNTS},
            {"dimendef", Shorthand, DIMENS},
            {"toksdef", Shorthand, TOKENS},
            {"advance", Math, 0},
            {"multiply", Math, 1},
            {"divide", Math, 2},
            {"begingroup", Begin, 0},
            {"endgroup", EndGroup, 0},
            {"bgroup", Character, 256 + '{'},
            {"egroup", Character, 512 + '}'},
            {"aftergroup", Aftergroup, 0},
            {"afterassignment", Afterassignment, 0},
            {"message", Message, 0},
            {"immediate", Immediate, 0},
            {"write", Write, 0},
            {"end", End, 0},
            {"bye", End, 0},
            {"dump", Dump, 0},
            {"expandafter", Expandafter, 0},
            {"noexpand", Noexpand, 0},
            {"csname", Csname, 0},
            {"endcsname", Endcsname, 0},
            {"string", String, 0},
            {"meaning", Meaning, 0},
            {"the", The, 0},
            {"number", Number, 0},
            {"romannumeral", Roman, 0},
            {"detokenize", Detokenize, 0},
            {"unexpanded", Unexpanded, 0},
            {"input", Input, 0},
            {"scantokens", Scantokens, 0},
            {"numexpr", Numexpr, 0},
            {"unless", Unless, 0},
            {"if", If, 0},
            {"ifcat", Ifcat, 0},
            {"ifnum", Ifnum, 0},
            {"ifdim", Ifdim, 0},
            {"ifodd", Ifodd, 0},
            {"iftrue", Iftrue, 0},
            {"iffalse", Iffalse, 0},
            {"ifx", Ifx, 0},
            {"ifcase", Ifcase, 0},
            {"ifdefined", Ifdefined, 0},
            {"ifcsname", Ifcsname, 0},
            {"else", Else, 0},
            {"or", Or, 0},
            {"fi", Fi, 0}};

// All references inside the image are indices. Resume on a writable private map.
typedef struct {
    T magic, used, names, count, par;
    T hash[HASH], offset[SYMBOLS], length[SYMBOLS];
    Byte name[NAMES];
    Eq eq[SLOTS];
    T pool[];
} Image;
typedef struct {
    const T *p;
    T n, mark, params, one;
    bool literal;
    const Byte *src;
    size_t pos, end, next;
    int eol, state;
} Frame;
typedef struct {
    T key;
    Eq old;
} Save;
typedef struct {
    jmp_buf quit;
    int error;
    Image *im;
    T capacity, top, at, nt, nb, depth, ns, ncond, na, rec, restricted, custom;
    T rescanned, after, delayed[DEPTH];
    uint64_t steps, limit;
    bool simd, dump, rebuild;
    Byte letters[16];
    const Byte *files;
    size_t files_len, out_len, out_max;
    Byte *out;
    Frame stack[DEPTH];
    Save save[TEMP];
    T group[DEPTH], arg[TEMP], tmp[TEMP];
    Byte cond[DEPTH], buf[TEMP], rescan[TEMP];
} VM;

[[noreturn]] static void fail(VM *v, int err) {
    v->error = err;
    longjmp(v->quit, 1);
}

static inline void enter(VM *v) {
    if (++v->rec > 96) fail(v, DEPTH_ERROR);
}

static inline void charge(VM *v, T n) {
    if (n > v->limit - v->steps) fail(v, LIMIT);
    v->steps += n;
}

static inline Eq meaning(VM *v, T t) {
    return t >= CS ? v->im->eq[t - CS] : (Eq){.op = Character, .val = (int)t};
}

static inline int cat(T t) {
    return t >> 8;
}

static inline T ch(int k, Byte b) {
    return (T)k * 256 + b;
}

static inline T other(Byte b) {
    return b == ' ' ? SP : ch(12, b);
}

static inline bool letter(Byte b) {
    return (unsigned)((b | 32) - 'a') < 26;
}

static inline void tmp(VM *v, T t) {
    if (v->nt == TEMP) fail(v, CAPACITY);
    v->tmp[v->nt++] = t;
}

static inline void put(VM *v, Byte b) {
    if (v->nb == TEMP) fail(v, CAPACITY);
    v->buf[v->nb++] = b;
}

static void bytes(VM *v, const void *p, size_t n) {
    if (n > TEMP - v->nb) fail(v, CAPACITY);
    memcpy(v->buf + v->nb, p, n);
    v->nb += n;
}

static void text(VM *v, const char *s) {
    bytes(v, s, strlen(s));
}

static void emit(VM *v, const Byte *p, size_t n) {
    if (n > v->out_max - v->out_len) fail(v, CAPACITY);
    if (n) memcpy(v->out + v->out_len, p, n);
    v->out_len += n;
}

static T intern(VM *v, const Byte *p, T n, bool create) {
    Image *m = v->im;
    T h = 2166136261u;
    for (T i = 0; i < n; i++)
        h = (h ^ p[i]) * 16777619u;
    for (T i = 0; i < HASH; i++, h++) {
        T *slot = m->hash + (h & (HASH - 1)), id = *slot;
        if (!id) {
            if (!create) return 0;
            if (m->count >= SYMBOLS || n > NAMES - m->names) fail(v, CAPACITY);
            *slot = id = m->count++;
            m->offset[id] = m->names;
            m->length[id] = n;
            memcpy(m->name + m->names, p, n);
            m->names += n;
            return CS + id;
        }
        if (m->length[id] == n && !memcmp(m->name + m->offset[id], p, n)) return CS + id;
    }
    fail(v, FORMAT);
}

static void init(VM *v) {
    Image *m = v->im;
    m->magic = MAGIC;
    m->count = 256;
    m->used = 1;
    m->pool[0] = 0;
    for (int i = 0; i < 256; i++)
        m->eq[CAT + i].val = letter(i) ? 11 : 12;
    const char *s = "\\{}$&\r#^_\0 \t~%\177";
    const Byte codes[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 13, 14, 15};
    for (size_t i = 0; i < sizeof codes; i++)
        m->eq[CAT + (Byte)s[i]].val = codes[i];
    m->eq[EOL].val = 13;
    m->eq[ESC].val = 92;
    for (size_t i = 0; i < sizeof prim / sizeof *prim; i++) {
        T t = intern(v, (const Byte *)prim[i].name, strlen(prim[i].name), true);
        m->eq[t - CS] = (Eq){.op = prim[i].op, .val = prim[i].val};
        if (prim[i].op == Par) m->par = t;
    }
}

static void save(VM *v, T key, Eq old) {
    if (v->ns == TEMP) fail(v, CAPACITY);
    v->save[v->ns++] = (Save){key, old};
}

static void set(VM *v, T key, Eq x, bool global) {
    Eq *e = &v->im->eq[key];
    T level = global ? 0 : v->depth;
    if (level && e->level != level) save(v, key, *e);
    x.level = level;
    *e = x;
    if (key >= CAT && key < EOL) {
        v->rebuild = true;
        if ((x.val == 11) != letter(key - CAT)) v->custom = 1;
    }
}

static inline Frame *frame(VM *v) {
    if (v->top == DEPTH) fail(v, DEPTH_ERROR);
    Frame *f = &v->stack[v->top++];
    *f = (Frame){.mark = v->at};
    return f;
}

static inline void back(VM *v, T t) {
    if (!t) return;
    Frame *f = frame(v);
    f->one = t;
    f->p = &f->one;
    f->n = 1;
}

static inline void pop(VM *v) {
    v->at = v->stack[--v->top].mark;
}

static inline void trim(VM *v) {
    while (v->top && !v->stack[v->top - 1].src && !v->stack[v->top - 1].n)
        pop(v);
}

static void source(VM *v, const Byte *p, size_t n) {
    if (!n) return;
    Frame *f = frame(v);
    f->src = p;
    f->next = n;
    f->end = 0;
    f->pos = 1;
}

static int hex(Byte b) {
    return b >= '0' && b <= '9' ? b - '0' : b >= 'a' && b <= 'f' ? b - 'a' + 10 : -1;
}

static Byte getbyte(VM *v, Frame *f) {
    Byte b = f->src[f->pos++];
    while (v->im->eq[CAT + b].val == 7 && f->end - f->pos >= 2 && f->src[f->pos] == b &&
           f->src[f->pos + 1] < 128) {
        f->pos++;
        b = f->src[f->pos++];
        int a = hex(b), d = f->pos < f->end ? hex(f->src[f->pos]) : -1;
        if (a >= 0 && d >= 0) {
            b = a * 16 + d;
            f->pos++;
        } else
            b ^= 64;
    }
    return b;
}
#if defined(__x86_64__)
// A low nibble selects the set of high nibbles whose ASCII bytes are letters.
static AVX2 size_t dynamic_letters(VM *v, const Byte *p, size_t n) {
    if (v->rebuild) {
        memset(v->letters, 0, sizeof v->letters);
        for (unsigned i = 0; i < 128; i++)
            if (v->im->eq[CAT + i].val == 11) v->letters[i & 15] |= 1u << (i >> 4);
        v->rebuild = false;
    }
    __m256i columns = _mm256_broadcastsi128_si256(_mm_loadu_si128((const __m128i_u *)v->letters));
    __m256i rows =
        _mm256_broadcastsi128_si256(_mm_setr_epi8(1, 2, 4, 8, 16, 32, 64, -128, 0, 0, 0, 0, 0, 0, 0, 0));
    size_t i = 0;
    for (; n - i >= 32; i += 32) {
        __m256i a = load32(p + i);
        __m256i hi = _mm256_and_si256(_mm256_srli_epi16(a, 4), _mm256_set1_epi8(15));
        __m256i hit = _mm256_and_si256(_mm256_shuffle_epi8(columns, a), _mm256_shuffle_epi8(rows, hi));
        unsigned stop = _mm256_movemask_epi8(_mm256_cmpeq_epi8(hit, _mm256_setzero_si256()));
        if (stop) return i + first_bit(stop);
    }
    return i;
}
#endif
static T lex(VM *v, Frame *f) {
    Image *m = v->im;
    for (;;) {
        if (f->pos > f->end) {
            if (f->end == f->next) return 0;
            size_t start = f->pos - 1;
            if (start == f->next) return 0;
            size_t n = f->next - start, i = 0;
            if (v->simd && n >= 32)
                i = latech_accel_line(f->src + start, n);
            else
                while (i < n && f->src[start + i] != 10 && f->src[start + i] != 13)
                    i++;
            f->pos = start;
            f->end = start + i;
            f->state = 0;
            f->eol = m->eq[EOL].val;
            while (f->end > start && f->src[f->end - 1] == ' ')
                f->end--;
        }
        Byte b;
        if (f->pos == f->end) {
            size_t next = f->end;
            while (next < f->next && f->src[next] == ' ')
                next++;
            if (next < f->next) {
                if (f->src[next++] == 13 && next < f->next && f->src[next] == 10) next++;
            }
            f->pos = next + 1;
            if ((unsigned)f->eol > 255) continue;
            b = f->eol;
        } else
            b = getbyte(v, f);
        int k = m->eq[CAT + b].val;
        switch (k) {
        case 14:
        case 5: {
            if (f->pos <= f->end) {
                f->pos = f->end;
                f->eol = -1;
            }
            int state = f->state;
            f->state = 0;
            if (k == 14 || state == 1) continue;
            return state ? SP : m->par;
        }
        case 9:
            continue;
        case 10:
            if (f->state != 2) continue;
            f->state = 1;
            return SP;
        case 15:
            fail(v, BAD);
        case 13:
            f->state = 2;
            return CS + b;
        case 0: {
            T mark = v->nb;
            if (f->pos < f->end) {
                b = getbyte(v, f);
                put(v, b);
                k = m->eq[CAT + b].val;
                f->state = k == 11 || k == 10 ? 1 : 2;
                if (k == 11) {
#if defined(__x86_64__)
                    if (v->simd && f->end - f->pos >= 32) {
                        size_t n = v->custom ? dynamic_letters(v, f->src + f->pos, f->end - f->pos)
                                             : latech_accel_letters(f->src + f->pos, f->end - f->pos);
                        bytes(v, f->src + f->pos, n);
                        f->pos += n;
                    }
#endif
                    while (f->pos < f->end) {
                        size_t old = f->pos;
                        b = getbyte(v, f);
                        if (m->eq[CAT + b].val != 11) {
                            f->pos = old;
                            break;
                        }
                        put(v, b);
                    }
                }
            }
            T t = intern(v, v->buf + mark, v->nb - mark, true);
            v->nb = mark;
            return t;
        }
        default:
            f->state = 2;
            return ch(k, b);
        }
    }
}

static inline T raw(VM *v) {
    for (;;) {
        if (!v->top) return 0;
        Frame *f = &v->stack[v->top - 1];
        T t;
        if (f->n) {
            t = *f->p++;
            f->n--;
            if (t > ARG && t <= ARG + 9) {
                if (t - ARG > f->params || v->at < f->mark + 10) fail(v, FORMAT);
                T *index = v->arg + f->mark;
                T a = index[t - ARG - 1], b = index[t - ARG];
                if (a > b || b > v->at) fail(v, FORMAT);
                if (a < b) {
                    Frame *g = frame(v);
                    g->p = v->arg + a;
                    g->n = b - a;
                }
                continue;
            }
            if (f->literal) t |= LITERAL;
        } else if (f->src)
            t = lex(v, f);
        else {
            pop(v);
            continue;
        }
        if (!t) {
            pop(v);
            continue;
        }
        charge(v, 1);
        if (v->restricted && t >= CS && !(t & LITERAL) && (meaning(v, t).flags & OUTER)) fail(v, BAD);
        return t;
    }
}

static T need(VM *v) {
    T t = raw(v);
    if (!t) fail(v, BAD);
    return t & ~LITERAL;
}

static T nonspace(VM *v) {
    T t;
    do
        t = need(v);
    while (t == SP);
    return t;
}

static T target(VM *v) {
    T t = nonspace(v);
    if (t < CS) fail(v, BAD);
    return t - CS;
}

static inline T *allocate(VM *v, T n) {
    if (n > TEMP - v->at) fail(v, CAPACITY);
    T *p = v->arg + v->at;
    v->at += n;
    return p;
}

static void inject(VM *v, T mark) {
    T n = v->nb - mark;
    v->nb = mark;
    if (!n) return;
    trim(v);
    Frame *f = frame(v);
    T *p = allocate(v, n);
    f->p = p;
    f->n = n;
    for (T i = 0; i < n; i++)
        p[i] = other(v->buf[mark + i]);
}

static T store(VM *v, T mark, T prefix) {
    Image *m = v->im;
    T n = v->nt - mark, id = m->used;
    if (n + 2 > v->capacity - id) fail(v, CAPACITY);
    m->pool[id] = n;
    m->pool[id + 1] = prefix;
    memcpy(m->pool + id + 2, v->tmp + mark, n * sizeof(T));
    m->used += n + 2;
    v->nt = mark;
    return id;
}

static void list(VM *v, T id, bool literal) {
    if (!id) return;
    Frame *f = frame(v);
    f->n = v->im->pool[id];
    f->p = v->im->pool + id + 2;
    f->literal = literal;
}
#if defined(__x86_64__)
// Stop before a parameter substitution, any control sequence or either brace category.
static AVX2 T plain_run(const T *p, T n, T delim) {
    T i = 0;
    for (; i + 8 <= n; i += 8) {
        __m256i a = load32(p + i), k = _mm256_srli_epi32(a, 8);
        __m256i b = _mm256_or_si256(_mm256_cmpeq_epi32(k, _mm256_set1_epi32(1)),
                                    _mm256_cmpeq_epi32(k, _mm256_set1_epi32(2)));
        __m256i stop = _mm256_or_si256(_mm256_cmpgt_epi32(k, _mm256_set1_epi32(15)),
                                       _mm256_or_si256(_mm256_cmpeq_epi32(k, _mm256_set1_epi32(6)),
                                                       _mm256_cmpeq_epi32(a, _mm256_set1_epi32(delim))));
        unsigned mask = _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_or_si256(b, stop)));
        if (mask) return i + first_bit(mask);
    }
    return i;
}
#endif
static void copy_plain_run(VM *v, T delim) {
#if defined(__x86_64__)
    if (!v->top || !v->simd) return;
    Frame *f = v->stack + v->top - 1;
    if (f->n < 8 || f->literal) return;
    T n = plain_run(f->p, f->n, delim);
    if (n > TEMP - v->nt) fail(v, CAPACITY);
    charge(v, n);
    memcpy(v->tmp + v->nt, f->p, n * sizeof(T));
    v->nt += n;
    f->p += n;
    f->n -= n;
#else
    (void)v;
    (void)delim;
#endif
}

static T balanced(VM *v, bool long_ok) {
    T depth = 1;
    for (;;) {
        copy_plain_run(v, 0);
        T t = need(v);
        if (!long_ok && t == v->im->par) fail(v, BAD);
        if (cat(t) == 1) depth++;
        if (cat(t) == 2 && !--depth) return t;
        tmp(v, t);
    }
}

static void argument(VM *v, const T *d, T n, bool long_ok) {
    if (!n) {
        T t = nonspace(v);
        if (cat(t) == 1)
            balanced(v, long_ok);
        else if (cat(t) == 2 || (!long_ok && t == v->im->par))
            fail(v, BAD);
        else
            tmp(v, t);
        return;
    }
    T start = v->nt, first_end = 0, first_par = 0;
    for (;;) {
        if (n == 1) copy_plain_run(v, *d);
        T t = need(v);
        if (cat(t) == 2) fail(v, BAD);
        tmp(v, t);
        // A non-long macro may use \par in its delimiter but never in the captured argument.
        if (!long_ok && !first_par && t == v->im->par) first_par = v->nt;
        if (first_par && v->nt - first_par >= n) fail(v, BAD);
        if (t == d[n - 1] && v->nt - start >= n && !memcmp(v->tmp + v->nt - n, d, n * sizeof(T))) {
            v->nt -= n;
            break;
        }
        if (cat(t) == 1) {
            bool first = v->nt == start + 1;
            T close = balanced(v, long_ok);
            // Keep the original close token, including nonstandard catcode-2 bytes.
            tmp(v, close);
            if (first) first_end = v->nt;
        }
    }
    if (v->nt == first_end && first_end > start) {
        v->nt -= 2;
        memmove(v->tmp + start, v->tmp + start + 1, (v->nt - start) * sizeof(T));
    }
}
// Scan into tmp before retiring exhausted callers. A caller may own the very
// arguments we are reading. The borrowed replacement text always lives in pool.
static inline void macro(VM *v, Eq e) {
    const T *p = v->im->pool + e.val;
    T len = p[0], prefix = p[1];
    p += 2;
    if (!prefix) {
        if (!len) return;
        trim(v);
        Frame *f = frame(v);
        f->p = p;
        f->n = len;
        return;
    }
    T mark = v->nt, index[10] = {0}, args = 0;
    v->restricted++;
    if (prefix == 1 && *p == ARG + 1) {
        argument(v, NULL, 0, e.flags & LONG);
        index[++args] = v->nt - mark;
    } else {
        T i = 0;
        while (i < prefix && (p[i] < ARG + 1 || p[i] > ARG + 9)) {
            if (need(v) != p[i++]) fail(v, BAD);
        }
        while (i < prefix) {
            if (args == 9 || p[i] != ARG + args + 1) fail(v, FORMAT);
            T a = ++i;
            while (i < prefix && (p[i] <= ARG || p[i] > ARG + 9))
                i++;
            argument(v, p + a, i - a, e.flags & LONG);
            index[++args] = v->nt - mark;
        }
    }
    v->restricted--;
    trim(v);
    Frame *f = frame(v);
    f->p = p + prefix;
    f->n = len - prefix;
    f->params = args;
    T *idx = allocate(v, 10), base = v->at;
    for (T i = 0; i <= args; i++)
        idx[i] = base + index[i];
    memcpy(allocate(v, v->nt - mark), v->tmp + mark, (v->nt - mark) * sizeof(T));
    v->nt = mark;
}

enum { NORMAL, FULL };
static T next(VM *v, int mode);
static T expanded(VM *v) {
    T t = next(v, NORMAL);
    if (!t) fail(v, BAD);
    return t & ~LITERAL;
}

static T skip(VM *v) {
    T t;
    do
        t = expanded(v);
    while (t == SP);
    return t;
}

static void equals(VM *v) {
    T t = skip(v);
    if (t != other('=')) back(v, t);
}

static bool keyword(VM *v, const char *s) {
    T seen[8], n = 0, t = skip(v);
    for (;;) {
        if (t >= CS || ((t & 255) | 32) != (Byte)*s) {
            back(v, t);
            while (n)
                back(v, seen[--n]);
            return false;
        }
        if (!*++s) return true;
        seen[n++] = t;
        t = expanded(v);
    }
}

static int32_t checked(VM *v, int64_t x) {
    if (x > INT_MAX || x < -INT_MAX) fail(v, ARITH);
    return x;
}
// The speculative cursor commits only after a complete, expansion-free operand.
// Any command that could expand while TeX looks for another digit falls back.
typedef struct {
    const T *p;
    T n;
} Cursor;
static inline T peek(Cursor c) {
    return c.n ? *c.p : 0;
}

static inline void step(Cursor *c) {
    c->p++;
    c->n--;
}

static inline void spaces(Cursor *c) {
    while (peek(*c) == SP)
        step(c);
}

static inline bool literal(VM *v, Cursor *c, int32_t *value) {
    T n = 0;
    if (peek(*c) - other('0') > 9) return false;
    do {
        if (n > 214748363) return false;
        n = n * 10 + peek(*c) - other('0');
        step(c);
    } while (peek(*c) - other('0') <= 9);
    T t = peek(*c);
    if (!t) return false;
    if (t >= ARG) {
        if (t < CS || t >= CS + SYMBOLS) return false;
        int op = meaning(v, t).op;
        if (op >= Macro && op != Endcsname && op != Numexpr) return false;
    }
    if (t == SP) step(c);
    *value = n;
    return true;
}

static inline T counter(VM *v, Cursor *c) {
    T t = peek(*c);
    if (t < CS || t >= CS + SYMBOLS) return 0;
    Eq e = meaning(v, t);
    step(c);
    if (e.op == Alias && e.val >= COUNTS && e.val < DIMENS) return e.val;
    if (e.op != Register || e.val != COUNTS) return 0;
    int32_t k;
    spaces(c);
    if (!literal(v, c, &k) || k >= 32768) return 0;
    return COUNTS + k;
}

static inline bool operand(VM *v, Cursor *c, int32_t *value) {
    spaces(c);
    int sign = 1;
    if (peek(*c) == other('-')) {
        sign = -1;
        step(c);
    }
    if (peek(*c) - other('0') <= 9) {
        if (!literal(v, c, value)) return false;
    } else {
        T k = counter(v, c);
        if (!k) return false;
        *value = v->im->eq[k].val;
    }
    *value *= sign;
    return true;
}

static inline void commit(VM *v, Frame *f, Cursor c) {
    charge(v, f->n - c.n);
    f->n = c.n;
    f->p = c.p;
}

static inline bool fast_math(VM *v, int op) {
    if (!v->top || v->after || v->restricted) return false;
    Frame *f = &v->stack[v->top - 1];
    Cursor c = {f->p, f->n};
    spaces(&c);
    T k = counter(v, &c);
    if (!k) return false;
    spaces(&c);
    if (c.n >= 2 && c.p[0] == ch(11, 'b') && c.p[1] == ch(11, 'y')) {
        step(&c);
        step(&c);
    }
    int32_t b;
    if (!operand(v, &c, &b)) return false;
    int64_t a = v->im->eq[k].val;
    if (!op)
        a += b;
    else if (op == 1)
        a *= b;
    else {
        if (!b) fail(v, ARITH);
        a /= b;
    }
    commit(v, f, c);
    set(v, k, (Eq){.val = checked(v, a)}, false);
    return true;
}

static inline bool fast_true(VM *v) {
    if (!v->top || v->restricted || v->ncond >= DEPTH) return false;
    Frame *f = &v->stack[v->top - 1];
    Cursor c = {f->p, f->n};
    int32_t a, b;
    if (!operand(v, &c, &a)) return false;
    spaces(&c);
    T rel = peek(c);
    if (!rel) return false;
    step(&c);
    if (!operand(v, &c, &b)) return false;
    if (!(rel == other('<') ? a < b : rel == other('>') ? a > b : rel == other('=') && a == b)) return false;
    commit(v, f, c);
    v->cond[v->ncond++] = Ifnum;
    return true;
}

static int32_t number(VM *v);
static int32_t expr(VM *v, int precedence);
static T reg(VM *v, Eq e) {
    if (e.op == Alias) return e.val;
    if (e.op != Register) fail(v, BAD);
    int i = number(v);
    if ((unsigned)i >= (e.val == CAT ? 256u : 32768u)) fail(v, BAD);
    return e.val + i;
}

static int signs(VM *v, T *t) {
    int sign = 1;
    while ((*t = skip(v)) == other('-') || *t == other('+'))
        if (*t == other('-')) sign = -sign;
    return sign;
}

static int64_t digits(VM *v, T t, int base, bool dim) {
    int64_t n = 0;
    bool any = false;
    for (;;) {
        int d = t >= CS ? -1
                        : (t >= other('0') && t <= other('9')
                               ? (int)(t - other('0'))
                               : ((t & 255) >= 'A' && (t & 255) <= 'F' ? (int)(t & 255) - 55 : -1));
        if (d < 0 || d >= base) break;
        any = true;
        n = checked(v, n * base + d);
        t = next(v, NORMAL) & ~LITERAL;
    }
    if (t != SP) back(v, t);
    if (!any && !(dim && (t == other('.') || t == other(',')))) fail(v, BAD);
    return n;
}

static int32_t number(VM *v) {
    if (v->top) {
        Frame *f = &v->stack[v->top - 1];
        Cursor c = {f->p, f->n};
        int32_t value;
        if (operand(v, &c, &value)) {
            commit(v, f, c);
            return value;
        }
    }
    enter(v);
    T t;
    int sign = signs(v, &t);
    int64_t n;
    Eq e = meaning(v, t);
    if (e.op == Register || e.op == Alias) {
        T slot = reg(v, e);
        if (slot >= TOKENS) fail(v, BAD);
        n = v->im->eq[slot].val;
    } else if (e.op == Numexpr)
        n = expr(v, 0);
    else if (t == other(96)) {
        t = need(v);
        if (t < CS + 256)
            n = t & 255;
        else {
            if (v->im->length[t - CS] != 1) fail(v, BAD);
            n = v->im->name[v->im->offset[t - CS]];
        }
        t = next(v, NORMAL) & ~LITERAL;
        if (t != SP) back(v, t);
    } else if (t == other(39) || t == other(34))
        n = digits(v, expanded(v), t == other(39) ? 8 : 16, false);
    else
        n = digits(v, t, 10, false);
    v->rec--;
    return checked(v, n * sign);
}

static int32_t expr(VM *v, int precedence) {
    enter(v);
    T t;
    int64_t n;
    if (v->top) {
        Frame *f = &v->stack[v->top - 1];
        Cursor c = {f->p, f->n};
        int32_t a;
        if (operand(v, &c, &a)) {
            commit(v, f, c);
            n = a;
            goto operators;
        }
    }
    t = skip(v);
    int sign = 1;
    while (t == other('-') || t == other('+')) {
        if (t == other('-')) sign = -sign;
        t = skip(v);
    }
    if (t == other('(')) {
        n = expr(v, 0);
        if (skip(v) != other(')')) fail(v, BAD);
    } else {
        back(v, t);
        n = number(v);
    }
    n *= sign;
operators:
    for (;;) {
        if (v->top && v->stack[v->top - 1].n) {
            Frame *f = &v->stack[v->top - 1];
            t = *f->p;
            if (t < ARG || (t >= CS && t < CS + SYMBOLS && meaning(v, t).op == Relax)) {
                int p = t == other('*') || t == other('/') ? 2 : t == other('+') || t == other('-') ? 1 : 0;
                if (t != SP && p <= precedence && (precedence || meaning(v, t).op != Relax)) break;
            }
        }
        t = next(v, NORMAL) & ~LITERAL;
        if (t == SP) continue;
        int p = t == other('*') || t == other('/') ? 2 : t == other('+') || t == other('-') ? 1 : 0;
        if (p <= precedence) {
            if (precedence || meaning(v, t).op != Relax) back(v, t);
            break;
        }
        int64_t b = expr(v, p);
        if (t == other('+'))
            n += b;
        else if (t == other('-'))
            n -= b;
        else if (t == other('*'))
            n *= b;
        else {
            if (!b) fail(v, ARITH);
            int sign = (n < 0) ^ (b < 0) ? -1 : 1;
            if (b < 0) b = -b;
            n = sign * (((n < 0 ? -n : n) + b / 2) / b);
        }
        checked(v, n);
    }
    v->rec--;
    return n;
}

static int32_t dimension(VM *v) {
    T t;
    int sign = signs(v, &t);
    Eq e = meaning(v, t);
    int64_t n;
    if (e.op == Register || e.op == Alias) {
        T k = reg(v, e);
        if (k >= TOKENS) fail(v, BAD);
        n = v->im->eq[k].val;
        if (k >= DIMENS) return checked(v, sign * n);
    } else
        n = digits(v, t, 10, true);
    int64_t frac = 0, scale = 1;
    t = skip(v);
    if (t == other('.') || t == other(',')) {
        while ((t = expanded(v)) >= other('0') && t <= other('9')) {
            if (scale < 1000000000) {
                frac = 10 * frac + t - other('0');
                scale *= 10;
            }
        }
    }
    back(v, t);
    int64_t x = n * 65536 + (frac * 65536 + scale / 2) / scale;
    if (keyword(v, "sp"))
        x = n;
    else if (keyword(v, "pt")) {
    } else if (keyword(v, "in"))
        x = x * 7227 / 100;
    else if (keyword(v, "cm"))
        x = x * 7227 / 254;
    else if (keyword(v, "mm"))
        x = x * 7227 / 2540;
    else if (keyword(v, "bp"))
        x = x * 7227 / 7200;
    else if (keyword(v, "pc"))
        x *= 12;
    else
        fail(v, UNSUPPORTED);
    t = next(v, NORMAL) & ~LITERAL;
    if (t != SP) back(v, t);
    if (x <= -1073741824 || x >= 1073741824) fail(v, ARITH);
    return sign * x;
}

static void decimal(VM *v, int64_t n) {
    if (n < 0) {
        put(v, '-');
        n = -n;
    }
    Byte digits[20];
    T i = 0;
    do {
        digits[i++] = '0' + n % 10;
        n /= 10;
    } while (n);
    while (i)
        put(v, digits[--i]);
}

static void points(VM *v, int64_t n) {
    if (n < 0) {
        put(v, '-');
        n = -n;
    }
    decimal(v, n / 65536);
    put(v, '.');
    int s = 10 * (n % 65536) + 5, delta = 10;
    do {
        if (delta > 65536) s += 32768 - 50000;
        put(v, '0' + s / 65536);
        s = 10 * (s % 65536);
        delta *= 10;
    } while (s > delta);
    text(v, "pt");
}

static void escape(VM *v) {
    int b = v->im->eq[ESC].val;
    if ((unsigned)b < 256) put(v, b);
}

static void spell(VM *v, T t, bool separate, bool double_hash) {
    if (t < CS) {
        if (t > ARG) {
            put(v, '#');
            put(v, '0' + t - ARG);
            return;
        }
        if (double_hash && cat(t) == 6) put(v, t);
        put(v, t);
        return;
    }
    T id = t - CS;
    if (id < 256) {
        put(v, id);
        return;
    }
    Image *m = v->im;
    T n = m->length[id];
    Byte *p = m->name + m->offset[id];
    escape(v);
    if (!n) {
        text(v, "csname");
        escape(v);
        text(v, "endcsname");
    } else
        bytes(v, p, n);
    if (separate && (n != 1 || m->eq[CAT + *p].val == 11)) put(v, ' ');
}

static void describe(VM *v, Eq e) {
    if (e.op == Undefined) {
        text(v, "undefined");
        return;
    }
    if (e.op == Character) {
        static const char *names[] = {"escape character ",
                                      "begin-group character ",
                                      "end-group character ",
                                      "math shift character ",
                                      "alignment tab character ",
                                      "end of line character ",
                                      "macro parameter character ",
                                      "superscript character ",
                                      "subscript character ",
                                      "ignored character ",
                                      "blank space ",
                                      "the letter ",
                                      "the character ",
                                      "active character ",
                                      "comment character ",
                                      "invalid character "};
        text(v, names[cat(e.val)]);
        put(v, e.val);
        return;
    }
    if (e.op == Macro) {
        if (e.flags & PROTECTED) {
            escape(v);
            text(v, "protected");
        }
        if (e.flags & LONG) {
            escape(v);
            text(v, "long");
        }
        if (e.flags & OUTER) {
            escape(v);
            text(v, "outer");
        }
        if (e.flags) put(v, ' ');
        text(v, "macro:");
        T *p = v->im->pool + e.val;
        for (T i = 0; i <= p[0]; i++) {
            if (i == p[1]) text(v, "->");
            if (i < p[0]) spell(v, p[i + 2], true, true);
        }
        return;
    }
    escape(v);
    if (e.op == Alias && e.val >= COUNTS) {
        int base = e.val >= TOKENS ? TOKENS : e.val >= DIMENS ? DIMENS : COUNTS;
        text(v, base == COUNTS ? "count" : base == DIMENS ? "dimen" : "toks");
        decimal(v, e.val - base);
        return;
    }
    for (T i = 0; i < sizeof prim / sizeof *prim; i++)
        if (e.op == prim[i].op && e.val == prim[i].val) {
            text(v, prim[i].name);
            return;
        }
    fail(v, FORMAT);
}

static bool render_count(VM *v) {
    if (!v->top) return false;
    Frame *f = &v->stack[v->top - 1];
    Cursor c = {f->p, f->n};
    T t = peek(c);
    if (f->literal || t < CS || t >= CS + SYMBOLS || meaning(v, t).op != The) return false;
    step(&c);
    spaces(&c);
    T k = counter(v, &c);
    if (!k) return false;
    commit(v, f, c);
    decimal(v, v->im->eq[k].val);
    return true;
}

static T csname(VM *v, bool create) {
    T mark = v->nb;
    for (;;) {
        if (v->top) {
            Frame *f = &v->stack[v->top - 1];
            while (f->n && *f->p < ARG) {
                charge(v, 1);
                put(v, *f->p++);
                f->n--;
            }
        }
        if (render_count(v)) continue;
        T t = expanded(v);
        if (t >= CS) {
            if (meaning(v, t).op != Endcsname) fail(v, BAD);
            break;
        }
        put(v, t);
    }
    T t = intern(v, v->buf + mark, v->nb - mark, create);
    v->nb = mark;
    if (create && meaning(v, t).op == Undefined) set(v, t - CS, (Eq){.op = Relax}, false);
    return t;
}

static bool same(VM *v, Eq a, Eq b) {
    if (a.op != b.op || a.flags != b.flags) return false;
    if (a.val == b.val) return true;
    if (a.op != Macro) return false;
    T *x = v->im->pool + a.val, *y = v->im->pool + b.val;
    return *x == *y && !memcmp(x, y, (*x + 2) * sizeof(T));
}

static int skip_branch(VM *v) {
    v->restricted++;
    T depth = 0;
    for (;;) {
        T t = need(v);
        int op = meaning(v, t).op;
        if (op >= If && op <= Ifcsname)
            depth++;
        else if (op == Fi && depth)
            depth--;
        else if (!depth && (op == Else || op == Or || op == Fi)) {
            v->restricted--;
            return op;
        }
    }
}

static void branch(VM *v, int op, bool invert) {
    if (op >= Else) {
        if (!v->ncond || (v->cond[v->ncond - 1] == Else && op != Fi)) fail(v, BAD);
        if (op == Or && v->cond[v->ncond - 1] != Ifcase) fail(v, BAD);
        while (op != Fi)
            op = skip_branch(v);
        v->ncond--;
        return;
    }
    if (v->ncond >= DEPTH) fail(v, DEPTH_ERROR);
    T pending = v->ncond++;
    v->cond[pending] = 0;
    bool ok = false;
    int32_t index = 0;
    switch (op) {
    case If:
    case Ifcat: {
        T a = expanded(v), b = expanded(v);
        Eq x = meaning(v, a), y = meaning(v, b);
        int c = x.op == Character ? x.val : CS, d = y.op == Character ? y.val : CS;
        ok = op == If ? (c == CS || d == CS ? c == d : (c & 255) == (d & 255)) : cat(c) == cat(d);
        break;
    }
    case Ifx: {
        Eq a = meaning(v, need(v));
        ok = same(v, a, meaning(v, need(v)));
        break;
    }
    case Ifnum:
    case Ifdim: {
        int32_t a = op == Ifnum ? number(v) : dimension(v);
        T rel = skip(v);
        int32_t b = op == Ifnum ? number(v) : dimension(v);
        if (rel == other('<'))
            ok = a < b;
        else if (rel == other('>'))
            ok = a > b;
        else if (rel == other('='))
            ok = a == b;
        else
            fail(v, BAD);
        break;
    }
    case Iftrue:
        ok = true;
        break;
    case Iffalse:
        break;
    case Ifodd:
        ok = number(v) & 1;
        break;
    case Ifdefined:
        ok = meaning(v, need(v)).op != Undefined;
        break;
    case Ifcsname: {
        T t = csname(v, false);
        ok = t && meaning(v, t).op != Undefined;
        break;
    }
    case Ifcase:
        if (invert) fail(v, BAD);
        index = number(v);
        ok = !index;
        break;
    default:
        fail(v, BAD);
    }
    if (v->ncond != pending + 1) fail(v, BAD);
    v->ncond--;
    if (ok != invert) {
        v->cond[v->ncond++] = op;
        return;
    }
    for (;;) {
        int end = skip_branch(v);
        if (end == Fi) return;
        if (end == Else) {
            v->cond[v->ncond++] = Else;
            return;
        }
        if (op != Ifcase) fail(v, BAD);
        if (index > 0 && !--index) {
            v->cond[v->ncond++] = op;
            return;
        }
    }
}

static void input(VM *v) {
    T mark = v->nb, t = skip(v);
    bool braced = cat(t) == 1;
    if (braced) t = expanded(v);
    while (t && (braced ? cat(t) != 2 : t != SP && t < CS)) {
        if (t >= CS) fail(v, BAD);
        put(v, t);
        t = next(v, NORMAL) & ~LITERAL;
    }
    if (braced && !t) fail(v, BAD);
    if (!braced && t != SP) back(v, t);
    T n = v->nb - mark;
    v->nb = mark;
    size_t i = 0;
    while (i < v->files_len) {
        const Byte *p = v->files + i;
        const Byte *z = memchr(p, 0, v->files_len - i);
        if (!z) fail(v, FILE_ERROR);
        size_t len = z - p;
        i += len + 1;
        const Byte *end = memchr(z + 1, 0, v->files_len - i);
        if (!end) fail(v, FILE_ERROR);
        if ((len == n || (len == n + 4 && !memcmp(p + n, ".tex", 4))) && !memcmp(v->buf + mark, p, n)) {
            source(v, z + 1, end - z - 1);
            return;
        }
        i = end - v->files + 1;
    }
    fail(v, FILE_ERROR);
}

static void group_start(VM *v) {
    if (cat(skip(v)) != 1) fail(v, BAD);
}

static void convert(VM *v, Eq e, int mode) {
    T mark = v->nb;
    switch (e.op) {
    case String:
        spell(v, need(v), false, false);
        break;
    case Meaning:
        describe(v, meaning(v, need(v)));
        break;
    case Number:
        decimal(v, number(v));
        break;
    case Roman: {
        static const int val[] = {1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1};
        static const char *sym[] = {"m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i"};
        int n = number(v);
        for (T i = 0; i < 13; i++)
            while (n >= val[i]) {
                text(v, sym[i]);
                n -= val[i];
            }
        break;
    }
    case The: {
        Eq a = meaning(v, skip(v));
        if (a.op == Numexpr) {
            decimal(v, expr(v, 0));
            break;
        }
        T k = reg(v, a);
        int value = v->im->eq[k].val;
        if (k >= TOKENS) {
            list(v, value, mode == FULL);
            return;
        }
        if (k >= DIMENS)
            points(v, value);
        else
            decimal(v, value);
        break;
    }
    case Detokenize:
    case Unexpanded: {
        T start = v->nt;
        group_start(v);
        v->restricted++;
        balanced(v, true);
        v->restricted--;
        if (e.op == Unexpanded) {
            Frame *f = frame(v);
            f->literal = mode == FULL;
            T *p = allocate(v, v->nt - start);
            f->p = p;
            f->n = v->nt - start;
            memcpy(p, v->tmp + start, f->n * sizeof(T));
            v->nt = start;
            return;
        }
        for (T i = start; i < v->nt; i++)
            spell(v, v->tmp[i], true, true);
        v->nt = start;
        break;
    }
    default:
        fail(v, BAD);
    }
    inject(v, mark);
}

static inline bool expandable(Eq e, int mode) {
    return e.op >= Macro && e.op != Endcsname && e.op != Numexpr && !(mode == FULL && (e.flags & PROTECTED));
}

static void expand(VM *v, Eq e, int mode) {
    enter(v);
    T base = v->na;
    while (e.op == Expandafter) {
        if (!v->restricted && v->top) {
            Frame *f = &v->stack[v->top - 1];
            while (f->n >= 2 && v->na < DEPTH && f->p[0] >= CS && f->p[0] < CS + SYMBOLS && f->p[1] >= CS &&
                   f->p[1] < CS + SYMBOLS && meaning(v, f->p[1]).op == Expandafter) {
                charge(v, 2);
                v->delayed[v->na++] = f->p[0];
                f->p += 2;
                f->n -= 2;
            }
        }
        if (v->na == DEPTH) fail(v, DEPTH_ERROR);
        v->delayed[v->na++] = need(v);
        T t = need(v);
        e = meaning(v, t);
        if (!expandable(e, mode)) {
            back(v, t);
            goto restore;
        }
    }
    switch (e.op) {
    case Macro:
        macro(v, e);
        break;
    case Noexpand: {
        T t = need(v);
        Eq a = meaning(v, t);
        back(v, t >= CS && (mode == FULL || a.op == Undefined || expandable(a, mode)) ? t | LITERAL : t);
        break;
    }
    case Csname:
        back(v, csname(v, true));
        break;
    case Input:
        input(v);
        break;
    case Scantokens: {
        T start = v->nt, mark = v->nb;
        group_start(v);
        v->restricted++;
        balanced(v, true);
        v->restricted--;
        for (T i = start; i < v->nt; i++)
            spell(v, v->tmp[i], true, false);
        T n = v->nb - mark;
        if (n > TEMP - v->rescanned) fail(v, CAPACITY);
        Byte *dst = v->rescan + v->rescanned;
        memcpy(dst, v->buf + mark, n);
        v->rescanned += n;
        v->nt = start;
        v->nb = mark;
        source(v, dst, n);
        break;
    }
    case Unless: {
        Eq a = meaning(v, need(v));
        if (a.op < If || a.op > Ifcsname) fail(v, BAD);
        branch(v, a.op, true);
        break;
    }
    default:
        if (e.op >= If)
            branch(v, e.op, false);
        else
            convert(v, e, mode);
    }
restore:
    if (v->na > base) {
        trim(v);
        T n = v->na - base;
        v->na = base;
        if (n == 1)
            back(v, v->delayed[base]);
        else {
            Frame *f = frame(v);
            T *p = allocate(v, n);
            memcpy(p, v->delayed + base, n * sizeof(T));
            f->p = p;
            f->n = n;
        }
    }
    v->rec--;
}

static T next(VM *v, int mode) {
    for (;;) {
        T t = raw(v);
        if (t < CS || (t & LITERAL)) return t;
        Eq e = meaning(v, t);
        if (e.op >= Else && v->ncond && !v->cond[v->ncond - 1]) {
            // TeX inserts a frozen relax before a delimiter still being scanned as a number.
            back(v, t);
            return CS + 256;
        }
        if (e.op == Macro && !(mode == FULL && (e.flags & PROTECTED))) {
            macro(v, e);
            continue;
        }
        if (!expandable(e, mode)) return t;
        expand(v, e, mode);
    }
}

static void define(VM *v, int kind, T flags) {
    T key = target(v), start = v->nt, argc = 0, brace = 0;
    v->restricted++;
    for (;;) {
        T t = need(v);
        if (cat(t) == 1) break;
        if (cat(t) == 2) fail(v, BAD);
        if (cat(t) == 6) {
            t = need(v);
            if (cat(t) == 1) {
                tmp(v, t);
                brace = t;
                break;
            }
            if (++argc > 9 || t != other('0' + argc)) fail(v, BAD);
            t = ARG + argc;
        }
        tmp(v, t);
    }
    T prefix = v->nt - start, depth = 1;
    for (;;) {
        if (v->top && v->stack[v->top - 1].n >= 8) copy_plain_run(v, ch(6, '#'));
        T mark = v->nb;
        if ((kind & 2) && render_count(v)) {
            charge(v, v->nb - mark);
            for (T i = mark; i < v->nb; i++)
                tmp(v, other(v->buf[i]));
            v->nb = mark;
            continue;
        }
        T t = kind & 2 ? next(v, FULL) : raw(v);
        if (!t) fail(v, BAD);
        if (t & LITERAL) {
            tmp(v, t & ~LITERAL);
            continue;
        }
        if (cat(t) == 1) depth++;
        if (cat(t) == 2 && !--depth) break;
        if (cat(t) == 6) {
            T u = kind & 2 ? next(v, FULL) : need(v);
            if (cat(u) != 6) {
                if (u <= other('0') || u > other('0' + argc)) fail(v, BAD);
                t = ARG + u - other('0');
            }
        } else if ((kind & 2) && meaning(v, t).op == Undefined)
            fail(v, UNDEFINED);
        tmp(v, t);
    }
    v->restricted--;
    if (brace) tmp(v, brace);
    T id = store(v, start, prefix);
    set(v, key, (Eq){.op = Macro, .val = id, .flags = flags & ~GLOBAL}, (flags | kind) & GLOBAL);
}

static void assign(VM *v, Eq e, T flags) {
    bool global = flags & GLOBAL;
    if ((flags & ~GLOBAL) && e.op != Def) fail(v, BAD);
    switch (e.op) {
    case Def:
        define(v, e.val, flags);
        break;
    case Let:
    case Futurelet: {
        T key = target(v), t;
        if (e.op == Let) {
            t = nonspace(v);
            if (t == other('=')) {
                t = need(v);
                if (t == SP) t = need(v);
            }
        } else {
            T first = need(v);
            t = need(v);
            back(v, t);
            back(v, first);
        }
        set(v, key, meaning(v, t), global);
        break;
    }
    case Shorthand: {
        T key = target(v);
        equals(v);
        e.op = Register;
        T k = reg(v, e);
        set(v, key, (Eq){.op = Alias, .val = k}, global);
        break;
    }
    case Register:
    case Alias:
    case Math: {
        bool math = e.op == Math;
        T k = reg(v, math ? meaning(v, skip(v)) : e);
        if (math) {
            if (k >= TOKENS || k < COUNTS) fail(v, BAD);
            keyword(v, "by");
        } else
            equals(v);
        bool dim = k >= DIMENS && k < TOKENS;
        int64_t n;
        if (k >= TOKENS) {
            T t = skip(v);
            if (cat(t) == 1) {
                T start = v->nt;
                v->restricted++;
                balanced(v, true);
                v->restricted--;
                n = store(v, start, 0);
            } else {
                T from = reg(v, meaning(v, t));
                if (from < TOKENS) fail(v, BAD);
                n = v->im->eq[from].val;
            }
        } else {
            n = dim && (!math || !e.val) ? dimension(v) : number(v);
            if (math) {
                int64_t old = v->im->eq[k].val;
                if (!e.val)
                    n += old;
                else if (e.val == 1)
                    n *= old;
                else {
                    if (!n) fail(v, ARITH);
                    n = old / n;
                }
            }
            if (k < EOL && (uint64_t)n > 15) fail(v, BAD);
            if (dim && (n <= -1073741824 || n >= 1073741824)) fail(v, ARITH);
        }
        set(v, k, (Eq){.val = checked(v, n)}, global);
        break;
    }
    default:
        fail(v, BAD);
    }
    if (v->after) {
        back(v, v->after);
        v->after = 0;
    }
}

static void close_group(VM *v, bool explicit) {
    if (!v->depth) fail(v, BAD);
    T mark = v->group[v->depth - 1];
    if ((mark & 1) != explicit) fail(v, BAD);
    while (v->ns > (mark >> 1)) {
        Save s = v->save[--v->ns];
        if (s.key == SLOTS)
            back(v, s.old.val);
        else if (v->im->eq[s.key].level == v->depth)
            v->im->eq[s.key] = s.old;
    }
    v->depth--;
    v->rebuild = true;
}

static void message(VM *v, bool write) {
    if (write) {
        int stream = number(v);
        if (stream != -1 && stream != 16) fail(v, UNSUPPORTED);
    }
    group_start(v);
    T mark = v->nb, depth = 1;
    v->restricted++;
    for (;;) {
        T t = next(v, FULL);
        if (!t) fail(v, BAD);
        if (!(t & LITERAL)) {
            if (cat(t) == 1) depth++;
            if (cat(t) == 2 && !--depth) break;
            if (meaning(v, t).op == Undefined) fail(v, UNDEFINED);
        }
        spell(v, t & ~LITERAL, true, true);
    }
    v->restricted--;
    if (write) put(v, '\n');
    emit(v, v->buf + mark, v->nb - mark);
    v->nb = mark;
}

static void execute(VM *v) {
    static void *const jump[Ops] = {[Undefined] = &&unknown,
                                    [Character] = &&character,
                                    [Relax] = &&read,
                                    [Par] = &&read,
                                    [Def] = &&assignment,
                                    [Let... Math] = &&assignment,
                                    [Prefix] = &&prefix,
                                    [Begin] = &&begin,
                                    [EndGroup] = &&endgroup,
                                    [Aftergroup] = &&aftergroup,
                                    [Afterassignment] = &&afterassignment,
                                    [Message] = &&print,
                                    [Write] = &&print,
                                    [Immediate] = &&read,
                                    [End] = &&end,
                                    [Dump] = &&dump,
                                    [Macro] = &&call,
                                    [Expandafter... Fi] = &&expansion};
    T flags = 0, t;
    Eq e;
read:
    t = raw(v);
    if (!t) goto end;
    if (t & LITERAL) {
        if (t >= LITERAL + CS) goto read;
        t &= ~LITERAL;
    }
    e = meaning(v, t);
    goto *jump[e.op];
call:
    macro(v, e);
    goto read;
expansion:
    if (e.op == Ifnum && fast_true(v)) goto read;
    if (e.op == Expandafter && v->ncond && v->top) {
        Frame *f = &v->stack[v->top - 1];
        if (f->n >= 2 && f->p[0] >= CS && f->p[0] < CS + SYMBOLS && f->p[1] >= CS && f->p[1] < CS + SYMBOLS &&
            meaning(v, f->p[1]).op == Fi) {
            charge(v, 2);
            t = *f->p;
            f->p += 2;
            f->n -= 2;
            v->ncond--;
            e = meaning(v, t);
            goto *jump[e.op];
        }
    }
    if (!expandable(e, NORMAL)) fail(v, BAD);
    expand(v, e, NORMAL);
    goto read;
unknown:
    fail(v, UNDEFINED);
prefix:
    do {
        flags |= e.val;
        e = meaning(v, skip(v));
    } while (e.op == Prefix);
assignment:
    if (!flags && e.op == Math && fast_math(v, e.val)) goto read;
    assign(v, e, flags);
    flags = 0;
    goto read;
character:
    if (cat(e.val) == 1) goto begin;
    if (cat(e.val) == 2) goto endgroup;
    if (e.val != SP) {
        Byte b = e.val;
        emit(v, &b, 1);
    }
    goto read;
begin:
    if (v->depth == DEPTH) fail(v, DEPTH_ERROR);
    v->group[v->depth++] = (v->ns << 1) | (e.op == Begin);
    goto read;
endgroup:
    close_group(v, e.op == EndGroup);
    goto read;
aftergroup:
    t = need(v);
    if (v->depth) save(v, SLOTS, (Eq){.val = t});
    goto read;
afterassignment:
    v->after = need(v);
    goto read;
print:
    message(v, e.op == Write);
    goto read;
dump:
    v->dump = true;
end:
    if (v->depth || v->ncond) fail(v, BAD);
}

static void validate_list(VM *v, T id) {
    Image *m = v->im;
    if (!id || id >= m->used || m->used - id < 2) fail(v, FORMAT);
    T bit = 1u << (id & 31);
    if (v->tmp[id >> 5] & bit) return;
    v->tmp[id >> 5] |= bit;
    T *p = m->pool + id, n = *p;
    if (n > m->used - id - 2 || p[1] > n) fail(v, FORMAT);
    for (T i = 0; i < n; i++) {
        T t = p[2 + i];
        if (!t || t == ARG || (t > ARG + 9 && t < CS) || t >= CS + m->count) fail(v, FORMAT);
    }
}

static void validate(VM *v, size_t len) {
    Image *m = v->im;
    if (m->magic != MAGIC || m->used < 1 || m->used > v->capacity || len != sizeof(Image) + 4ull * m->used ||
        m->names > NAMES || m->count < 256 + sizeof prim / sizeof *prim || m->count > SYMBOLS ||
        m->par < CS || m->par >= CS + m->count)
        fail(v, FORMAT);
    for (T i = 0; i < HASH; i++)
        if (m->hash[i] >= m->count) fail(v, FORMAT);
    for (T i = 0; i < SLOTS; i++) {
        Eq e = m->eq[i];
        if (e.level || e.val == INT_MIN) fail(v, FORMAT);
        if (i >= CAT) {
            if (i < EOL && (T)e.val > 15) fail(v, FORMAT);
            if (i >= TOKENS && e.val) validate_list(v, e.val);
            continue;
        }
        if (i >= m->count) {
            if (e.op) fail(v, FORMAT);
            continue;
        }
        if (m->offset[i] > m->names || m->length[i] > m->names - m->offset[i]) fail(v, FORMAT);
        if (e.op == Macro)
            validate_list(v, e.val);
        else if (e.op == Character) {
            if ((T)e.val >= ARG) fail(v, FORMAT);
        } else if (e.op == Alias) {
            if (e.val < EOL || e.val >= SLOTS) fail(v, FORMAT);
        } else if (e.op != Undefined) {
            bool valid = false;
            for (size_t j = 0; j < sizeof prim / sizeof *prim; j++)
                if (prim[j].op == e.op && prim[j].val == e.val) {
                    valid = true;
                    break;
                }
            if (!valid) fail(v, FORMAT);
        }
    }
    v->custom = 1;
    v->rebuild = true;
}

// Stats contain bytes emitted, dump length, and charged raw token reads.
uint32_t latech_accel_cvm(const Byte *src, size_t n, const Byte *files, size_t files_len, Byte *out,
                          size_t out_max, Byte *image, size_t size, uint64_t load, uint64_t limit,
                          uint64_t *stats, size_t count) {
    if (count < 3 || load > size || n > UINT32_MAX || files_len > UINT32_MAX) return BAD;
    if (size && (size < sizeof(Image) + 4 || ((uintptr_t)image % _Alignof(Image)))) return CAPACITY;
    size_t mapped = sizeof(VM) + (size ? 0 : sizeof(Image) + 4ull * POOL);
    VM *v = mmap(NULL, mapped, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (v == MAP_FAILED) return CAPACITY;
    v->im = size ? (Image *)image : (Image *)(v + 1);
    v->capacity = !size || size >= sizeof(Image) + 4ull * POOL ? POOL : (size - sizeof(Image)) / 4;
    v->files = files;
    v->files_len = files_len;
    v->out = out;
    v->out_max = out_max;
    v->limit = limit;
    v->simd = latech_accel_available();
    if (setjmp(v->quit) == 0) {
        if (load)
            validate(v, load);
        else {
            if (size) memset(image, 0, sizeof(Image));
            init(v);
        }
        source(v, src, n);
        execute(v);
        if (v->dump && !size) v->error = CAPACITY;
    }
    int err = v->error;
    stats[0] = v->out_len;
    stats[1] = !err && v->dump ? sizeof(Image) + 4ull * v->im->used : 0;
    stats[2] = v->steps;
    munmap(v, mapped);
    return err;
}
