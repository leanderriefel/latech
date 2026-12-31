#define _GNU_SOURCE
#include "avx2.h"
#include <limits.h>
#include <stdio.h>
#include <regex.h>
#include <time.h>
#include "cvm_host.h"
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
    HASH = 131072,
    SYMBOLS = 65536,
    NAMES = 2097152,
    POOL = 67108864,
    CAT = SYMBOLS,
    LC = CAT + 256,
    UC = LC + 256,
    SF = UC + 256,
    MC = SF + 256,
    DC = MC + 256,
    EOL = DC + 256,
    ESC = EOL + 1,
    CURRENT_FONT = ESC + 1,
    FAMILY,
    BOXES = FAMILY + 48,
    SHAPE = BOXES + 32768,
    PARAM = SHAPE + 1,
    COUNTS = PARAM + 256,
    DPARAM = COUNTS + 32768,
    DIMENS = DPARAM + 128,
    GPARAM = DIMENS + 32768,
    SKIPS = GPARAM + 64,
    MUPARAM = SKIPS + 32768,
    MUSKIPS = MUPARAM + 8,
    TPARAM = MUSKIPS + 32768,
    TOKENS = TPARAM + 64,
    SLOTS = TOKENS + 32768,
    DEPTH = 16384,
    TEMP = 1048576,
    MAGIC = 0x324d5643,
};
enum { BAD = 1, LIMIT, DEPTH_ERROR, CAPACITY, UNDEFINED, ARITH, FORMAT, FILE_ERROR, UNSUPPORTED };
enum {
    PDF_LITERAL_CODE = 79, P_OBJ, P_REFOBJ, P_CATALOG, P_INFO, P_NAMES, P_DEST, P_STARTLINK,
    P_ENDLINK, P_OUTLINE, P_SAVEPOS, P_COLORSTACK, P_SAVE, P_RESTORE, P_SETMATRIX, P_XIMAGE,
    P_REFXIMAGE, P_FONTATTR, P_XFORM, P_REFXFORM, P_NO_BUILTIN_UNICODE
};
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
    CharDef,
    Constant,
    Font,
    SelectFont,
    FontParam,
    Family,
    BoxDim,
    Setbox,
    Read,
    Parshape,
    Math,
    ChangeCase,
    IgnoreSpaces,
    Paragraph,
    Internal,
    Patterns,
    Interaction,
    Box,
    Rule,
    Kern,
    Open,
    Errmessage,
    Show,
    Unsupported,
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
    Endinput,
    Fontname,
    Revision,
    Expanded,
    Compare,
    FileSize,
    PdfString,
    PdfMatch,
    JobName,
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
    Ifinc,
    Ifmode,
    Ifbox,
    Ifeof,
    Iffontchar,
    Ifcsname,
    Else,
    Or,
    Fi,
    MarkValue,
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
            {"lastnodetype", Internal, 5},
            {"parshape", Parshape, 0},
            {"pdffilemoddate", FileSize, 1},
            {"pdffiledump", FileSize, 2},
            {"pdfmdfivesum", FileSize, 3},
            {"pdfescapestring", PdfString, 0},
            {"pdfescapename", PdfString, 1},
            {"pdfmatch", PdfMatch, 0},
            {"lastpenalty", Internal, 3},
            {"lastskip", Internal, 4},
            {"deadcycles", Alias, PARAM + 79},
            {"pdfcreationdate", Revision, 3},
            {"pdfrandomseed", Alias, PARAM + 78},
            {"marks", Unsupported, 1},
            {"mathaccent", Unsupported, 2},
            {"mathbin", Unsupported, 3},
            {"mathchoice", Unsupported, 4},
            {"mathclose", Unsupported, 5},
            {"mathinner", Unsupported, 6},
            {"mathop", Unsupported, 7},
            {"mathopen", Unsupported, 8},
            {"mathord", Unsupported, 9},
            {"mathpunct", Unsupported, 10},
            {"mathrel", Unsupported, 11},
            {"mkern", Unsupported, 12},
            {"mskip", Unsupported, 13},
            {"delimiter", Unsupported, 14},
            {"accent", Unsupported, 15},
            {"eqno", Unsupported, 16},
            {"leqno", Unsupported, 17},
            {"above", Unsupported, 18},
            {"abovewithdelims", Unsupported, 19},
            {"atop", Unsupported, 20},
            {"atopwithdelims", Unsupported, 21},
            {"over", Unsupported, 22},
            {"overwithdelims", Unsupported, 23},
            {"radical", Unsupported, 24},
            {"left", Unsupported, 25},
            {"right", Unsupported, 26},
            {"limits", Unsupported, 27},
            {"nolimits", Unsupported, 28},
            {"nonscript", Unsupported, 29},
            {"noboundary", Unsupported, 30},
            {"displaylimits", Unsupported, 31},
            {"displaystyle", Unsupported, 32},
            {"textstyle", Unsupported, 33},
            {"scriptstyle", Unsupported, 34},
            {"scriptscriptstyle", Unsupported, 35},
            {"underline", Unsupported, 36},
            {"overline", Unsupported, 37},
            {"vcenter", Unsupported, 38},
            {"vsplit", Unsupported, 39},
            {"hfilneg", Kern, 9},
            {"vfilneg", Kern, 10},
            {"ignorespaces", IgnoreSpaces, 0},
            {"setlanguage", Unsupported, 42},
            {"showbox", Unsupported, 43},
            {"showlists", Unsupported, 44},

            {"ifincsname", Ifinc, 0},
            {"currentgrouplevel", Internal, 0},
            {"inputlineno", Internal, 1},
            {"currentiflevel", Internal, 2},
            {"pdfglyphtounicode", Patterns, 2},
            {"globaldefs", Alias, PARAM + 0},
            {"mag", Alias, PARAM + 1},
            {"defaulthyphenchar", Alias, PARAM + 2},
            {"defaultskewchar", Alias, PARAM + 3},
            {"newlinechar", Alias, PARAM + 4},
            {"time", Alias, PARAM + 5},
            {"day", Alias, PARAM + 6},
            {"month", Alias, PARAM + 7},
            {"year", Alias, PARAM + 8},
            {"tolerance", Alias, PARAM + 9},
            {"maxdeadcycles", Alias, PARAM + 10},
            {"hangafter", Alias, PARAM + 11},
            {"language", Alias, PARAM + 12},
            {"lefthyphenmin", Alias, PARAM + 13},
            {"righthyphenmin", Alias, PARAM + 14},
            {"pretolerance", Alias, PARAM + 15},
            {"hbadness", Alias, PARAM + 16},
            {"vbadness", Alias, PARAM + 17},
            {"linepenalty", Alias, PARAM + 18},
            {"hyphenpenalty", Alias, PARAM + 19},
            {"exhyphenpenalty", Alias, PARAM + 20},
            {"binoppenalty", Alias, PARAM + 21},
            {"relpenalty", Alias, PARAM + 22},
            {"clubpenalty", Alias, PARAM + 23},
            {"widowpenalty", Alias, PARAM + 24},
            {"displaywidowpenalty", Alias, PARAM + 25},
            {"brokenpenalty", Alias, PARAM + 26},
            {"predisplaypenalty", Alias, PARAM + 27},
            {"postdisplaypenalty", Alias, PARAM + 28},
            {"interlinepenalty", Alias, PARAM + 29},
            {"floatingpenalty", Alias, PARAM + 30},
            {"outputpenalty", Alias, PARAM + 31},
            {"doublehyphendemerits", Alias, PARAM + 32},
            {"finalhyphendemerits", Alias, PARAM + 33},
            {"adjdemerits", Alias, PARAM + 34},
            {"looseness", Alias, PARAM + 35},
            {"pausing", Alias, PARAM + 36},
            {"holdinginserts", Alias, PARAM + 37},
            {"tracingonline", Alias, PARAM + 38},
            {"tracingmacros", Alias, PARAM + 39},
            {"tracingstats", Alias, PARAM + 40},
            {"tracingparagraphs", Alias, PARAM + 41},
            {"tracingpages", Alias, PARAM + 42},
            {"tracingoutput", Alias, PARAM + 43},
            {"tracinglostchars", Alias, PARAM + 44},
            {"tracingcommands", Alias, PARAM + 45},
            {"tracingrestores", Alias, PARAM + 46},
            {"uchyph", Alias, PARAM + 47},
            {"fam", Alias, PARAM + 48},
            {"delimiterfactor", Alias, PARAM + 49},
            {"showboxbreadth", Alias, PARAM + 50},
            {"showboxdepth", Alias, PARAM + 51},
            {"errorcontextlines", Alias, PARAM + 52},
            {"pdfoutput", Alias, PARAM + 53},
            {"pdfminorversion", Alias, PARAM + 54},
            {"pdfobjcompresslevel", Alias, PARAM + 55},
            {"pdfcompresslevel", Alias, PARAM + 56},
            {"pdfdecimaldigits", Alias, PARAM + 57},
            {"pdfpkresolution", Alias, PARAM + 58},
            {"tracingassigns", Alias, PARAM + 59},
            {"tracinggroups", Alias, PARAM + 60},
            {"tracingifs", Alias, PARAM + 61},
            {"tracingscantokens", Alias, PARAM + 62},
            {"tracingnesting", Alias, PARAM + 63},
            {"savingvdiscards", Alias, PARAM + 64},
            {"savinghyphcodes", Alias, PARAM + 65},
            {"interactionmode", Alias, PARAM + 66},
            {"pdfadjustspacing", Alias, PARAM + 67},
            {"pdfprotrudechars", Alias, PARAM + 68},
            {"pdftracingfonts", Alias, PARAM + 69},
            {"pdfgentounicode", Alias, PARAM + 70},
            {"pdfinclusioncopyfonts", Alias, PARAM + 71},
            {"pdfsuppresswarningpagegroup", Alias, PARAM + 72},
            {"pdfimageresolution", Alias, PARAM + 73},
            {"pdfdraftmode", Alias, PARAM + 74},
            {"pdfshellescape", Alias, PARAM + 75},
            {"pdftexversion", Alias, PARAM + 76},
            {"eTeXversion", Alias, PARAM + 77},
            {"hfuzz", Alias, DPARAM + 0},
            {"vfuzz", Alias, DPARAM + 1},
            {"overfullrule", Alias, DPARAM + 2},
            {"hsize", Alias, DPARAM + 3},
            {"vsize", Alias, DPARAM + 4},
            {"maxdepth", Alias, DPARAM + 5},
            {"splitmaxdepth", Alias, DPARAM + 6},
            {"boxmaxdepth", Alias, DPARAM + 7},
            {"lineskiplimit", Alias, DPARAM + 8},
            {"delimitershortfall", Alias, DPARAM + 9},
            {"nulldelimiterspace", Alias, DPARAM + 10},
            {"scriptspace", Alias, DPARAM + 11},
            {"mathsurround", Alias, DPARAM + 12},
            {"predisplaysize", Alias, DPARAM + 13},
            {"displaywidth", Alias, DPARAM + 14},
            {"displayindent", Alias, DPARAM + 15},
            {"parindent", Alias, DPARAM + 16},
            {"hangindent", Alias, DPARAM + 17},
            {"hoffset", Alias, DPARAM + 18},
            {"voffset", Alias, DPARAM + 19},
            {"pdfpageheight", Alias, DPARAM + 20},
            {"pdfpagewidth", Alias, DPARAM + 21},
            {"pdfhorigin", Alias, DPARAM + 22},
            {"pdfvorigin", Alias, DPARAM + 23},
            {"prevdepth", Alias, DPARAM + 24},
            {"emergencystretch", Alias, DPARAM + 25},
            {"baselineskip", Alias, GPARAM + 0},
            {"lineskip", Alias, GPARAM + 1},
            {"parskip", Alias, GPARAM + 2},
            {"abovedisplayskip", Alias, GPARAM + 3},
            {"abovedisplayshortskip", Alias, GPARAM + 4},
            {"belowdisplayskip", Alias, GPARAM + 5},
            {"belowdisplayshortskip", Alias, GPARAM + 6},
            {"leftskip", Alias, GPARAM + 7},
            {"rightskip", Alias, GPARAM + 8},
            {"topskip", Alias, GPARAM + 9},
            {"splittopskip", Alias, GPARAM + 10},
            {"tabskip", Alias, GPARAM + 11},
            {"spaceskip", Alias, GPARAM + 12},
            {"xspaceskip", Alias, GPARAM + 13},
            {"parfillskip", Alias, GPARAM + 14},
            {"thinmuskip", Alias, MUPARAM + 0},
            {"medmuskip", Alias, MUPARAM + 1},
            {"thickmuskip", Alias, MUPARAM + 2},
            {"everyjob", Alias, TPARAM + 0},
            {"everyeof", Alias, TPARAM + 1},
            {"everyhbox", Alias, TPARAM + 2},
            {"everyvbox", Alias, TPARAM + 3},
            {"everypar", Alias, TPARAM + 4},
            {"everymath", Alias, TPARAM + 5},
            {"everydisplay", Alias, TPARAM + 6},
            {"everycr", Alias, TPARAM + 7},
            {"output", Alias, TPARAM + 8},
            {"errhelp", Alias, TPARAM + 9},
            {"pdfpageattr", Alias, TPARAM + 10},
            {"pdfpagesattr", Alias, TPARAM + 11},
            {"pdfpageresources", Alias, TPARAM + 12},
            {"lccode", Register, LC},
            {"uccode", Register, UC},
            {"sfcode", Register, SF},
            {"mathcode", Register, MC},
            {"delcode", Register, DC},
            {"skip", Register, SKIPS},
            {"muskip", Register, MUSKIPS},
            {"skipdef", Shorthand, SKIPS},
            {"muskipdef", Shorthand, MUSKIPS},
            {"chardef", CharDef, 0},
            {"mathchardef", CharDef, 1},
            {"font", Font, 0},
            {"nullfont", SelectFont, 0},
            {"fontdimen", FontParam, 0},
            {"hyphenchar", FontParam, 1},
            {"skewchar", FontParam, 2},
            {"textfont", Family, 0},
            {"scriptfont", Family, 16},
            {"scriptscriptfont", Family, 32},
            {"fontname", Fontname, 0},
            {"setbox", Setbox, 0},
            {"hbox", Box, 0},
            {"vbox", Box, 1},
            {"vtop", Box, 2},
            {"box", Box, 3},
            {"copy", Box, 4},
            {"unhbox", Box, 5},
            {"unvbox", Box, 6},
            {"lastbox", Box, 7},
            {"unhcopy", Box, 8},
            {"unvcopy", Box, 9},
            {"wd", BoxDim, 0},
            {"ht", BoxDim, 1},
            {"dp", BoxDim, 2},
            {"vrule", Rule, 0},
            {"hrule", Rule, 1},
            {"kern", Kern, 0},
            {"hskip", Kern, 1},
            {"vskip", Kern, 2},
            {"lowercase", ChangeCase, LC},
            {"uppercase", ChangeCase, UC},
            {"patterns", Patterns, 0},
            {"hyphenation", Patterns, 1},
            {"batchmode", Interaction, 0},
            {"nonstopmode", Interaction, 1},
            {"scrollmode", Interaction, 2},
            {"errorstopmode", Interaction, 3},
            {"openin", Open, 0},
            {"closein", Open, 1},
            {"openout", Open, 2},
            {"closeout", Open, 3},
            {"read", Read, 0},
            {"readline", Read, 1},
            {"endinput", Endinput, 0},
            {"ifeof", Ifeof, 0},
            {"ifvoid", Ifbox, 0},
            {"ifhbox", Ifbox, 1},
            {"ifvbox", Ifbox, 2},
            {"ifvmode", Ifmode, 0},
            {"ifhmode", Ifmode, 1},
            {"ifmmode", Ifmode, 2},
            {"ifinner", Ifmode, 3},
            {"iffontchar", Iffontchar, 0},
            {"eTeXrevision", Revision, 0},
            {"pdftexrevision", Revision, 1},
            {"pdftexbanner", Revision, 2},
            {"jobname", JobName, 0},
            {"pdfstrcmp", Compare, 0},
            {"pdffilesize", FileSize, 0},
            {"expanded", Expanded, 0},
            {"errmessage", Errmessage, 0},
            {"show", Show, 0},
            {"showthe", Show, 1},
            {"cr", Unsupported, 45},
            {"crcr", Unsupported, 46},
            {"insert", Unsupported, 47},
            {"shipout", Unsupported, 48},
            {"special", Unsupported, 49},
            {"mathchar", Unsupported, 50},
            {"char", Unsupported, 51},
            {"halign", Unsupported, 52},
            {"valign", Unsupported, 53},
            {"noalign", Unsupported, 54},
            {"omit", Unsupported, 55},
            {"span", Unsupported, 56},
            {"penalty", Kern, 11},
            {"mark", Unsupported, 58},
            {"vadjust", Unsupported, 59},
            {"leaders", Unsupported, 60},
            {"cleaders", Unsupported, 61},
            {"xleaders", Unsupported, 62},
            {"hfil", Kern, 3},
            {"hfill", Kern, 4},
            {"hss", Kern, 5},
            {"vfil", Kern, 6},
            {"vfill", Kern, 7},
            {"vss", Kern, 8},
            {"indent", Paragraph, 1},
            {"noindent", Paragraph, 0},
            {"raise", Unsupported, 71},
            {"lower", Unsupported, 72},
            {"moveleft", Unsupported, 73},
            {"moveright", Unsupported, 74},
            {"unskip", Kern, 12},
            {"unkern", Unsupported, 76},
            {"unpenalty", Kern, 13},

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
            {"dimexpr", Numexpr, 1},
            {"glueexpr", Numexpr, 2},
            {"muexpr", Numexpr, 3},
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

// Live indexes are rebuilt from the compact image. The token pool stays mapped.
typedef struct {
    T magic, used, names, count, par;
    T hash[HASH], offset[SYMBOLS], length[SYMBOLS];
    Byte name[NAMES];
    Eq eq[SLOTS];
    T nfonts, patterns;
    T *pool;
} Image;
typedef struct {
    const T *p;
    T n, mark;
    Byte params, state;
    bool literal, watched;
    // A pushed-back token and a source line never share a frame.
    union {
        T one;
        int eol;
    };
    const Byte *src;
    size_t pos, end, next;
    T line, file;
} Frame;
typedef struct {
    T key;
    Eq old;
} Save;
typedef struct {
    int32_t width, stretch, shrink, grow, reduce;
} Glue;
typedef struct {
    int32_t dim[3], kind;
} BoxSize;
typedef struct {
    BoxSize box;
    T level, slot;
    bool global, exact;
    int32_t amount;
} Packing;
typedef struct {
    T name, cs, first, last;
    int32_t size, design, hyphen, skew, param[65];
    T metrics, pages;
} Typeface;
enum { FONTS = 1024 };
enum { MEMOS = 64, MEMO_KEYS = 64, MEMO_ARG = 8 };
typedef struct {
    const T *body;
    T arg[MEMO_ARG], len, top, at, result, cost, count;
    Save bindings[MEMO_KEYS];
} Expansion;

typedef struct {
    jmp_buf quit;
    int error;
    Image *im;
    T *scratch;
    T data_start, relocations;
    char timestamp[sizeof(((CvmClock *)0)->timestamp)];
    uint32_t observed_clock;
    T startup_stamp, startup_body, creation_reads;
    T capacity, top, at, nt, nb, depth, ns, ncond, na, rec, restricted, custom;
    T rescanned, after, delayed[DEPTH];
    uint64_t remaining;
    bool simd, dump, rebuild, paragraph, math_mode, display, outer;
    Byte letters[16];
    const Byte *files;
    size_t files_len, out_len, out_max;
    Byte *out;
    const CvmHost *host;
    CvmPageStream *pages;
    void *shaping;
    struct Layout *layout;
    CvmFile in[16];
    size_t cursor[16];
    bool eof[16], writing[16];
    T box_depth, last, in_csname, begin;
    int32_t last_penalty, last_type;
    Glue last_skip;
    BoxSize last_box;
    T forwarding[TEMP];
    Packing boxes[DEPTH];
    Typeface font[FONTS];
    Frame stack[DEPTH];
    Save save[TEMP];
    T group[DEPTH], arg[TEMP], tmp[TEMP];
    Byte cond[DEPTH], buf[TEMP], rescan[TEMP];
    Expansion expansions[MEMOS];
} VM;

[[noreturn]] static void fail(VM *v, int err) {
    if (v->host && v->host->diagnose) {
        T id = 0, line = 0;
        for (T i = v->top; i; i--) {
            Frame *f = &v->stack[i - 1];
            if (f->src && (f->file || i == 1)) {
                id = f->file;
                line = f->line;
                break;
            }
        }
        T k = v->last >= CS && v->last < CS + v->im->count ? v->last - CS : 0;
        v->host->diagnose(v->host->context, id, line, err, v->im->name + v->im->offset[k], v->im->length[k]);
    }
    v->error = err;
    longjmp(v->quit, 1);
}

static inline void enter(VM *v) {
    if (++v->rec > 96) fail(v, DEPTH_ERROR);
}

static inline void charge(VM *v, T n) {
    if (n > v->remaining) fail(v, LIMIT);
    v->remaining -= n;
}

static inline Eq meaning(VM *v, T t) {
    if (t < CS) return (Eq){.op = Character, .val = (int)t};
    if (t == v->startup_stamp) v->observed_clock |= CVM_CREATION_DATE;
    return v->im->eq[t - CS];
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
#if defined(__SSE4_2__)
    T h = n;
    for (T i = 0; i + 8 <= n; i += 8) {
        uint64_t word;
        memcpy(&word, p + i, 8);
        h = _mm_crc32_u64(h, word);
    }
    for (T i = n & ~7u; i < n; i++) h = _mm_crc32_u8(h, p[i]);
#else
    T h = 2166136261u;
    for (T i = 0; i < n; i++)
        h = (h ^ p[i]) * 16777619u;
#endif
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
    if (v->host) {
        const char *other = "{}$&#^_\t~";
        while (*other)
            m->eq[CAT + (Byte)*other++].val = 12;
    }
    for (int i = 0; i < 256; i++) {
        m->eq[LC + i].val = letter(i) ? i | 32 : 0;
        m->eq[UC + i].val = letter(i) ? i & ~32 : 0;
        m->eq[SF + i].val = i >= 'A' && i <= 'Z' ? 999 : 1000;
        m->eq[MC + i].val = i + (letter(i) ? 0x7100 : i >= '0' && i <= '9' ? 0x7000 : 0);
        m->eq[DC + i].val = i == '.' ? 0 : -1;
    }
    m->eq[PARAM + 66].val = 3;
    m->eq[PARAM + 1].val = 1000;
    m->eq[PARAM + 2].val = 45;
    m->eq[PARAM + 3].val = m->eq[PARAM + 4].val = -1;
    m->eq[PARAM + 9].val = 10000;
    m->eq[PARAM + 10].val = 25;
    m->eq[PARAM + 11].val = 1;
    m->eq[EOL].val = 13;
    m->eq[ESC].val = 92;
    for (size_t i = 0; i < sizeof prim / sizeof *prim; i++) {
        T t = intern(v, (const Byte *)prim[i].name, strlen(prim[i].name), true);
        m->eq[t - CS] = (Eq){.op = prim[i].op, .val = prim[i].val};
        if (prim[i].op == Par) m->par = t;
        if (v->host && (!strcmp(prim[i].name, "bgroup") || !strcmp(prim[i].name, "egroup") ||
                        !strcmp(prim[i].name, "bye")))
            m->eq[t - CS] = (Eq){};
        if (prim[i].op == SelectFont) v->font[0].cs = t;
        if (!strcmp(prim[i].name, "pdftexversion")) m->eq[prim[i].val].val = 140;
        if (!strcmp(prim[i].name, "eTeXversion")) m->eq[prim[i].val].val = 2;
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
    if (x.flags & OUTER) v->outer = true;
    if (key >= CAT && key < LC) {
        v->rebuild = true;
        if ((x.val == 11) != letter(key - CAT)) v->custom = 1;
    }
}

static inline Frame *frame(VM *v) {
    if (v->top == DEPTH) fail(v, DEPTH_ERROR);
    Frame *f = &v->stack[v->top++];
    // Reset the four byte-sized fields together. A token frame needs no
    // source cursor, and a replacement must clear watched.
    f->mark = v->at;
    f->params = f->state = 0;
    f->literal = f->watched = false;
    f->src = NULL;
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
    f->n = 0;
    f->p = NULL;
    f->line = f->file = 0;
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
            f->line++;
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
            } else if (f->pos == f->end && (unsigned)f->eol < 256) {
                put(v, f->eol);
                f->eol = -1;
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

static void list(VM *v, T id, bool literal);
static inline T argument_start(VM *v, const Frame *f, T t, T *end) {
    if (t - ARG > f->params || v->at < f->mark + 10) fail(v, FORMAT);
    const T *index = v->arg + f->mark + (t - ARG - 1);
    if (index[0] > index[1] || index[1] > v->at) fail(v, FORMAT);
    *end = index[1];
    return index[0];
}

static T raw_slow(VM *v) {
    for (;;) {
        if (!v->top) return 0;
        Frame *f = &v->stack[v->top - 1];
        T t;
        if (f->n) {
            t = *f->p++;
            f->n--;
            if (t > ARG && t <= ARG + 9) {
                T b, a = argument_start(v, f, t, &b);
                if (b == a + 1) {
                    t = v->arg[a];
                    if (t - ARG - 1 < 9) fail(v, FORMAT);
                    if (v->outer && v->restricted && t >= CS && !(t & LITERAL) && (meaning(v, t).flags & OUTER))
                        fail(v, BAD);
                    charge(v, 1);
                    return t;
                }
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
            bool eof = f->src && f->file;
            pop(v);
            if (eof) list(v, v->im->eq[TPARAM + 1].val, false);
            continue;
        }
        charge(v, 1);
        if (v->outer && v->restricted && t >= CS && !(t & LITERAL) && (meaning(v, t).flags & OUTER)) fail(v, BAD);
        return t;
    }
}

static inline __attribute__((always_inline)) T raw(VM *v) {
    T initial = v->top;
    while (v->top) {
        Frame *f = &v->stack[v->top - 1];
        if (!f->n) {
            // The slow reader charges before reporting a restricted outer
            // command. Keep that ordering across frame boundaries.
            if (f->src || v->outer) break;
            pop(v);
            continue;
        }
        T t = *f->p;
        if (f->literal || t - ARG - 1 < 9) break;
        // Only the slow reader consumes a zero shipout sentinel as EOF.
        if (!t && v->top != initial) break;
        if (v->outer && v->restricted && t >= CS && !(t & LITERAL) && (meaning(v, t).flags & OUTER))
            fail(v, BAD);
        charge(v, 1);
        f->n--;
        f->p++;
        return t;
    }
    return raw_slow(v);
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
    // The caller guarantees at least eight tokens. Overlap the last load
    // with an already checked prefix to avoid rescanning the tail one token at a time.
    for (T i = 0;; i = i + 8 < n - 8 ? i + 8 : n - 8) {
        __m256i a = load32(p + i), k = _mm256_srli_epi32(a, 8);
        __m256i b = _mm256_or_si256(_mm256_cmpeq_epi32(k, _mm256_set1_epi32(1)),
                                    _mm256_cmpeq_epi32(k, _mm256_set1_epi32(2)));
        __m256i stop = _mm256_or_si256(_mm256_cmpgt_epi32(k, _mm256_set1_epi32(15)),
                                       _mm256_or_si256(_mm256_cmpeq_epi32(k, _mm256_set1_epi32(6)),
                                                       _mm256_cmpeq_epi32(a, _mm256_set1_epi32(delim))));
        unsigned mask = _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_or_si256(b, stop)));
        if (mask) return i + first_bit(mask);
        if (i == n - 8) return n;
    }
}
#endif
static void copy_plain_run(VM *v, T delim) {
#if defined(__x86_64__)
    if (!v->top || !v->simd) return;
    Frame *f = v->stack + v->top - 1;
    if (f->n < 8 || f->literal || *f->p >= ARG) return;
    T n = plain_run(f->p, f->n, delim);
    if (!n) return;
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

#if defined(__x86_64__)
// Consume complete eight-token spans. Rare substitutions, short-macro
// paragraphs and the final close remain with the scalar scanner.
static AVX2 T group_span(const T *p, T n, T par, T *depth) {
    T i = 0, d = *depth;
    for (; i + 8 <= n; i += 8) {
        __m256i a = load32(p + i), cat = _mm256_srli_epi32(a, 8);
        __m256i exceptions = _mm256_or_si256(_mm256_cmpeq_epi32(a, _mm256_set1_epi32(par)),
            _mm256_or_si256(_mm256_cmpeq_epi32(cat, _mm256_set1_epi32(16)),
                             _mm256_cmpgt_epi32(a, _mm256_set1_epi32(LITERAL - 1))));
        if (!_mm256_testz_si256(exceptions, exceptions)) break;
        unsigned open = _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(cat, _mm256_set1_epi32(1))));
        unsigned close = _mm256_movemask_ps(_mm256_castsi256_ps(_mm256_cmpeq_epi32(cat, _mm256_set1_epi32(2))));
        T next = d;
        for (unsigned bits = open | close; bits; bits &= bits - 1) {
            if (open & (bits & -bits)) next++;
            else if (!--next) goto stop;
        }
        d = next;
    }
stop:
    *depth = d;
    return i;
}
#endif

static T balanced(VM *v, bool long_ok) {
    // A group containing just #n can forward a flat argument without
    // pushing a token frame. Leave interrupted scans to the normal path.
    if (v->top && v->top < DEPTH && !v->outer) {
        Frame *f = &v->stack[v->top - 1];
        if (f->n >= 2 && !f->literal && f->p[0] - ARG - 1 < 9 && cat(f->p[1]) == 2) {
            T b, a = argument_start(v, f, f->p[0], &b), n = b - a;
            if (n <= TEMP - v->nt && n < v->remaining) {
                for (T i = 0; i < n; i++) {
                    T t = v->arg[a + i];
                    if (cat(t) == 1 || cat(t) == 2 || t - ARG - 1 < 9 || (!long_ok && t == v->im->par)) goto scan;
                    v->tmp[v->nt + i] = t;
                }
                v->nt += n;
                charge(v, n + 1);
                f->n -= 2;
                f->p += 2;
                return f->p[-1];
            }
        }
    }
scan:
    T depth = 1;
    for (;;) {
        // Contiguous replacement text often contains many short commands.
        // Transfer one span up to a parameter, frame boundary or closing brace.
        if (v->top) {
            Frame *f = &v->stack[v->top - 1];
            if (f->n && !f->literal) {
                T i = 0;
#if defined(__x86_64__)
                if (f->n >= 24 && v->simd && !v->outer)
                    i = group_span(f->p, f->n, long_ok ? 0 : v->im->par, &depth);
#endif
                for (; i < f->n; i++) {
                    T t = f->p[i];
                    if (t - ARG - 1 < 9 || (t & LITERAL)) break;
                    if (t >= CS && ((!long_ok && t == v->im->par) ||
                                    (v->outer && v->restricted && (meaning(v, t).flags & OUTER)))) fail(v, BAD);
                    if (cat(t) == 1) depth++;
                    if (cat(t) == 2 && !--depth) break;
                }
                if (i > TEMP - v->nt) fail(v, CAPACITY);
                if (i) {
                    charge(v, i);
                    memcpy(v->tmp + v->nt, f->p, i * sizeof(T));
                    v->nt += i;
                    f->p += i;
                    f->n -= i;
                }
                if (!depth) {
                    charge(v, 1);
                    f->n--;
                    return *f->p++;
                }
            }
        }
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
        if (t == d[n - 1] && (n == 1 || (v->nt - start >= n &&
                                         !memcmp(v->tmp + v->nt - n, d, n * sizeof(T))))) {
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
static __attribute__((noinline)) void macro_args(VM *v, const T *p, T len, T prefix, bool long_ok) {
    T mark = v->nt, index[10] = {0}, args = 0;
    v->restricted++;
    if (prefix == 1 && *p == ARG + 1) {
        argument(v, NULL, 0, long_ok);
        v->restricted--;
        trim(v);
        Frame *f = frame(v);
        f->p = p + 1;
        f->n = len - 1;
        f->params = 1;
        T n = v->nt - mark;
        T *idx = allocate(v, 10 + n);
        idx[0] = f->mark + 10;
        idx[1] = v->at;
        if (n == 1) idx[10] = v->tmp[mark];
        else if (n) memcpy(idx + 10, v->tmp + mark, n * sizeof(T));
        v->nt = mark;
        return;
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
            argument(v, p + a, i - a, long_ok);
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

static inline void macro(VM *v, Eq e) {
    const T *p = v->im->pool + e.val;
    T len = p[0], prefix = p[1];
    if (prefix) {
        macro_args(v, p + 2, len, prefix, e.flags & LONG);
        return;
    }
    if (!len) return;
    trim(v);
    Frame *f = frame(v);
    f->p = p + 2;
    f->n = len;
}

enum { NORMAL, FULL };
static T next(VM *v, int mode);
static T expanded(VM *v) {
    T t = next(v, NORMAL);
    if (!t) fail(v, BAD);
    return t & ~LITERAL;
}

static bool spacer(VM *v, T t) {
    return t == SP || (t >= CS && meaning(v, t).op == Character && meaning(v, t).val == SP);
}
static T skip(VM *v) {
    T t;
    do
        t = expanded(v);
    while (spacer(v, t));
    return t;
}

static void equals(VM *v) {
    T t = skip(v);
    if (t != other('=')) back(v, t);
}

static bool keyword(VM *v, const char *s) {
    T seen[32], n = 0, t = skip(v);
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
    if (e.op == Alias && e.val >= COUNTS && e.val < DPARAM) return e.val;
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

static Glue typed_expr(VM *v, int kind);
static int32_t number(VM *v);
static int32_t expr(VM *v, int precedence);
static T reg(VM *v, Eq e) {
    if (e.op == Alias) {
        unsigned i = (unsigned)e.val - (PARAM + 5);
        if (i < CVM_CLOCK_FIELDS) v->observed_clock |= 1u << i;
        return e.val;
    }
    if (e.op != Register) fail(v, BAD);
    int i = number(v);
    if ((unsigned)i >= (e.val < EOL ? 256u : 32768u)) fail(v, BAD);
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
    if (!spacer(v, t)) back(v, t);
    if (!any && !(dim && (t == other('.') || t == other(',')))) fail(v, BAD);
    return n;
}

#include "cvm_metrics.h"
#include "cvm_files.h"
#include "cvm_shaping.h"
#include "cvm_break.h"
static int32_t layout_lastkern(VM *);
static int32_t margin_kern(VM *, int);
static void color_stack_init(VM *);
static int layout_group_type(VM *);
static bool layout_mode(VM *, int);
static void expand_mark(VM *, int);
static Glue glue(VM *, bool);
static int32_t internal(VM *v, int which) {
    if (which == 0) return v->depth;
    if (which == 2) return v->ncond;
    if (which == 3) return v->last_penalty;
    if (which == 4) return v->last_skip.width;
    if (which == 5) return v->last_type - 1;
    if (which == 6) return layout_lastkern(v);
    if (which == 11) return layout_group_type(v);
    if (which >= 15 && which <= 18) {
        T id = font_id(v);
        const T *metrics = glyph(v, id, bounded(v, 256));
        return metrics ? (int32_t)metrics[which - 15] : 0;
    }
    if (which == 19 || which == 20) return margin_kern(v, which - 19);
    if (which == 23) return v->im->eq[PARAM + 88].val;
    if (which == 22) return v->im->eq[PARAM + 87].val;
    if (which == 21) return v->im->eq[PARAM + 86].val;
    if (which == 12) return v->im->eq[PARAM + 83].val;
    if (which == 13) return v->im->eq[PARAM + 84].val;
    if (which == 14) return v->im->eq[PARAM + 85].val;
    if (which >= 7) {
        Glue g = glue(v, false);
        return which == 7 ? g.grow : which == 8 ? g.reduce : which == 9 ? g.stretch : g.shrink;
    }
    for (T i = v->top; i; i--)
        if (v->stack[i - 1].src) return v->stack[i - 1].line;
    return 0;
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
        if (slot >= TPARAM) fail(v, BAD);
        n = v->im->eq[slot].val;
        if (slot >= GPARAM) n = glue_at(v, slot).width;
    } else if (e.op == FontParam)
        n = *font_param(v, e);
    else if (e.op == BoxDim)
        n = box_at(v, BOXES + bounded(v, 32768)).dim[e.val];
    else if (e.op == Parshape)
        n = v->im->pool[v->im->eq[SHAPE].val];
    else if (e.op == Internal)
        n = internal(v, e.val);
    else if (e.op == Constant)
        n = e.val;
    else if (e.op == Numexpr)
        n = e.val ? typed_expr(v, e.val).width : expr(v, 0);
    else if (t == other(96)) {
        t = need(v);
        if (t < CS + 256)
            n = t & 255;
        else {
            if (v->im->length[t - CS] != 1) fail(v, BAD);
            n = v->im->name[v->im->offset[t - CS]];
        }
        t = next(v, NORMAL) & ~LITERAL;
        if (!spacer(v, t)) back(v, t);
    } else if (t == other(39) || t == other(34))
        n = digits(v, expanded(v), t == other(39) ? 8 : 16, false);
    else
        n = digits(v, t, 10, false);
    v->rec--;
    return checked(v, n * sign);
}

static inline int operator_precedence(T t) {
    return t == other('*') || t == other('/') ? 2 : t == other('+') || t == other('-') ? 1 : 0;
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
        int p;
        Frame *f = v->top ? &v->stack[v->top - 1] : NULL;
        t = f && f->n ? *f->p : 0;
        if (t && t < ARG) {
            p = operator_precedence(t);
            if (t != SP && p <= precedence) break;
            charge(v, 1);
            f->p++;
            f->n--;
            if (t == SP) continue;
        } else {
            if (precedence && t >= CS && t < CS + SYMBOLS && meaning(v, t).op == Relax) break;
            t = next(v, NORMAL) & ~LITERAL;
            if (spacer(v, t)) continue;
            p = operator_precedence(t);
            if (p <= precedence) {
                if (precedence || meaning(v, t).op != Relax) back(v, t);
                break;
            }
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

static int32_t measure(VM *v, bool mu, int32_t *order) {
    T t;
    int sign = signs(v, &t);
    Eq e = meaning(v, t);
    int64_t n;
    if (e.op == Internal && (e.val == 4 || e.val == 6 || e.val == 9 || e.val == 10 || (e.val >= 15 && e.val <= 20))) return sign * internal(v, e.val);
    if (e.op == BoxDim) return sign * box_at(v, BOXES + bounded(v, 32768)).dim[e.val];
    if (e.op == FontParam && !e.val) return checked(v, (int64_t)sign * *font_param(v, e));
    if (e.op == Register || e.op == Alias) {
        T k = reg(v, e);
        if (k >= TPARAM) fail(v, BAD);
        if (k >= GPARAM) return sign * glue_at(v, k).width;
        n = v->im->eq[k].val;
        if (k >= DPARAM) return checked(v, sign * n);
    } else if (e.op == Constant)
        n = e.val;
    else if (e.op == Numexpr) {
        if (e.val) return sign * typed_expr(v, e.val).width;
        n = expr(v, 0);
    } else if (t == other(96) || t == other(39) || t == other(34)) {
        back(v, t);
        n = number(v);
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
    if (order && keyword(v, "fil")) {
        *order = 1;
        while (*order < 3 && keyword(v, "l"))
            (*order)++;
    } else if (mu) {
        if (!keyword(v, "mu")) fail(v, BAD);
    } else {
        if (keyword(v, "true")) {
            int mag = v->im->eq[PARAM + 1].val;
            if (mag <= 0 || mag > 32768) fail(v, ARITH);
            x = x * 1000 / mag;
            if (x > INT64_MAX / 14856 || x < INT64_MIN / 14856) fail(v, ARITH);
        }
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
        else if (keyword(v, "dd"))
            x = x * 1238 / 1157;
        else if (keyword(v, "cc"))
            x = x * 14856 / 1157;
        else {
            int32_t unit;
            if (keyword(v, "em"))
                unit = v->font[v->im->eq[CURRENT_FONT].val].param[6];
            else if (keyword(v, "ex"))
                unit = v->font[v->im->eq[CURRENT_FONT].val].param[5];
            else {
                T u = skip(v);
                Eq a = meaning(v, u);
                if (a.op == Numexpr && a.val)
                    unit = typed_expr(v, a.val).width;
                else if (a.op == FontParam && !a.val)
                    unit = *font_param(v, a);
                else if (a.op == BoxDim)
                    unit = box_at(v, BOXES + bounded(v, 32768)).dim[a.val];
                else if (a.op == Register || a.op == Alias) {
                    T k = reg(v, a);
                    if (k < DPARAM || k >= TPARAM) fail(v, BAD);
                    unit = k >= GPARAM ? glue_at(v, k).width : v->im->eq[k].val;
                } else
                    fail(v, UNSUPPORTED);
            }
            __int128 product = (__int128)x * unit / 65536;
            if (product > INT_MAX || product < -INT_MAX) fail(v, ARITH);
            x = (int64_t)product;
            if (x <= -1073741824 || x >= 1073741824) fail(v, ARITH);
            return sign * x;
        }
    }
    t = next(v, NORMAL) & ~LITERAL;
    if (!spacer(v, t)) back(v, t);
    if (x <= -1073741824 || x >= 1073741824) fail(v, ARITH);
    return sign * x;
}
static int32_t dimension(VM *v) {
    enter(v);
    int32_t d = measure(v, false, NULL);
    v->rec--;
    return d;
}
static Glue glue(VM *v, bool mu) {
    Glue g = {};
    T t;
    int sign = signs(v, &t);
    Eq a = meaning(v, t);
    if (a.op == Internal && a.val == 4) {
        g = v->last_skip;
        g.width *= sign;
        g.stretch *= sign;
        g.shrink *= sign;
        return g;
    }
    if ((a.op == Numexpr && a.val >= 2) ||
        ((a.op == Alias || a.op == Register) && a.val >= GPARAM && a.val < TPARAM)) {
        g = a.op == Numexpr ? typed_expr(v, a.val) : glue_at(v, reg(v, a));
        g.width *= sign;
        g.stretch *= sign;
        g.shrink *= sign;
        return g;
    }
    back(v, t);
    g.width = sign * measure(v, mu, NULL);
    if (keyword(v, "plus")) g.stretch = measure(v, mu, &g.grow);
    if (keyword(v, "minus")) g.shrink = measure(v, mu, &g.reduce);
    return g;
}
static Glue add_glue(VM *v, Glue g, Glue b) {
    g.width = checked(v, (int64_t)g.width + b.width);
    if (!g.stretch || b.grow > g.grow) {
        g.stretch = b.stretch;
        g.grow = b.grow;
    } else if (b.grow == g.grow)
        g.stretch = checked(v, (int64_t)g.stretch + b.stretch);
    if (!g.shrink || b.reduce > g.reduce) {
        g.shrink = b.shrink;
        g.reduce = b.reduce;
    } else if (b.reduce == g.reduce)
        g.shrink = checked(v, (int64_t)g.shrink + b.shrink);
    return g;
}
static Glue glue_math(VM *v, Glue g, int op, bool mu) {
    if (op) {
        int n = number(v);
        if (op == 2 && !n) fail(v, ARITH);
        g.width = checked(v, op == 1 ? (int64_t)g.width * n : g.width / n);
        g.stretch = checked(v, op == 1 ? (int64_t)g.stretch * n : g.stretch / n);
        g.shrink = checked(v, op == 1 ? (int64_t)g.shrink * n : g.shrink / n);
    } else {
        g = add_glue(v, g, glue(v, mu));
    }
    return g;
}
static int32_t ratio(VM *v, int32_t x, int32_t a, int32_t b) {
    if (!b) fail(v, ARITH);
    int64_t n = (int64_t)x * a;
    if (b < 0) {
        n = -n;
        b = -b;
    }
    return checked(v, (n + (n < 0 ? -(b / 2) : b / 2)) / b);
}
static Glue typed_expr(VM *v, int kind) {
    enter(v);
    Glue total = {};
    int sign = 1;
    for (;;) {
        Glue term = {};
        T t = skip(v);
        if (t == other('(')) {
            term = typed_expr(v, kind);
            if (skip(v) != other(')')) fail(v, BAD);
        } else {
            back(v, t);
            if (kind == 1)
                term.width = dimension(v);
            else
                term = glue(v, kind == 3);
        }
        t = skip(v);
        while (t == other('*') || t == other('/')) {
            int a = 1, b = 1;
            if (t == other('*')) {
                a = expr(v, 2);
                t = skip(v);
            }
            if (t == other('/')) {
                b = expr(v, 2);
                t = skip(v);
            }
            term.width = ratio(v, term.width, a, b);
            term.stretch = ratio(v, term.stretch, a, b);
            term.shrink = ratio(v, term.shrink, a, b);
        }
        term.width *= sign;
        term.stretch *= sign;
        term.shrink *= sign;
        total = add_glue(v, total, term);
        if (t != other('+') && t != other('-')) {
            if (meaning(v, t).op != Relax) back(v, t);
            break;
        }
        sign = t == other('+') ? 1 : -1;
    }
    v->rec--;
    return total;
}

static void decimal(VM *v, int64_t n) {
    if (n < 0) {
        put(v, '-');
        n = -n;
    }
    if (n < 10) {
        put(v, '0' + n);
        return;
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
    if (e.op == Constant) {
        char hex[16];
        snprintf(hex, sizeof hex, "%X", e.val);
        text(v, e.flags ? "mathchar\"" : "char\"");
        text(v, hex);
        return;
    }
    if (e.op == SelectFont) {
        text(v, "select font ");
        font_name(v, e.val);
        return;
    }
    if (e.op == Alias &&
        ((e.val >= COUNTS && e.val < DPARAM) || (e.val >= DIMENS && e.val < GPARAM) ||
         (e.val >= SKIPS && e.val < MUPARAM) || (e.val >= MUSKIPS && e.val < TPARAM) || e.val >= TOKENS)) {
        int base = e.val >= TOKENS    ? TOKENS
                   : e.val >= MUSKIPS ? MUSKIPS
                   : e.val >= SKIPS   ? SKIPS
                   : e.val >= DIMENS  ? DIMENS
                                      : COUNTS;
        text(v, base == COUNTS    ? "count"
                : base == DIMENS  ? "dimen"
                : base == SKIPS   ? "skip"
                : base == MUSKIPS ? "muskip"
                                  : "toks");
        decimal(v, e.val - base);
        return;
    }
    for (T i = 0; i < sizeof prim / sizeof *prim; i++)
        if (e.op == prim[i].op && e.val == prim[i].val) {
            text(v, prim[i].name);
            return;
        }
    if (e.op == Unsupported && e.val == PDF_LITERAL_CODE) {
        text(v, "pdfliteral");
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
    v->in_csname++;
    T mark = v->nb;
    for (;;) {
        if (v->top) {
            Frame *f = &v->stack[v->top - 1];
            while (f->n && *f->p < ARG) {
                charge(v, 1);
                put(v, *f->p++);
                f->n--;
            }
            if (f->n && *f->p >= CS && *f->p < CS + SYMBOLS && meaning(v, *f->p).op == Endcsname) {
                charge(v, 1);
                f->p++;
                f->n--;
                break;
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
    v->in_csname--;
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

static inline bool branch_end(int op, T *depth) {
    if (op < If) return false;
    if (op <= Ifcsname)
        (*depth)++;
    else if (op == Fi && *depth)
        (*depth)--;
    else if (!*depth && (op == Else || op == Or || op == Fi))
        return true;
    return false;
}

static int skip_branch(VM *v) {
    v->restricted++;
    T depth = 0;
    int op;
    for (;;) {
        // Batch skipped list tokens only when no outer error or token
        // limit can interrupt the span. Parameters still go through raw.
        if (v->top && !v->outer) {
            Frame *f = &v->stack[v->top - 1];
            if (f->n && f->n <= v->remaining) {
                Cursor c = {f->p, f->n};
                while (c.n) {
                    T t = *c.p;
                    if (!t || t - ARG - 1 < 9) break;
                    step(&c);
                    if (t < CS) continue;
                    op = meaning(v, t & ~LITERAL).op;
                    if (branch_end(op, &depth)) {
                        commit(v, f, c);
                        goto done;
                    }
                }
                commit(v, f, c);
            }
        }
        op = meaning(v, need(v)).op;
        if (branch_end(op, &depth)) break;
    }
done:
    v->restricted--;
    return op;
}

static T comparison_char(VM *v) {
    T t = next(v, NORMAL);
    if (!t) fail(v, BAD);
    // A protected active character still compares as a character in \if and \ifcat.
    if (t >= LITERAL + CS && t < LITERAL + CS + 256) return ch(13, (Byte)t);
    Eq e = meaning(v, t & ~LITERAL);
    return e.op == Character ? e.val : CS;
}
static Eq comparison(VM *v) {
    T t = raw(v);
    if (!t) fail(v, BAD);
    Eq e = meaning(v, t & ~LITERAL);
    if ((t & LITERAL) && (e.op == Undefined || e.op >= Macro)) return (Eq){.op = Relax, .val = -1};
    return e;
}
static void branch(VM *v, int op, int opval, bool invert) {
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
        T c = comparison_char(v), d = comparison_char(v);
        ok = op == If ? (c == CS || d == CS ? c == d : (c & 255) == (d & 255)) : cat(c) == cat(d);
        break;
    }
    case Ifx: {
        Eq a = comparison(v);
        ok = same(v, a, comparison(v));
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
    case Ifinc:
        ok = v->in_csname != 0;
        break;
    case Ifbox:
        ok = box_at(v, BOXES + bounded(v, 32768)).kind == opval;
        break;
    case Ifmode:
        if (v->layout) {
            ok = layout_mode(v, opval);
            break;
        }
        ok = opval == 3 ? (v->box_depth != 0 || (v->math_mode && !v->display))
                        : opval == (v->math_mode   ? 2
                                    : v->box_depth ? v->boxes[v->box_depth - 1].box.kind == 1
                                                   : v->paragraph);
        break;
    case Ifeof: {
        T i = bounded(v, 16);
        ok = !v->in[i].data || v->eof[i];
        break;
    }
    case Iffontchar: {
        T id = font_id(v);
        ok = glyph(v, id, number(v)) != NULL;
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
    if (v->ncond <= pending) fail(v, BAD);
    if (ok != invert) {
        v->cond[pending] = op;
        return;
    }
    for (;;) {
        int end = skip_branch(v);
        if (v->ncond > pending + 1) {
            if (end == Fi) v->ncond--;
            continue;
        }
        v->ncond = pending;
        if (end == Fi) return;
        if (end == Else) {
            v->cond[v->ncond++] = Else;
            return;
        }
        if (op != Ifcase) fail(v, BAD);
        v->ncond = pending + 1;
        if (index > 0 && !--index) {
            v->cond[pending] = op;
            return;
        }
    }
}

static T filename(VM *v) {
    T mark = v->nb, t = skip(v);
    bool braced = cat(t) == 1;
    if (braced) t = expanded(v);
    bool quoted = false;
    while (t && (braced ? cat(t) != 2 : (quoted || t != SP) && t < CS)) {
        if (t >= CS) fail(v, BAD);
        if ((t & 255) == 34)
            quoted = !quoted;
        else
            put(v, t);
        t = next(v, NORMAL) & ~LITERAL;
    }
    if (braced && !t) fail(v, BAD);
    if (!braced && t != SP) back(v, t);
    T n = v->nb - mark;
    v->nb = mark;
    if (quoted || !n || n >= 4096 || memchr(v->buf + mark, 0, n)) fail(v, BAD);
    return n;
}
static CvmFile lookup(VM *v, const Byte *name, T n, const char *suffix) {
    if (v->host) return v->host->lookup(v->host->context, name, n, suffix);
    if (v->files_len >= 4 && !memcmp(v->files, "LCVF", 4)) return cvm_binary_lookup(v, name, n, suffix);
    size_t i = 0;
    while (i < v->files_len) {
        const Byte *p = v->files + i;
        const Byte *z = memchr(p, 0, v->files_len - i);
        if (!z) fail(v, FILE_ERROR);
        size_t len = z - p;
        i += len + 1;
        const Byte *end = memchr(z + 1, 0, v->files_len - i);
        if (!end) fail(v, FILE_ERROR);
        if ((len == n || (len == n + 4 && !memcmp(p + n, suffix, 4))) && !memcmp(name, p, n)) {
            return (CvmFile){z + 1, end - z - 1, 1, 0};
        }
        i = end - v->files + 1;
    }
    return (CvmFile){};
}
static void input(VM *v) {
    T n = filename(v);
    CvmFile file = lookup(v, v->buf + v->nb, n, ".tex");
    if (!file.data) fail(v, FILE_ERROR);
    if (file.size) {
        source(v, file.data, file.size);
        v->stack[v->top - 1].file = file.id;
    } else
        list(v, v->im->eq[TPARAM + 1].val, false);
}

static void group_start(VM *v) {
    T t;
    do
        t = skip(v);
    while (meaning(v, t).op == Relax);
    if (cat(t) != 1 && !(meaning(v, t).op == Character && cat(meaning(v, t).val) == 1)) fail(v, BAD);
}

static void full_group(VM *v, bool stringify) {
    group_start(v);
    T depth = 1;
    v->restricted++;
    for (;;) {
        T t = next(v, FULL);
        if (!t) fail(v, BAD);
        if (!(t & LITERAL)) {
            if (cat(t) == 1) depth++;
            if (cat(t) == 2 && !--depth) break;
            if (meaning(v, t).op == Undefined) fail(v, UNDEFINED);
        }
        if (stringify)
            spell(v, t & ~LITERAL, true, true);
        else
            tmp(v, t & ~LITERAL);
    }
    v->restricted--;
}
#include "cvm_pdf.h"
static void print_glue(VM *v, Glue g, bool mu) {
    for (int i = 0; i < 3; i++) {
        int x = i == 0 ? g.width : i == 1 ? g.stretch : g.shrink;
        if (i && !x) continue;
        if (i) text(v, i == 1 ? " plus " : " minus ");
        points(v, x);
        int order = i == 0 ? 0 : i == 1 ? g.grow : g.reduce;
        if (order || mu) {
            v->nb -= 2;
            text(v, !order ? "mu" : order == 1 ? "fil" : order == 2 ? "fill" : "filll");
        }
    }
}
static void convert(VM *v, Eq e, int mode) {
    T mark = v->nb;
    switch (e.op) {
    case Expanded: {
        T start = v->nt;
        full_group(v, false);
        trim(v);
        Frame *f = frame(v);
        f->n = v->nt - start;
        T *p = allocate(v, f->n);
        f->p = p;
        memcpy(p, v->tmp + start, f->n * sizeof(T));
        v->nt = start;
        return;
    }
    case Compare: {
        full_group(v, true);
        T mid = v->nb;
        full_group(v, true);
        T a = mid - mark, b = v->nb - mid;
        int cmp = memcmp(v->buf + mark, v->buf + mid, a < b ? a : b);
        v->nb = mark;
        decimal(v, cmp ? (cmp > 0 ? 1 : -1) : (a > b) - (a < b));
        break;
    }
    case FileSize:
        file_info(v, e.val);
        break;
    case PdfMatch:
        pdf_match(v);
        break;
    case PdfString:
        if (e.val == 4) color_stack_init(v);
        else pdf_string(v, e.val);
        break;
    case Fontname:
        font_name(v, font_id(v));
        break;
    case JobName: {
        const char *name = v->host ? v->host->jobname : "texput";
        bool quote = strchr(name, ' ') != NULL;
        if (quote) put(v, '"');
        text(v, name);
        if (quote) put(v, '"');
        break;
    }
    case Revision:
        if (e.val == 3) {
            v->creation_reads++;
            v->observed_clock |= CVM_CREATION_DATE;
        }
        text(v, e.val == 3   ? v->timestamp
                : e.val == 0 ? ".6"
                : e.val == 1 ? "28"
                             : "This is Latech CVM, Version 3.141592653-2.6-1.40.28");
        break;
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
            if (!a.val)
                decimal(v, expr(v, 0));
            else if (a.val == 1)
                points(v, typed_expr(v, 1).width);
            else
                print_glue(v, typed_expr(v, a.val), a.val == 3);
            break;
        }
        if (a.op == Parshape) {
            decimal(v, v->im->pool[v->im->eq[SHAPE].val]);
            break;
        }
        if (a.op == Internal) {
            if (a.val == 4)
                print_glue(v, v->last_skip, false);
            else if (a.val == 6 || a.val == 9 || a.val == 10 || (a.val >= 15 && a.val <= 20))
                points(v, internal(v, a.val));
            else
                decimal(v, internal(v, a.val));
            break;
        }
        if (a.op == Constant) {
            decimal(v, a.val);
            break;
        }
        if (a.op == FontParam) {
            int x = *font_param(v, a);
            if (a.val)
                decimal(v, x);
            else
                points(v, x);
            break;
        }
        if (a.op == BoxDim) {
            points(v, box_at(v, BOXES + bounded(v, 32768)).dim[a.val]);
            break;
        }
        if (a.op == SelectFont) {
            back(v, v->font[a.val].cs | (mode == FULL ? LITERAL : 0));
            return;
        }
        if (a.op == Font || a.op == Family) {
            T id =
                a.op == Font ? v->im->eq[CURRENT_FONT].val : v->im->eq[FAMILY + a.val + bounded(v, 16)].val;
            back(v, v->font[id].cs | (mode == FULL ? LITERAL : 0));
            return;
        }
        T k = reg(v, a);
        int value = v->im->eq[k].val;
        if (k >= TPARAM) {
            list(v, value, mode == FULL);
            return;
        }
        if (k >= GPARAM) {
            print_glue(v, glue_at(v, k), k >= MUPARAM);
        } else if (k >= DPARAM)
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
    case MarkValue:
        expand_mark(v, e.val);
        break;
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
    case Endinput:
        for (T i = v->top; i; i--)
            if (v->stack[i - 1].src) {
                Frame *f = &v->stack[i - 1];
                if (f->pos > f->end) f->pos = f->end + 1;
                f->next = f->end;
                break;
            }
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
        branch(v, a.op, a.val, true);
        break;
    }
    default:
        if (e.op >= If)
            branch(v, e.op, e.val, false);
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
        if (e.op >= Else && e.op <= Fi && v->ncond && !v->cond[v->ncond - 1]) {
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

// The stock LaTeX everyjob hook expands the timestamp into a constant.
// Treat the first exact copy as storage until its binding is consulted.
// A second expansion or any lookup (including let and ifx) pins the clock.
static void startup_date(VM *v, T key, T id) {
    static const char name[] = "c_sys_timestamp_str";
    Image *m = v->im;
    if (v->depth || m->length[key] != sizeof name - 1 ||
        memcmp(m->name + m->offset[key], name, sizeof name - 1)) return;
    T *body = m->pool + id;
    if (body[1] || body[0] != strlen(v->timestamp)) return;
    for (T i = 0; i < body[0]; i++)
        if (body[i + 2] != other(v->timestamp[i])) return;
    v->startup_stamp = key + CS;
    v->startup_body = id;
    v->observed_clock &= ~CVM_CREATION_DATE;
}

// A format can repeatedly expand the same small, character-only argument.
// Validate the complete reachable macro graph, including skipped branches.
// Only primitives determined by these tokens and bindings are eligible.
static bool pure_expansion(const Image *m, Expansion *e, const T *p, T n) {
    T left = 1024;
    e->count = 1;
    e->bindings[0] = (Save){ESC, m->eq[ESC]};
    for (T next = 1;;) {
        if (n > left) return false;
        left -= n;
        for (T i = 0; i < n; i++) {
            if (p[i] < CS) continue;
            T k = p[i] - CS;
            // Spelling a one-byte control sequence can also read its current catcode.
            if (k >= m->count || m->length[k] == 1) return false;
            T j = 1;
            while (j < e->count && e->bindings[j].key != k) j++;
            if (j < e->count) continue;
            if (j == MEMO_KEYS) return false;
            Eq a = m->eq[k];
            switch (a.op) {
            case Macro: case Expandafter: case Relax: case Constant: case Roman:
            case Unexpanded: case Detokenize: case String: case If: case Iftrue:
            case Iffalse: case Else: case Fi:
                break;
            default:
                return false;
            }
            e->bindings[e->count++] = (Save){k, a};
        }
        while (next < e->count && e->bindings[next].old.op != Macro) next++;
        if (next == e->count) return true;
        const T *q = m->pool + e->bindings[next++].old.val;
        p = q + 2;
        n = *q;
    }
}

static Expansion *definition_memo(VM *v, Frame *f) {
    // A pending conditional can make next() synthesize CS + 256 even
    // when the input contains no explicit reference to that binding.
    if (v->im->eq[256].op != Relax) return NULL;
    if (!f->params || !f->n || f->n > 16 || cat(f->p[f->n - 1]) != 2) return NULL;
    T param = 0;
    for (T i = 0; i < f->n; i++) {
        T t = f->p[i];
        if (t - ARG - 1 < 9) {
            if (param && param != t) return NULL;
            param = t;
        }
    }
    if (!param || param - ARG > f->params) return NULL;
    T b, a = argument_start(v, f, param, &b), n = b - a;
    if (n > MEMO_ARG) return NULL;
    T hash = n;
    for (T i = a; i < b; i++) {
        if (v->arg[i] >= ARG) return NULL;
        hash = hash * 31 + v->arg[i];
    }
    Expansion *e = &v->expansions[hash % MEMOS];
    // Parameter frames point into the immutable macro pool. Match the exact
    // suffix and argument, with at least the original stack and scratch space.
    if (e->body == f->p && e->len == n && v->top <= e->top && v->at <= e->at &&
        v->remaining >= e->cost && !memcmp(e->arg, v->arg + a, n * sizeof(T))) {
        T i = 0;
        while (i < e->count) {
            Save *s = &e->bindings[i];
            if (memcmp(&s->old, &v->im->eq[s->key], sizeof(Eq))) break;
            i++;
        }
        if (i == e->count) return e;
    }
    e->body = NULL;
    e->len = n;
    memcpy(e->arg, v->arg + a, n * sizeof(T));
    f->watched = true;
    return e;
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
    Expansion *memo = NULL;
    T top = v->top;
    Frame *f = top ? &v->stack[top - 1] : NULL;
    const T *body = f ? f->p : NULL;
    uint64_t before = v->remaining;
    // Only bootstrap jobs own a fresh pool without a page stream. A hit
    // still stores the definition and charges the entire original scan.
    if ((kind & 2) && !v->pages && v->im->pool == v->scratch && f && !v->nt && !v->nb && !v->rec &&
        !v->na && !v->ncond && !v->outer && !v->startup_stamp && v->restricted == 1) {
        memo = definition_memo(v, f);
        if (memo && memo->body) {
            charge(v, memo->cost);
            f->p += f->n;
            f->n = 0;
            T *p = v->im->pool + memo->result;
            v->nt = p[0];
            memcpy(v->tmp, p + 2, v->nt * sizeof(T));
            memo = NULL;
            goto done;
        }
    }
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
done:
    v->restricted--;
    if (brace) tmp(v, brace);
    T id = store(v, start, prefix);
    // A replacement frame clears watched even if it occupies the same slot.
    if (memo && v->top == top && f->watched && !f->n && !v->ncond && before - v->remaining >= 256 &&
        before - v->remaining <= UINT32_MAX && pure_expansion(v->im, memo, body, f->p - body)) {
        memo->top = top;
        memo->at = v->at;
        memo->result = id;
        memo->cost = before - v->remaining;
        memo->body = body;
    }
    if (!v->stack->line && v->creation_reads == 1 && !v->startup_stamp && v->host && v->host->clock)
        startup_date(v, key, id);
    set(v, key, (Eq){.op = Macro, .val = id, .flags = flags & ~GLOBAL}, (flags | kind) & GLOBAL);
}

#include "cvm_layout.h"

static void assign(VM *v, Eq e, T flags) {
    int defs = v->im->eq[PARAM].val;
    if (defs > 0) flags |= GLOBAL;
    if (defs < 0) {
        flags &= ~GLOBAL;
        if (e.op == Def) e.val &= ~1;
    }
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
    case Read: {
        T i = bounded(v, 16);
        if (!keyword(v, "to")) fail(v, BAD);
        T key = target(v), start = v->nt;
        CvmFile in = v->in[i];
        if (!in.data || v->eof[i]) fail(v, FILE_ERROR);
        int level = 0;
        do {
            size_t pos = v->cursor[i], end = pos;
            if (pos >= in.size) {
                if (level) fail(v, BAD);
                v->eof[i] = true;
                if ((unsigned)v->im->eq[EOL].val <= 255) tmp(v, v->im->par);
                break;
            }
            while (end < in.size && in.data[end] != 10 && in.data[end] != 13)
                end++;
            size_t j = end;
            if (j < in.size && in.data[j++] == 13 && j < in.size && in.data[j] == 10) j++;
            v->cursor[i] = j;
            if (e.val) {
                while (end > pos && in.data[end - 1] == ' ')
                    end--;
                for (; pos < end; pos++)
                    tmp(v, other(in.data[pos]));
                if ((unsigned)v->im->eq[EOL].val <= 255) tmp(v, other(v->im->eq[EOL].val));
            } else {
                source(v, in.data + pos, j - pos);
                Frame *f = &v->stack[v->top - 1];
                T t;
                while ((t = lex(v, f))) {
                    charge(v, 1);
                    if (cat(t) == 1) level++;
                    if (cat(t) == 2 && --level < 0) break;
                    tmp(v, t);
                }
                pop(v);
            }
        } while (level > 0);
        set(v, key, (Eq){.op = Macro, .val = store(v, start, 0)}, global);
        break;
    }
    case Font:
        load_font(v, global);
        break;
    case SelectFont:
        set(v, CURRENT_FONT, (Eq){.val = e.val}, global);
        break;
    case Family: {
        T k = FAMILY + e.val + bounded(v, 16);
        equals(v);
        set(v, k, (Eq){.val = font_id(v)}, global);
        break;
    }
    case FontParam: {
        int32_t *p = font_param(v, e);
        equals(v);
        *p = e.val ? number(v) : dimension(v);
        break;
    }
    case Parshape: {
        equals(v);
        T count = bounded(v, 32768), id = 0;
        if (count) {
            id = reserve_words(v, 1 + 2 * count);
            v->im->pool[id] = count;
            for (T i = 1; i <= 2 * count; i++)
                v->im->pool[id + i] = dimension(v);
        }
        set(v, SHAPE, (Eq){.val = id}, global);
        break;
    }
    case Setbox: {
        T k = BOXES + bounded(v, 32768);
        equals(v);
        if (v->layout) layout_box(v, scan_box(v), k, global, 0);
        else begin_box(v, meaning(v, skip(v)), k, global);
        break;
    }
    case BoxDim: {
        T k = BOXES + bounded(v, 32768);
        BoxSize b = box_at(v, k);
        equals(v);
        b.dim[e.val] = dimension(v);
        if (v->layout && b.kind) {
            CvmNode *p = duplicate(v, stored_box(v, k));
            p->w = b.dim[0];
            p->h = b.dim[1];
            p->d = b.dim[2];
            store_box(v, k, p, global);
        } else if (b.kind) set(v, k, (Eq){.val = record(v, &b, sizeof b)}, global);
        break;
    }
    case CharDef: {
        T key = target(v);
        set(v, key, (Eq){.op = Relax}, global);
        equals(v);
        T c = number(v);
        if (c > (e.val ? 32767u : 255u)) fail(v, BAD);
        set(v, key, (Eq){.op = Constant, .val = c, .flags = e.val}, global);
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
            if (k >= TPARAM || k < PARAM) fail(v, BAD);
            keyword(v, "by");
        } else
            equals(v);
        bool dim = k >= DPARAM && k < GPARAM;
        int64_t n;
        if (k >= TPARAM) {
            T t = skip(v);
            if (cat(t) == 1) {
                T start = v->nt;
                v->restricted++;
                balanced(v, true);
                v->restricted--;
                n = store(v, start, 0);
            } else {
                T from = reg(v, meaning(v, t));
                if (from < TPARAM || from >= SLOTS) fail(v, BAD);
                n = v->im->eq[from].val;
            }
        } else if (k >= GPARAM) {
            Glue g = math ? glue_math(v, glue_at(v, k), e.val, k >= MUPARAM) : glue(v, k >= MUPARAM);
            n = record(v, &g, sizeof g);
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
            if (k < LC && (uint64_t)n > 15) fail(v, BAD);
            if (k >= LC && k < SF && (uint64_t)n > 255) fail(v, BAD);
            if (dim && (n <= -1073741824 || n >= 1073741824)) fail(v, ARITH);
        }
        if (v->layout && (k == L_PREV || k == L_SPACE || k == L_GRAF || k == PARAM + 79)) v->im->eq[k].val = checked(v, n);
        else set(v, k, (Eq){.val = checked(v, n)}, global);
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
    if (v->layout) layout_close(v);
    while (v->ns > (mark >> 1)) {
        Save s = v->save[--v->ns];
        if (s.key == SLOTS)
            back(v, s.old.val);
        else if (v->im->eq[s.key].level == v->depth)
            v->im->eq[s.key] = s.old;
    }
    v->depth--;
    if (v->layout) layout_closed(v);
    else if (v->box_depth && v->boxes[v->box_depth - 1].level > v->depth) finish_box(v);
    v->rebuild = true;
}

static void message(VM *v, bool write) {
    if (write) {
        write_group(v, number(v));
        return;
    }
    T mark = v->nb;
    full_group(v, true);
    emit(v, v->buf + mark, v->nb - mark);
    v->nb = mark;
}

static inline bool fast_count(VM *v, Eq e) {
    if (!v->top || v->after || v->restricted) return false;
    Frame *f = &v->stack[v->top - 1];
    Cursor c = {f->p, f->n};
    T k;
    if (e.op == Register && e.val == COUNTS) {
        int32_t i;
        spaces(&c);
        if (!literal(v, &c, &i) || i >= 32768) return false;
        k = COUNTS + i;
    } else if (e.op == Alias && e.val >= COUNTS && e.val < DPARAM)
        k = e.val;
    else
        return false;
    spaces(&c);
    if (peek(c) == other('=')) step(&c);
    spaces(&c);
    int32_t n;
    T t = peek(c);
    if (t >= CS && t < CS + SYMBOLS && meaning(v, t).op == Numexpr && !meaning(v, t).val) {
        step(&c);
        commit(v, f, c);
        n = expr(v, 0);
    } else {
        if (!operand(v, &c, &n)) return false;
        commit(v, f, c);
    }
    set(v, k, (Eq){.val = n}, false);
    return true;
}

#include "cvm_checkpoint.h"

static void execute(VM *v) {
    static void *const jump[Ops] = {[Undefined] = &&unknown,
                                    [Character] = &&character,
                                    [Relax] = &&read,
                                    [Par] = &&paragraph_end,
                                    [Def] = &&assignment,
                                    [Let... CharDef] = &&assignment,
                                    [Constant] = &&constant,
                                    [Font... Math] = &&assignment,
                                    [ChangeCase... Unsupported] = &&extra,
                                    [Prefix] = &&prefix,
                                    [Begin] = &&begin,
                                    [EndGroup] = &&endgroup,
                                    [Aftergroup] = &&aftergroup,
                                    [Afterassignment] = &&afterassignment,
                                    [Message] = &&print,
                                    [Write] = &&print,
                                    [Immediate] = &&immediate,
                                    [End] = &&end,
                                    [Dump] = &&dump,
                                    [Macro] = &&call,
                                    [Expandafter... MarkValue] = &&expansion};
    T flags = 0, t;
    Eq e;
read:
    t = raw(v);
    if (!t) {
        if (v->layout) fail(v, BAD);
        goto end;
    }
    if (t & LITERAL) {
        if (t >= LITERAL + CS) goto read;
        t &= ~LITERAL;
    }
    e = meaning(v, t);
    v->last = t;
    goto *jump[e.op];
call:
    if (t == v->begin && !flags) checkpoint(v, t);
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
immediate:
    if (!v->layout) goto read;
    t = expanded(v);
    e = meaning(v, t);
    if (e.op == Write) {
        message(v, true);
        goto read;
    }
    if (e.op != Open || e.val < 2) {
        back(v, t);
        goto read;
    }
    v->layout->immediate = true;
extra:
    if (v->layout && layout_switch(v, t, e)) goto read;
    switch (e.op) {
    case Open: {
        T i = bounded(v, 16), n = 0;
        if (!(e.val & 1)) {
            equals(v);
            n = filename(v);
        }
        if (e.val < 2) {
            v->in[i] = e.val ? (CvmFile){} : lookup(v, v->buf + v->nb, n, ".tex");
            v->cursor[i] = 0;
            v->eof[i] = false;
        } else if (v->layout && !v->layout->immediate) {
            CvmNode *p = node(v, L_WHATSIT);
            p->io.stream = i;
            p->io.action = e.val == 2 ? L_OPEN : L_CLOSE;
            p->io.data = record(v, v->buf + v->nb, n);
            p->io.size = n;
            append_current(v, p);
        } else {
            if (v->layout) v->layout->immediate = false;
            output_stream(v, i, e.val == 2 ? 2 : 0, v->buf + v->nb, n);
        }
        break;
    }
    case Show: {
        T mark = v->nb;
        if (e.val) {
            T x = skip(v);
            Eq a = meaning(v, x);
            if (a.op == Alias || a.op == Register) {
                T k = reg(v, a);
                if (k >= TPARAM) {
                    T id = v->im->eq[k].val;
                    for (T j = 0; j < v->im->pool[id]; j++)
                        spell(v, v->im->pool[id + 2 + j], true, true);
                } else if (k >= GPARAM)
                    print_glue(v, glue_at(v, k), k >= MUPARAM);
                else if (k >= DPARAM)
                    points(v, v->im->eq[k].val);
                else
                    decimal(v, v->im->eq[k].val);
            } else {
                back(v, x);
                decimal(v, number(v));
            }
        } else {
            T x = need(v);
            spell(v, x, false, false);
            put(v, '=');
            describe(v, meaning(v, x));
        }
        put(v, '\n');
        emit(v, v->buf + mark, v->nb - mark);
        v->nb = mark;
        break;
    }
    case Interaction:
        set(v, PARAM + 66, (Eq){.val = e.val}, true);
        break;
    case IgnoreSpaces:
        back(v, skip(v));
        break;
    case Paragraph:
        if (v->layout) {
            start_paragraph(v, e.val);
            break;
        }
        if (!v->box_depth && !v->paragraph) {
            v->paragraph = true;
            v->last_box = e.val ? (BoxSize){.kind = 1, .dim = {v->im->eq[DPARAM + 16].val}} : (BoxSize){};
            list(v, v->im->eq[TPARAM + 4].val, false);
        }
        break;
    case ChangeCase: {
        group_start(v);
        T mark = v->nt;
        balanced(v, true);
        Frame *f = frame(v);
        f->n = v->nt - mark;
        T *p = allocate(v, f->n);
        f->p = p;
        for (T i = mark; i < v->nt; i++) {
            T x = v->tmp[i], c = v->im->eq[e.val + (x & 255)].val;
            *p++ = x < CS + 256 && c && c <= 255 ? (x & ~255u) | c : x;
        }
        v->nt = mark;
        break;
    }
    case Patterns: {
        if (e.val == 2 && v->layout) {
            glyph_to_unicode(v);
            break;
        }
        group_start(v);
        T start = v->nt;
        tmp(v, v->im->patterns);
        tmp(v, e.val);
        tmp(v, v->im->eq[PARAM + 12].val);
        T depth = 1;
        while (depth) {
            T u = expanded(v);
            if (cat(u) == 1) depth++;
            if (cat(u) == 2 && !--depth) break;
            if (u >= CS) fail(v, UNSUPPORTED);
            tmp(v, u);
        }
        if (e.val == 2) {
            tmp(v, SP);
            full_group(v, false);
        }
        v->im->patterns = store(v, start, 0);
        break;
    }
    case Unsupported:
        if (!v->layout) fail(v, UNSUPPORTED);
        layout_extra(v, e.val);
        break;
    case Box:
        if (v->layout) layout_box(v, e, 0, false, 0);
        else begin_box(v, e, 0, false);
        break;
    case Rule: {
        if (v->layout) {
            layout_rule(v, e.val);
            break;
        }
        BoxSize b = {};
        b.dim[e.val] = 26214;
        for (;;) {
            if (keyword(v, "width"))
                b.dim[0] = dimension(v);
            else if (keyword(v, "height"))
                b.dim[1] = dimension(v);
            else if (keyword(v, "depth"))
                b.dim[2] = dimension(v);
            else
                break;
        }
        add_box(v, b);
        break;
    }
    case Kern: {
        if (v->layout) {
            layout_kern(v, e.val);
            break;
        }
        if (e.val == 12) {
            if (v->last_type != 12) break;
            v->last_type = 0;
            if (v->box_depth && v->last_skip.width) {
                BoxSize delta = {};
                delta.dim[v->boxes[v->box_depth - 1].box.kind == 2] = -v->last_skip.width;
                add_box(v, delta);
            }
            v->last_skip = (Glue){};
            break;
        }
        if (e.val == 13) {
            if (v->last_type == 14) v->last_type = 0;
            v->last_penalty = 0;
            break;
        }
        if (e.val == 11) {
            v->last_type = 14;
            v->last_penalty = number(v);
            v->last_skip = (Glue){};
            break;
        }
        BoxSize b = {};
        v->last_penalty = 0;
        v->last_type = e.val ? 12 : 13;
        if (e.val >= 3) {
            v->last_skip =
                (Glue){.stretch = e.val >= 9 ? -65536 : 65536, .grow = e.val == 4 || e.val == 7 ? 2 : 1};
            if (e.val == 5 || e.val == 8) {
                v->last_skip.shrink = 65536;
                v->last_skip.reduce = 1;
            }
        } else if (e.val) {
            v->last_skip = glue(v, false);
            b.dim[e.val == 2] = v->last_skip.width;
        } else
            b.dim[0] = dimension(v);
        add_box(v, b);
        break;
    }
    case Errmessage:
        message(v, false);
        fail(v, BAD);
    default:
        fail(v, UNSUPPORTED);
    }
    goto read;
unknown:
    fail(v, UNDEFINED);
prefix:
    do {
        flags |= e.val;
        do
            e = meaning(v, skip(v));
        while (e.op == Relax);
    } while (e.op == Prefix);
assignment:
    if (!flags && !v->im->eq[PARAM].val) {
        if (e.op == Math && fast_math(v, e.val)) goto read;
        if ((e.op == Register || e.op == Alias) && fast_count(v, e)) goto read;
    }
    assign(v, e, flags);
    flags = 0;
    goto read;
constant:
    if (v->layout && v->math_mode && e.flags) {
        math_add(v, e.val, (CvmList){});
        goto read;
    }
    if (e.flags) fail(v, UNSUPPORTED);
    e.val = other(e.val);
    goto character;
paragraph_end:
    if (v->layout) end_paragraph(v);
    else if (!v->box_depth) {
        v->paragraph = false;
        v->last_type = 0;
    }
    goto read;
character:
    if (v->layout && v->math_mode && cat(e.val) == 1) {
        math_begin(v, true, false);
        goto read;
    }
    if (cat(e.val) == 1) goto begin;
    if (cat(e.val) == 2) goto endgroup;
    if (v->layout && cat(e.val) == 4) {
        end_cell(v, false, false);
        goto read;
    }
    if (v->layout && (cat(e.val) == 7 || cat(e.val) == 8)) {
        math_script(v, cat(e.val));
        goto read;
    }
    if (v->layout && cat(e.val) >= 6 && cat(e.val) <= 8) fail(v, UNSUPPORTED);
    if (v->layout && !horizontal(v) && !v->math_mode) {
        if (e.val != SP) {
            back(v, t);
            start_paragraph(v, true);
        }
        goto read;
    }
    if (cat(e.val) == 3 && v->layout) {
        if (!v->math_mode) {
            T u = next(v, NORMAL) & ~LITERAL;
            bool display = cat(u) == 3 && v->layout->nest->mode == L_PAR;
            if (!display) back(v, u);
            math_begin(v, false, display);
        } else {
            CvmNest *n = v->layout->nest;
            if (n->mode != L_FORMULA || v->depth != n->level) fail(v, BAD);
            if (n->formula->display && cat(expanded(v)) != 3) fail(v, BAD);
            close_group(v, false);
        }
        goto read;
    }
    if (cat(e.val) == 3) {
        if (!v->math_mode) {
            T u = next(v, NORMAL) & ~LITERAL;
            v->display = cat(u) == 3;
            if (!v->display) back(v, u);
            v->math_mode = true;
            list(v, v->im->eq[TPARAM + (v->display ? 6 : 5)].val, false);
        } else {
            if (v->display && cat(expanded(v)) != 3) fail(v, BAD);
            v->math_mode = v->display = false;
        }
        goto read;
    }
    if (v->layout) {
        if (e.val == SP) {
            if (!v->math_mode) layout_space(v, false);
        } else if (v->math_mode) math_char(v, e.val);
        else layout_character(v, e.val);
        goto read;
    }
    if (!v->math_mode && !v->paragraph && !v->box_depth && e.val != SP) {
        v->paragraph = true;
        v->last_box = (BoxSize){.kind = 1, .dim = {v->im->eq[DPARAM + 16].val}};
        T id = v->im->eq[TPARAM + 4].val;
        if (id) {
            back(v, t);
            list(v, id, false);
            goto read;
        }
    }
    if (v->box_depth) {
        T id = v->im->eq[CURRENT_FONT].val;
        const T *p = glyph(v, id, e.val & 255);
        if (e.val == SP)
            add_box(v, (BoxSize){.dim = {v->font[id].param[2]}});
        else if (p)
            add_box(v, (BoxSize){.dim = {p[0], p[1], p[2]}});
        goto read;
    }
    if (e.val != SP) {
        v->last_type = 1;
        v->last_box = (BoxSize){};
        v->last_skip = (Glue){};
        v->last_penalty = 0;
        Byte b = e.val;
        emit(v, &b, 1);
    }
    goto read;
begin:
    if (v->depth == DEPTH) fail(v, DEPTH_ERROR);
    v->group[v->depth++] = (v->ns << 1) | (e.op == Begin);
    goto read;
endgroup:
    if (v->layout && v->math_mode && v->layout->nest->mode == L_FORMULA && v->layout->nest->math_level == v->depth) fail(v, BAD);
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
    if (v->layout && e.op == Write) defer_write(v);
    else message(v, e.op == Write);
    goto read;
dump:
    if (v->layout) fail(v, UNSUPPORTED);
    v->dump = true;
end:
    if (v->layout && !layout_end(v, t)) goto read;
    if (v->layout) finish_controls(v);
    if (v->depth || v->ncond || v->math_mode) fail(v, BAD);
}

static void validate_list(VM *v, T id) {
    Image *m = v->im;
    if (id < v->data_start || id >= m->used || m->used - id < 2) fail(v, FORMAT);
    T bit = 1u << (id & 31);
    if (v->scratch[id >> 5] & bit) return;
    v->scratch[id >> 5] |= bit;
    T *p = m->pool + id, n = *p;
    if (n > m->used - id - 2 || p[1] > n) fail(v, FORMAT);
    for (T i = 0; i < n; i++) {
        T t = p[2 + i];
        if (!t || t == ARG || (t > ARG + 9 && t < CS) || t >= CS + m->count) fail(v, FORMAT);
    }
}

static void validate(VM *v, size_t len) {
    Image *m = v->im;
    if (m->magic != MAGIC || m->used < 1 || m->used > v->capacity || len < 4ull * m->used ||
        m->names > NAMES || m->count < 256 + sizeof prim / sizeof *prim || m->count > SYMBOLS ||
        m->par < CS || m->par >= CS + m->count)
        fail(v, FORMAT);
    for (T id = m->patterns; id;) {
        if (id < v->data_start || id >= m->used || m->used - id < 5 || m->pool[id] > m->used - id - 2 ||
            m->pool[id] < 3)
            fail(v, FORMAT);
        T next = m->pool[id + 2];
        if (next && next < id + 2 + m->pool[id]) fail(v, FORMAT);
        id = next;
    }
    for (T i = 0; i < m->count; i++) {
        Eq e = m->eq[i];
        if (e.level || e.val == INT_MIN) fail(v, FORMAT);
        if (e.op == Macro)
            validate_list(v, e.val);
        else if (e.op == Character) {
            if ((T)e.val >= ARG) fail(v, FORMAT);
        } else if (e.op == Alias) {
            if (e.val < EOL || e.val >= SLOTS || (e.val >= CURRENT_FONT && e.val < PARAM)) fail(v, FORMAT);
        } else if (e.op == Constant) {
            if ((T)e.val > 32767) fail(v, FORMAT);
        } else if (e.op == SelectFont) {
            if ((T)e.val > m->nfonts) fail(v, FORMAT);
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

typedef struct {
    T magic, used, names, count, par, nfonts, patterns, nregs;
} Header;
typedef struct {
    T length;
    Eq eq;
} Symbol;

static size_t image_size(Header h) {
    return sizeof h + 4ull * h.used + sizeof(Typeface) * (h.nfonts + 1ull) + sizeof(Symbol) * h.count +
           sizeof(Save) * h.nregs + h.names;
}
// Only references reachable at a top-level dump survive. An old pool index
// identifies a shared list, even when several control sequences alias it.
static T relocate(VM *v, T *from, T id, T words) {
    if (!id) return 0;
    T slot = (id * 2654435761u) & (TEMP - 1);
    while (v->forwarding[slot] && v->forwarding[slot] != id)
        slot = (slot + 1) & (TEMP - 1);
    if (!v->forwarding[slot]) {
        if (++v->relocations >= TEMP) fail(v, CAPACITY);
        v->forwarding[slot] = id;
        v->arg[slot] = record(v, from + id, words * 4);
    }
    return v->arg[slot];
}
static void compact(VM *v, Byte *dst, size_t cap) {
    Image *m = v->im;
    T *from = m->pool;
    if (!cap) fail(v, CAPACITY);
    if (from == (T *)(dst + sizeof(Header))) {
        memcpy(v->scratch, from, m->used * 4ull);
        from = v->scratch;
    }
    m->pool = (T *)(dst + sizeof(Header));
    v->capacity = cap > sizeof(Header) + POOL * 4ull ? POOL : (cap - sizeof(Header)) / 4;
    m->used = 1;
    m->pool[0] = 0;

    for (T i = 0; i < m->nfonts + 1; i++) {
        Typeface *f = &v->font[i];
        if (f->name) f->name = relocate(v, from, f->name, 1 + (from[f->name] + 3) / 4);
        f->metrics = relocate(v, from, f->metrics, 5 * (f->last + 1 - f->first));
        if (f->pages) {
            f->pages = relocate(v, from, f->pages, 1024);
            for (T j = 0; j < 1024; j++) {
                T *entry = m->pool + f->pages + j;
                *entry = relocate(v, from, *entry, 256);
            }
        }
    }
    for (T i = 0; i < SLOTS; i++) {
        Eq *e = m->eq + i;
        T id = e->val;
        if (!id) continue;
        if ((i < m->count && e->op == Macro) || i >= TPARAM)
            e->val = relocate(v, from, id, 2 + from[id]);
        else if (i == SHAPE)
            e->val = relocate(v, from, id, 1 + 2 * from[id]);
        else if (i >= BOXES && i < SHAPE)
            e->val = relocate(v, from, id, sizeof(BoxSize) / 4);
        else if (i >= GPARAM && i < TPARAM)
            e->val = relocate(v, from, id, sizeof(Glue) / 4);
    }
    T *link = &m->patterns;
    while (*link) {
        *link = relocate(v, from, *link, 2 + from[*link]);
        link = m->pool + *link + 2;
    }
}
static size_t freeze(VM *v, Byte *dst, size_t cap) {
    compact(v, dst, cap);
    Image *m = v->im;
    Header h = {MAGIC, m->used, m->names, m->count, m->par, m->nfonts, m->patterns, 0};
    for (T i = CAT; i < SLOTS; i++)
        h.nregs += m->eq[i].val != 0;
    size_t len = image_size(h);
    if (len > cap) fail(v, CAPACITY);
    memcpy(dst, &h, sizeof h);
    Byte *p = (Byte *)(m->pool + h.used);
    memcpy(p, v->font, (h.nfonts + 1) * sizeof(Typeface));
    p += (h.nfonts + 1) * sizeof(Typeface);
    for (T i = 0; i < h.count; i++) {
        Symbol sym = {m->length[i], m->eq[i]};
        memcpy(p, &sym, sizeof sym);
        p += sizeof sym;
    }
    for (T i = CAT; i < SLOTS; i++)
        if (m->eq[i].val) {
            Save s = {i, m->eq[i]};
            memcpy(p, &s, sizeof s);
            p += sizeof s;
        }
    memcpy(p, m->name, h.names);
    return len;
}
static void thaw(VM *v, const Byte *src, size_t len) {
    Image *m = v->im;
    Header h;
    if (len < sizeof h) fail(v, FORMAT);
    memcpy(&h, src, sizeof h);
    if (h.magic != MAGIC || !h.used || h.used > v->capacity || h.nfonts >= FONTS || h.count < 256 ||
        h.count > SYMBOLS || h.names > NAMES || h.nregs > SLOTS - CAT || image_size(h) != len)
        fail(v, FORMAT);
    if (m->pool[0]) fail(v, FORMAT);
    m->magic = h.magic;
    m->used = h.used;
    m->par = h.par;
    m->nfonts = h.nfonts;
    m->patterns = h.patterns;
    const Byte *p = (const Byte *)(m->pool + h.used);
    memcpy(v->font, p, (h.nfonts + 1) * sizeof(Typeface));
    p += (h.nfonts + 1) * sizeof(Typeface);
    // Font parameter pages are writable. They must occupy a disjoint
    // canonical prefix so a malformed page cannot overwrite macro tokens.
    T cursor = 1;
    for (T i = 0; i <= h.nfonts; i++) {
        Typeface *f = &v->font[i];
        if (f->cs < CS || f->cs >= CS + h.count || f->first > f->last + 1 || f->last > 255) fail(v, FORMAT);
        if (!i && (f->name || f->metrics)) fail(v, FORMAT);
        if (i) {
            if (f->name != cursor || cursor >= h.used || m->pool[cursor] > 4095) fail(v, FORMAT);
            cursor += 1 + (m->pool[cursor] + 3) / 4;
            if (f->metrics != cursor) fail(v, FORMAT);
            cursor += 5 * (f->last + 1 - f->first);
            if (cursor > h.used) fail(v, FORMAT);
        }
        if (f->pages) {
            if (f->pages != cursor || h.used - cursor < 1024) fail(v, FORMAT);
            cursor += 1024;
            for (T j = 0; j < 1024; j++) {
                T offset = m->pool[f->pages + j];
                if (offset) {
                    if (offset != cursor || h.used - cursor < 256) fail(v, FORMAT);
                    cursor += 256;
                }
            }
        }
    }
    v->data_start = cursor;
    const Byte *names = src + len - h.names;
    m->count = 256;
    for (T i = 0; i < h.count; i++) {
        Symbol s;
        memcpy(&s, p, sizeof s);
        p += sizeof s;
        if (s.length > h.names - m->names ||
            (i < 256 ? s.length != 0 : intern(v, names + m->names, s.length, true) != CS + i))
            fail(v, FORMAT);
        m->eq[i] = s.eq;
        if (s.eq.flags & OUTER) v->outer = true;
    }
    if (m->names != h.names) fail(v, FORMAT);
    for (T i = 0; i < h.nregs; i++) {
        Save s;
        memcpy(&s, p, sizeof s);
        p += sizeof s;
        T k = s.key, x = s.old.val;
        if (k < CAT || k >= SLOTS || s.old.op || s.old.level || m->eq[k].val) fail(v, FORMAT);
        if (x == 0x80000000u || (k < LC && x > 15)) fail(v, FORMAT);
        if (k >= CURRENT_FONT && k < BOXES && x > h.nfonts) fail(v, FORMAT);
        if (k >= TPARAM && x) validate_list(v, x);
        if (k == SHAPE && (x < v->data_start || x >= h.used || m->pool[x] > (h.used - x - 1) / 2))
            fail(v, FORMAT);
        if ((k >= BOXES && k < SHAPE) || (k >= GPARAM && k < TPARAM)) {
            if (x < v->data_start || x >= h.used || h.used - x < (k < PARAM ? 4u : 5u)) fail(v, FORMAT);
            for (T j = 0; j < (k < PARAM ? 3u : 5u); j++)
                if (m->pool[x + j] == 0x80000000u) fail(v, FORMAT);
        }
        m->eq[k] = s.old;
    }
    validate(v, len);
}

uint32_t latech_accel_cvm_pages_host(const Byte *src, size_t n, const Byte *files, size_t files_len, Byte *out,
                               size_t out_max, Byte *image, size_t size, uint64_t load, uint64_t limit,
                               uint64_t *stats, size_t count, const CvmHost *host, CvmPageStream *pages) {
    if (host && (!host->lookup || !host->jobname)) return BAD;
    if (count < 3 || load > size || n > UINT32_MAX || files_len > UINT32_MAX) return BAD;
    if (size && (size < sizeof(Header) + 4 || ((uintptr_t)image % 4))) return CAPACITY;
    size_t mapped = sizeof(VM) + sizeof(Image) + 4ull * POOL;
    VM *v = mmap(NULL, mapped, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (v == MAP_FAILED) return CAPACITY;
    v->host = host;
    size_t page_start = pages ? pages->len : 0;
    v->pages = pages;
    v->im = (Image *)(v + 1);
    v->scratch = (T *)(v->im + 1);
    v->im->pool = load ? (T *)(image + sizeof(Header)) : v->scratch;
    v->capacity = !load || size >= sizeof(Header) + 4ull * POOL ? POOL : (size - sizeof(Header)) / 4;
    v->files = files;
    v->files_len = files_len;
    v->out = out;
    v->out_max = out_max;
    v->remaining = limit;
    v->simd = latech_accel_available();
    stats[1] = 0;
    if (setjmp(v->quit) == 0) {
        bool resume = pages && host && host->resume;
        if (resume) resume_preamble(v, src, n);
        else if (load) thaw(v, image, load);
        else init(v);
        if (host && host->clock) {
            memcpy(v->timestamp, host->clock->timestamp, sizeof v->timestamp);
            // Restore untouched registers from the new job. An observed
            // register may contain a value assigned by the preamble.
            for (unsigned i = 0; i < CVM_CLOCK_FIELDS; i++)
                if (!(host->observed_clock & (1u << i))) v->im->eq[PARAM + 5 + i].val = host->clock->registers[i];
        } else if (!resume) {
            time_t now = time(NULL);
            struct tm date;
            if (gmtime_r(&now, &date)) strftime(v->timestamp, sizeof v->timestamp, "D:%Y%m%d%H%M%SZ", &date);
            if (localtime_r(&now, &date)) {
                v->im->eq[PARAM + 5].val = date.tm_hour * 60 + date.tm_min;
                v->im->eq[PARAM + 6].val = date.tm_mday;
                v->im->eq[PARAM + 7].val = date.tm_mon + 1;
                v->im->eq[PARAM + 8].val = date.tm_year + 1900;
            }
        }
        if (!resume) {
            if (pages) layout_init(v, load != 0);
            source(v, src, n);
            if (load) list(v, v->im->eq[TPARAM].val, false);
            if (pages && host && host->capture) v->begin = intern(v, (const Byte *)"begin", 5, false);
        }
        execute(v);
        if (v->dump) stats[1] = freeze(v, image, size);
    }
    int err = v->error;
    if (err && pages) pages->len = page_start;
    stats[0] = v->out_len;
    stats[2] = limit - v->remaining;
    layout_free(v->layout);
    cvm_shaping_free(v);
    munmap(v, mapped);
    return err;
}
uint32_t latech_accel_cvm_host(const Byte *src, size_t n, const Byte *files, size_t files_len, Byte *out,
                               size_t out_max, Byte *image, size_t size, uint64_t load, uint64_t limit,
                               uint64_t *stats, size_t count, const CvmHost *host) {
    return latech_accel_cvm_pages_host(src, n, files, files_len, out, out_max, image, size, load, limit,
                                        stats, count, host, NULL);
}
uint32_t latech_accel_cvm(const Byte *src, size_t n, const Byte *files, size_t files_len, Byte *out,
                          size_t out_max, Byte *image, size_t size, uint64_t load, uint64_t limit,
                          uint64_t *stats, size_t count) {
    return latech_accel_cvm_host(src, n, files, files_len, out, out_max, image, size, load, limit, stats,
                                 count, NULL);
}

#include "cvm_page_ffi.h"
