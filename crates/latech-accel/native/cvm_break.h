#pragma once
#include <stdint.h>
#include <stdlib.h>

enum { CVM_BOX, CVM_GLUE, CVM_KERN, CVM_PENALTY, CVM_HYPHEN, CVM_MATH_GLUE, CVM_EXPLICIT_HYPHEN };
typedef struct {
    int kind;
    int32_t width, stretch, shrink, grow, reduce, penalty;
    int32_t left, right;
    int64_t expand, contract;
    int steps_up, steps_down;
} CvmItem;

typedef struct {
    int64_t width, stretch[4], shrink, expand, contract;
} CvmWidths;

enum { CVM_VERY_LOOSE, CVM_LOOSE, CVM_DECENT, CVM_TIGHT };
enum { CVM_AWFUL_BAD = 0x3fffffff };

typedef struct {
    int64_t cost;
    size_t previous, link;
    int end, start, lines, fitness;
} CvmBreak;

static int cvm_badness(int64_t t, int64_t s) {
    if (!t) return 0;
    if (s <= 0) return 10000;
    // TeX switches divisions at these limits. A wider multiply changes rounding.
    int64_t r = t <= 7230584 ? t * 297 / s : s >= 1663497 ? t / (s / 297) : t;
    return r > 1290 ? 10000 : (int)((r * r * r + 131072) / 262144);
}

static int cvm_break_fit(CvmWidths end, CvmWidths start, int64_t width, int *fitness) {
    int64_t delta = width - (end.width - start.width);
    if (delta > 0) {
        bool infinite = end.stretch[1] != start.stretch[1] || end.stretch[2] != start.stretch[2] ||
                        end.stretch[3] != start.stretch[3];
        int b = infinite ? 0 : cvm_badness(delta, end.stretch[0] - start.stretch[0]);
        *fitness = b > 99 ? CVM_VERY_LOOSE : b > 12 ? CVM_LOOSE : CVM_DECENT;
        return b;
    }
    int64_t shrink = end.shrink - start.shrink;
    int b = -delta > shrink ? 10001 : cvm_badness(-delta, shrink);
    *fitness = b > 12 ? CVM_TIGHT : CVM_DECENT;
    return b;
}

static int64_t cvm_break_demerits(const Eq *p, int badness, int fitness, int previous,
                                  int64_t penalty, bool flagged, bool hyphen, bool last) {
    int64_t base = (int64_t)p[18].val + badness;
    int64_t cost = llabs(base) >= 10000 ? 100000000 : base * base;
    if (penalty > 0) cost += penalty * penalty;
    else if (penalty > -10000) cost -= penalty * penalty;
    if (flagged && (hyphen || last)) cost += p[last ? 33 : 32].val;
    if (abs(fitness - previous) > 1) cost += p[34].val;
    return cost;
}

static int64_t cvm_break_width(VM *v, const T *shape, int line) {
    if (shape) return (int32_t)shape[2 * ((T)line < *shape ? (T)line : *shape)];
    int64_t width = v->im->eq[DPARAM + 3].val;
    int64_t after = v->im->eq[PARAM + 11].val;
    if (after < 0 ? line <= -after : line > after)
        width -= llabs(v->im->eq[DPARAM + 17].val);
    return width;
}

static bool cvm_discardable(int kind) {
    return kind == CVM_GLUE || kind == CVM_MATH_GLUE || kind == CVM_KERN || kind == CVM_PENALTY;
}
static bool cvm_hyphen_break(int kind) {
    return kind == CVM_HYPHEN || kind == CVM_EXPLICIT_HYPHEN;
}

static int cvm_break_pass(VM *v, const CvmItem *items, int n, int *ends, const CvmWidths *prefix,
                          CvmWidths margin, int threshold, bool automatic, bool final) {
    const Eq *p = v->im->eq + PARAM;
    const T *shape = v->im->eq[SHAPE].val ? v->im->pool + v->im->eq[SHAPE].val : NULL;
    int looseness = p[35].val;
    int64_t special = shape ? (int64_t)*shape - 1 : v->im->eq[DPARAM + 17].val ? llabs(p[11].val) : 0;
    if (threshold > 10000) threshold = 10000;

    // Index zero heads the active list. Previous links survive retirement.
    size_t capacity = 32, used = 2;
    CvmBreak *a = malloc(capacity * sizeof *a);
    if (!a) return -1;
    a[0].link = 1;
    a[1] = (CvmBreak){.end = -1, .fitness = CVM_DECENT};
    int next = 0, count = 0, up = 0, down = 0;
    if (p[67].val > 1)
        for (int i = 0; i < n; i++) {
            if (items[i].steps_up) up = items[i].steps_up;
            if (items[i].steps_down) down = items[i].steps_down;
        }
    for (int i = 0;; i++) {
        bool last = i == n;
        bool hyphen = !last && cvm_hyphen_break(items[i].kind);
        int penalty = -10000;
        if (!last) {
            switch (items[i].kind) {
            case CVM_GLUE:
                if (!i || cvm_discardable(items[i - 1].kind)) continue;
                penalty = 0;
                break;
            case CVM_KERN:
                if (i + 1 == n || items[i + 1].kind != CVM_GLUE) continue;
                penalty = 0;
                break;
            case CVM_HYPHEN:
                if (!automatic) continue;
                penalty = items[i].penalty ? items[i].penalty : p[19].val;
                break;
            case CVM_EXPLICIT_HYPHEN:
                penalty = p[20].val;
                break;
            case CVM_PENALTY:
                penalty = items[i].penalty;
                break;
            default:
                continue;
            }
            if (penalty >= 10000) continue;
            if (next <= i) next = i + 1;
            while (next < n && cvm_discardable(items[next].kind)) next++;
        }
        CvmWidths end = prefix[i];
        end.width += margin.width + (hyphen ? items[i].width : 0);
        end.shrink += margin.shrink;
        for (int k = 0; k < 4; k++) end.stretch[k] += margin.stretch[k];

        size_t cursor = a[0].link, tail = 0;
        while (cursor) {
            int lines = a[cursor].lines;
            // Paths compete as soon as every following line has the same width.
            bool merge = !looseness && lines + 1 >= special;
            size_t via[4] = {};
            int64_t costs[4] = {}, minimum = CVM_AWFUL_BAD;
            do {
                size_t id = cursor;
                CvmBreak from = a[id];
                cursor = from.link;
                if (from.start > i) {
                    a[tail].link = id;
                    tail = id;
                    continue;
                }
                int64_t width = cvm_break_width(v, shape, from.lines + 1);
                if (p[68].val > 1 && i > from.start) {
                    width += items[from.start].left;
                    width += hyphen ? items[i].right : items[i - 1].right;
                }
                if (up || down) {
                    CvmWidths begin = prefix[from.start];
                    int64_t delta = width - end.width + begin.width;
                    int64_t available = delta > 0 ? end.expand - begin.expand : end.contract - begin.contract;
                    int steps = delta > 0 ? up : down;
                    if (steps && available > 0 && delta) {
                        int64_t residual = available > llabs(delta) ? available / steps / 2 : llabs(delta) - available;
                        width += (delta < 0 ? -residual : residual) - delta;
                    }
                }
                int fitness;
                int b = cvm_break_fit(end, prefix[from.start], width, &fitness);
                bool retire = b > 10000 || penalty <= -10000;
                bool rescue = final && retire && !tail && !cursor && minimum == CVM_AWFUL_BAD;
                if (!retire) {
                    a[tail].link = id;
                    tail = id;
                }
                if (!rescue && b > threshold) continue;
                bool flagged = from.end >= 0 && cvm_hyphen_break(items[from.end].kind);
                int64_t cost = from.cost;
                if (!rescue)
                    cost += cvm_break_demerits(p, b, fitness, from.fitness, penalty, flagged, hyphen, last);
                if (cost >= CVM_AWFUL_BAD) continue;
                if (!via[fitness] || cost <= costs[fitness]) {
                    via[fitness] = id;
                    costs[fitness] = cost;
                    if (cost < minimum) minimum = cost;
                }
            } while (cursor && (merge || a[cursor].lines == lines));

            for (int fit = 0; fit < 4; fit++) {
                if (!via[fit] || costs[fit] - minimum > llabs(p[34].val)) continue;
                if (used == capacity) {
                    if (capacity > SIZE_MAX / 2 / sizeof *a) goto oom;
                    capacity *= 2;
                    CvmBreak *grown = realloc(a, capacity * sizeof *a);
                    if (!grown) goto oom;
                    a = grown;
                }
                a[used] = (CvmBreak){.cost = costs[fit], .previous = via[fit], .end = i, .start = next,
                                     .lines = a[via[fit]].lines + 1, .fitness = fit};
                a[tail].link = used;
                tail = used++;
            }
        }
        a[tail].link = 0;
        if (!tail) goto done;
        if (last) break;
    }

    size_t best = a[0].link;
    for (size_t j = a[best].link; j; j = a[j].link)
        if (a[j].cost < a[best].cost) best = j;
    if (looseness) {
        int optimum = a[best].lines, actual = 0;
        for (size_t j = a[0].link; j; j = a[j].link) {
            int delta = a[j].lines - optimum;
            if ((delta < actual && looseness <= delta) || (delta > actual && looseness >= delta) ||
                (delta == actual && a[j].cost < a[best].cost)) {
                best = j;
                actual = delta;
            }
        }
        if (!final && actual != looseness) goto done;
    }
    count = a[best].lines;
    for (int i = count; i; best = a[best].previous) ends[--i] = a[best].end;
done:
    free(a);
    return count;
oom:
    free(a);
    return -1;
}

// A break excludes its item and drops subsequent glue, penalties and kerns.
// The implicit forced break at n includes all remaining items. ends has n + 1 slots.
static int cvm_break_lines(VM *v, const CvmItem *items, int n, int *ends) {
    if (n < 0 || (size_t)n + 1 > SIZE_MAX / sizeof(CvmWidths)) return -1;
    CvmWidths *prefix = malloc(((size_t)n + 1) * sizeof *prefix);
    if (!prefix) return -1;
    prefix[0] = (CvmWidths){};
    for (int i = 0; i < n; i++) {
        CvmItem item = items[i];
        CvmWidths w = prefix[i];
        if (item.kind != CVM_HYPHEN && item.kind != CVM_PENALTY) w.width += item.width;
        w.expand += item.expand;
        w.contract += item.contract;
        if (item.kind == CVM_GLUE || item.kind == CVM_MATH_GLUE) {
            w.stretch[item.grow & 3] += item.stretch;
            w.shrink += item.shrink;
        }
        prefix[i + 1] = w;
    }
    CvmWidths margin = {};
    for (int k = 7; k <= 8; k++) {
        Glue skip = glue_at(v, GPARAM + k);
        margin.width += skip.width;
        margin.stretch[skip.grow & 3] += skip.stretch;
        margin.shrink += skip.shrink;
    }
    int pre = v->im->eq[PARAM + 15].val, tolerance = v->im->eq[PARAM + 9].val;
    int emergency = v->im->eq[DPARAM + 25].val;
    int count = 0;
    if (pre >= 0) count = cvm_break_pass(v, items, n, ends, prefix, margin, pre, false, false);
    if (!count) count = cvm_break_pass(v, items, n, ends, prefix, margin, tolerance, true, emergency <= 0);
    if (!count && emergency > 0) {
        margin.stretch[0] += emergency;
        count = cvm_break_pass(v, items, n, ends, prefix, margin, tolerance, true, true);
    }
    free(prefix);
    return count;
}
