#!/usr/bin/env python3
"""Local, dependency-free execution contracts; never equate scanning with compilation."""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import signal
import struct
import subprocess
import sys
import time
from typing import NamedTuple
import zlib

ROOT = Path(__file__).resolve().parents[1]
BAD = {"FAIL", "ERROR", "TIMEOUT", "LIMIT"}
MAX_LOG = 32 * 1024 * 1024
ADAPTER_FIELDS = {"profile", "workspace", "init", "expect", "reference", "purpose", "managed_outputs", "include_dirs", "max_tokens", "extra_files", "l3build"}
EXPL3_PLAIN_CASE = ("latex3", "l3kernel/testfiles-plain/m3plain002.lvt")
EXPL3_PLAIN_ERROR = "! expl3 Error: Loading attempted inside a group!."
LATEX2E_ENVIRONMENT = {"max_print_line": "9999", "error_line": "79", "half_error_line": "50",
                       "SOURCE_DATE_EPOCH": "1463734800", "FORCE_SOURCE_DATE": "1",
                       "openout_any": "p"}
LATEX2E_METRICS = (
    "public/cm", "public/latex-fonts", "public/knuth-lib",
    "public/amsfonts/cmextra", "public/amsfonts/dummy",
    "public/amsfonts/euler", "jknappen/ec",
)
LATEX2E_XPARSE_TREE = ("texmf/tex/latex/l3packages/xparse", ("*",))
LATEX2E_GRAPHICS_DEF_TREE = ("texmf/tex/latex/graphics-def", ("*.def",))


class Latex2eCase(NamedTuple):
    managed_outputs: tuple[str, ...] = ()
    typeset: bool = False
    diagnostics: bool = False
    compare_final_pass: bool = False
    pdf_output: bool = False


BASE_INSTALL_PATTERNS = (
    "*.cfg", "*.clo", "*.cls", "*.def", "*.dfu", "*.fd", "*.ltx", "*.lua", "*.sty",
    "checkencodingsubset.tex", "docstrip.tex", "idx.tex", "lablst.tex", "lppl.tex",
    "ltluatex.tex", "ltxcheck.tex", "nfssfont.tex", "sample2e.tex", "small2e.tex",
    "testpage.tex", "glyphtounicode-cmex.tex",
)
FIRSTAID_INSTALL_PATTERNS = ("*.ltx", "*.sty", "*.tex")
L3KERNEL_TEST_PATTERNS = (
    "expl3.lua", "expl3.ltx", "*.cls", "*.sty", "*.tex",
    "l3backend-*.def", "l3debug.def", "l3str-*.def", "l3backend*.lua", "l3names.def",
)


class Latex2ePackage(NamedTuple):
    source_patterns: tuple[str, ...]
    drivers: tuple[str, ...]
    generated_files: tuple[str, ...]
    metric_dirs: tuple[str, ...]
    module: str | None = None
    generated_patterns: tuple[str, ...] = ()
    extra_sources: tuple[tuple[str, tuple[str, ...]], ...] = ()


LATEX2E_SUPPORT_PATTERNS = ("*.cfg", "*.sty", "*.tex", "*.fd", "*.lua", "*.txt", "*.icc", "*.mkii")
LATEX2E_ALTERNATE_SUPPORT_PATTERNS = (
    "color.cfg", "etex.sty", "graphics.cfg", "test209.tex", "test2e.tex",
    "regression-test.tex", "lipsum.ltd.tex", "lipsum.sty", "*.fd", "*.txt",
    "load-unicode-xetex-classes.tex", "lualibs*.lua", "fontloader*.lua",
    "luaotfload*.lua", "fixup_mathaxis.lua",
)
LATEXLAB_SUPPORT_TREES = (
    ("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
    ("support", ("supp-pdf.mkii",)),
    ("texmf/tex/latex/tagpdf", ("*",)),
    ("texmf/tex/latex/pdfmanagement", ("*",)),
    ("texmf/tex/latex/mwe", ("*",)),
)


class Latex2eSuite(NamedTuple):
    module: str
    cases: dict[str, Latex2eCase]
    package: Latex2ePackage | None = None
    upstream: str = "latex2e"
    checkruns: int = 2
    testfiles: str = "testfiles"
    config: str | None = None
    support_trees: tuple[tuple[str, tuple[str, ...]], ...] | None = None

    @property
    def configuration(self):
        prefix = f"{self.module}/" if self.module else ""
        if self.upstream == "l3build":
            configuration = f"{prefix}build.lua"
        else:
            configuration = f"{prefix}build.lua + build-config.lua"
        if self.config:
            configuration += f" + {prefix}{self.config}"
        if self.upstream == "latex3":
            configuration += " (DVI source-format replay)"
        return configuration

    def review(self, source):
        prefix = f"{self.module}/" if self.module else ""
        if source.parent.as_posix() == f"{prefix}{self.testfiles}":
            return self.cases.get(source.name)
        return None


AMSMATH_DOCSTRIP_MODULES = ("amsbsy", "amscd", "amsgen", "amsmath", "amsopn", "amstext", "amsxtra")
AMSMATH_PACKAGE = Latex2ePackage(
    ("*.dtx", "*.ins", "amstex.sty", "amsmath-2018-12-01.sty"),
    tuple(f"{module}.ins" for module in AMSMATH_DOCSTRIP_MODULES),
    tuple(f"{module}.sty" for module in AMSMATH_DOCSTRIP_MODULES),
    ("public/amsfonts/cmextra",),
    module="required/amsmath",
)
TOOLS_PACKAGE = Latex2ePackage(
    ("*.dtx", "*.ins", "*.tex", "*-????-??-??.sty"),
    ("tools.ins",),
    (
        "afterpage.sty", "array.sty", "bm.sty", "calc.sty", "dcolumn.sty",
        "delarray.sty", "e.tex", "enumerate.sty", "fontsmpl.sty", "fontsmpl.tex",
        "ftnright.sty", "h.tex", "hhline.sty", "indentfirst.sty", "l3sys-query.sty",
        "layout.sty", "longtable.sty", "multicol.sty", "q.tex", "r.tex",
        "rawfonts.sty", "rename-to-empty-base.tex", "s.tex", "shellesc.sty",
        "showkeys.sty", "somedefs.sty", "tabularx.sty", "thb.sty", "thcb.sty",
        "thc.sty", "theorem.sty", "thm.sty", "thmb.sty", "thp.sty", "trace.sty",
        "varioref.sty", "verbatim.sty", "verbtest.tex", "x.tex", "xr.sty", "xspace.sty",
    ),
    (),
    module="required/tools",
)
CYRILLIC_PACKAGE = Latex2ePackage(
    ("*.dtx", "*.fdd", "*.ins"),
    ("cyrlatex.ins",),
    (),
    (),
    module="required/cyrillic",
    generated_patterns=("*.def", "*.fd", "*.sty", "*.tex"),
)
GRAPHICS_PACKAGE = Latex2ePackage(
    ("*.dtx", "*.ins", "*-????-??-??.sty", "*.tex"),
    ("graphics.ins", "graphics-drivers.ins"),
    (
        "graphics.sty", "color.sty", "graphicx.sty", "trig.sty", "keyval.sty",
        "epsfig.sty", "lscape.sty", "rotating.sty", "mathcolor.ltx", "dvipdf.def",
        "dvipsnam.def", "dvipsone.def", "dviwin.def", "emtex.def", "pctex32.def",
        "pctexhp.def", "pctexps.def", "pctexwin.def", "tcidvi.def", "truetex.def",
    ),
    (),
    module="required/graphics",
)
FIRSTAID_DEPENDENCY_PACKAGE = Latex2ePackage(
    AMSMATH_PACKAGE.source_patterns,
    (*AMSMATH_PACKAGE.drivers, *TOOLS_PACKAGE.drivers),
    (*AMSMATH_PACKAGE.generated_files, *TOOLS_PACKAGE.generated_files),
    AMSMATH_PACKAGE.metric_dirs,
    module="required/amsmath",
    extra_sources=(("required/tools", TOOLS_PACKAGE.source_patterns),),
)


def combined_package(module, primary, *dependencies):
    extras = []
    for dependency in dependencies:
        dependency_module = dependency.module or module
        extras.append((dependency_module, dependency.source_patterns))
        extras.extend(dependency.extra_sources)
    extras.extend(primary.extra_sources)
    patterns = tuple(dict.fromkeys(pattern for dependency in (primary, *dependencies)
                                   for pattern in dependency.generated_patterns))
    return Latex2ePackage(
        primary.source_patterns,
        tuple(driver for dependency in (primary, *dependencies) for driver in dependency.drivers),
        tuple(name for dependency in (primary, *dependencies) for name in dependency.generated_files),
        tuple(dict.fromkeys(path for dependency in (primary, *dependencies) for path in dependency.metric_dirs)),
        module=module,
        generated_patterns=patterns,
        extra_sources=tuple(extras),
    )


TOOLS_SEARCH_PACKAGE = combined_package("required/tools", TOOLS_PACKAGE, AMSMATH_PACKAGE, GRAPHICS_PACKAGE)
TOOLS_LEGACY_PACKAGE = combined_package("required/tools", TOOLS_PACKAGE, CYRILLIC_PACKAGE)
LATEXLAB_PACKAGE = Latex2ePackage(
    ("*.dtx", "*.ins", "*-????-??-??.sty", "glyphtounicode-cmex.tex"),
    ("latex-lab.ins",),
    (),
    (),
    module="required/latex-lab",
    generated_patterns=("*.sty", "*.ltx", "*.def"),
)
LATEXLAB_DEPENDENCY_PACKAGE = combined_package(
    "required/latex-lab", LATEXLAB_PACKAGE, AMSMATH_PACKAGE, TOOLS_PACKAGE, GRAPHICS_PACKAGE)
L3BUILD_REGRESSION_PACKAGE = Latex2ePackage(
    ("l3build.ins", "l3build.dtx"),
    ("l3build.ins",),
    ("regression-test.tex",),
    (),
    module="",
)


def l3build_example_suite(module, source_module, stem):
    package = Latex2ePackage(
        ("*.dtx", "*.ins"),
        ("l3build.ins", f"{stem}.ins"),
        ("regression-test.tex", f"{stem}.sty"),
        (),
        module=source_module,
        extra_sources=(("", ("l3build.ins", "l3build.dtx")),),
    )
    return Latex2eSuite(module, {f"{stem}-001.lvt": Latex2eCase()}, package,
                        upstream="l3build", checkruns=1, support_trees=())


LATEX2E_SUITES = {
    "l3build-latex2e-base": Latex2eSuite("base", {
        "github-0186.lvt": Latex2eCase(),
        "github-0247.lvt": Latex2eCase(("github-0247.aux",), typeset=True),
        "github-0335.lvt": Latex2eCase(),
        "github-0481.lvt": Latex2eCase(("github-0481.aux",)),
        "github-0756.lvt": Latex2eCase(("github-0756.aux",)),
        "github-0795.lvt": Latex2eCase(),
        "github-0872.lvt": Latex2eCase(("github-0872.aux",)),
        "github-0967.lvt": Latex2eCase(("github-0967.aux",), typeset=True),
        "github-1015.lvt": Latex2eCase(),
        "github-1222+1262.lvt": Latex2eCase(),
        "github-1733.lvt": Latex2eCase(),
        "tlb-ealloc-003.lvt": Latex2eCase(),
        "tlb-ifundefined.lvt": Latex2eCase(),
        "tlb-newinsert-001.lvt": Latex2eCase(),
        "tlb1498.lvt": Latex2eCase(),
        "tlb2048.lvt": Latex2eCase(),
        "tlb4065.lvt": Latex2eCase(("tlb4065.aux",), typeset=True),
        "tlb4393.lvt": Latex2eCase(),
        "github-0041.lvt": Latex2eCase(diagnostics=True),
        "github-0043.lvt": Latex2eCase(),
        "github-0085-1.lvt": Latex2eCase(),
        "github-0085-2.lvt": Latex2eCase(),
        "github-0109.lvt": Latex2eCase(),
        "github-0109b.lvt": Latex2eCase(),
        "github-0264.lvt": Latex2eCase(diagnostics=True),
        "github-0479b.lvt": Latex2eCase(diagnostics=True),
        "github-0513.lvt": Latex2eCase(),
        "github-0580.lvt": Latex2eCase(),
        "github-0613.lvt": Latex2eCase(),
        "github-0645.lvt": Latex2eCase(),
        "github-0870.lvt": Latex2eCase(),
        "github-0932b.lvt": Latex2eCase(),
        "github-1041.lvt": Latex2eCase(diagnostics=True),
        "github-1185.lvt": Latex2eCase(diagnostics=True),
        "github-1336.lvt": Latex2eCase(),
        "github-1413.lvt": Latex2eCase(),
        "github-robust-0123b.lvt": Latex2eCase(),
        "tlb-article-0000.lvt": Latex2eCase(),
        "tlb-callbacks-001.lvt": Latex2eCase(),
        "tlb-callbacks-002.lvt": Latex2eCase(),
        "tlb-ealloc-001.lvt": Latex2eCase(diagnostics=True),
        "tlb-ealloc-004.lvt": Latex2eCase(diagnostics=True),
        "tlb-extraprimitives-001.lvt": Latex2eCase(),
        "tlb-ifundefined-2017.lvt": Latex2eCase(),
        "tlb-isodate-001.lvt": Latex2eCase(),
        "tlb-option-space-002.lvt": Latex2eCase(),
        "tlb-remreset-002.lvt": Latex2eCase(diagnostics=True),
        "tlb-remreset-003.lvt": Latex2eCase(diagnostics=True),
        "tlb-remreset-004.lvt": Latex2eCase(diagnostics=True),
        "tlb-rollback-001.lvt": Latex2eCase(diagnostics=True),
        "tlb-rollback-002.lvt": Latex2eCase(),
        "tlb-umath-001.lvt": Latex2eCase(),
        "tlb0203.lvt": Latex2eCase(),
        "tlb0372.lvt": Latex2eCase(diagnostics=True),
        "tlb1026.lvt": Latex2eCase(diagnostics=True),
        "tlb1634.lvt": Latex2eCase(diagnostics=True),
        "tlb1873.lvt": Latex2eCase(),
        "tlb2054.lvt": Latex2eCase(diagnostics=True),
        "tlb3975.lvt": Latex2eCase(),
        "vlatex07.lvt": Latex2eCase(typeset=True),
        "vtl2e07.lvt": Latex2eCase(typeset=True),
        "github-0102.lvt": Latex2eCase(("github-0102.aux",), typeset=True),
        "github-0192.lvt": Latex2eCase(("github-0192.aux",), typeset=True),
        "github-0199.lvt": Latex2eCase(diagnostics=True),
        "github-0203.lvt": Latex2eCase(("github-0203.aux",), typeset=True),
        "github-0221.lvt": Latex2eCase(diagnostics=True),
        "github-0239.lvt": Latex2eCase(("github-0239.aux",), typeset=True, diagnostics=True),
        "github-0239b.lvt": Latex2eCase(("github-0239b.aux",), typeset=True, diagnostics=True),
        "github-0239c.lvt": Latex2eCase(("github-0239c.aux",), typeset=True),
        "github-0249.lvt": Latex2eCase(("github-0249.aux",), typeset=True),
        "github-0251.lvt": Latex2eCase(("github-0251.aux",), typeset=True, diagnostics=True),
        "github-0252.lvt": Latex2eCase(("github-0252.aux",), typeset=True),
        "github-0274.lvt": Latex2eCase(("github-0274.aux",), typeset=True),
        "github-0300-currentcounter.lvt": Latex2eCase(("github-0300-currentcounter.aux",), typeset=True, diagnostics=True),
        "github-0300-rollback.lvt": Latex2eCase(("github-0300-rollback.aux",), typeset=True, diagnostics=True),
        "github-0303.lvt": Latex2eCase(("github-0303.aux",), typeset=True),
        "github-0306a.lvt": Latex2eCase(("github-0306a.aux",), typeset=True),
        "github-0306b.lvt": Latex2eCase(("github-0306b.aux",), typeset=True),
        "github-0306c.lvt": Latex2eCase(("github-0306c.aux",), typeset=True),
        "github-0306d.lvt": Latex2eCase(("github-0306d.aux",), typeset=True),
        "github-0306e.lvt": Latex2eCase(("github-0306e.aux",), typeset=True),
        "github-0315a.lvt": Latex2eCase(("github-0315a.aux",), typeset=True),
        "github-0315b.lvt": Latex2eCase(("github-0315b.aux",), typeset=True),
        "github-0327-rollback.lvt": Latex2eCase(("github-0327-rollback.aux",), typeset=True, diagnostics=True),
        "github-0327.lvt": Latex2eCase(("github-0327.aux",), typeset=True),
        "github-0373.lvt": Latex2eCase(("github-0373.aux",), typeset=True, diagnostics=True),
        "github-0406.lvt": Latex2eCase(diagnostics=True),
        "github-0501.lvt": Latex2eCase(("github-0501.aux",), typeset=True, diagnostics=True),
        "github-0517.lvt": Latex2eCase(("github-0517.aux",), typeset=True),
        "github-0548.lvt": Latex2eCase(("github-0548.aux",), typeset=True, diagnostics=True),
        "github-0591.lvt": Latex2eCase(("github-0591.aux",), typeset=True, diagnostics=True),
        "github-0600.lvt": Latex2eCase(("github-0600.aux",), typeset=True),
        "github-0712.lvt": Latex2eCase(("github-0712.aux",), typeset=True),
        "github-0874.lvt": Latex2eCase(("github-0874.aux",), typeset=True),
        "github-0932.lvt": Latex2eCase(diagnostics=True),
        "github-0975.lvt": Latex2eCase(("github-0975.aux",), typeset=True, diagnostics=True),
        "github-1021.lvt": Latex2eCase(("github-1021.aux",), typeset=True),
        "github-1059.lvt": Latex2eCase(("github-1059.aux",), typeset=True, diagnostics=True),
        "github-1085.lvt": Latex2eCase(("github-1085.aux",), typeset=True),
        "github-1172.lvt": Latex2eCase(("github-1172.aux",), typeset=True),
        "github-1222+1262-rollback.lvt": Latex2eCase(diagnostics=True),
        "github-1460.lvt": Latex2eCase(("github-1460.aux",), typeset=True, diagnostics=True),
        "github-1545.lvt": Latex2eCase(("github-1545.aux",), typeset=True),
        "github-1675.lvt": Latex2eCase(diagnostics=True),
        "github-1752.lvt": Latex2eCase(("github-1752.aux",), typeset=True),
        "github-1758.lvt": Latex2eCase(("github-1758.aux",), typeset=True),
        "github-1860.lvt": Latex2eCase(("github-1860.aux",), typeset=True, diagnostics=True),
        "github-1910.lvt": Latex2eCase(("github-1910.aux",), typeset=True),
        "github-2082.lvt": Latex2eCase(("github-2082.aux",), typeset=True),
        "github-2188.lvt": Latex2eCase(("github-2188.aux",), typeset=True),
        "github-2199.lvt": Latex2eCase(("github-2199.aux",), typeset=True),
        "tl2e3.lvt": Latex2eCase(("tl2e3.aux",), typeset=True),
        "tlb-fixltx2e-002.lvt": Latex2eCase(diagnostics=True),
        "tlb-input.lvt": Latex2eCase(("tlb-input.aux",), typeset=True),
        "tlb-newpage-001.lvt": Latex2eCase(("tlb-newpage-001.aux",), typeset=True),
        "tlb-picture-01.lvt": Latex2eCase(("tlb-picture-01.aux",), typeset=True),
        "tlb-picture-02.lvt": Latex2eCase(("tlb-picture-02.aux",), typeset=True),
        "tlb-remreset-001.lvt": Latex2eCase(diagnostics=True),
        "tlb-theHcounter-001.lvt": Latex2eCase(diagnostics=True),
        "tlb-utf8-c0.lvt": Latex2eCase(("tlb-utf8-c0.aux",), typeset=True, diagnostics=True),
        "tlb-verb-001.lvt": Latex2eCase(("tlb-verb-001.aux",), typeset=True),
        "tlb-verb-002.lvt": Latex2eCase(("tlb-verb-002.aux",), typeset=True, diagnostics=True),
        "tlb0001.lvt": Latex2eCase(("tlb0001.aux",), typeset=True),
        "tlb0002a.lvt": Latex2eCase(("tlb0002a.aux",), typeset=True, diagnostics=True),
        "tlb0002b.lvt": Latex2eCase(("tlb0002b.aux",), typeset=True, diagnostics=True),
        "tlb0002c.lvt": Latex2eCase(("tlb0002c.aux",), typeset=True, diagnostics=True),
        "tlb0002d.lvt": Latex2eCase(("tlb0002d.aux",), typeset=True, diagnostics=True),
        "tlb0010.lvt": Latex2eCase(("tlb0010.aux",), typeset=True),
        "tlb0021.lvt": Latex2eCase(("tlb0021.aux",), typeset=True),
        "tlb0026.lvt": Latex2eCase(("tlb0026.aux",), typeset=True),
        "tlb0028.lvt": Latex2eCase(("tlb0028.aux",), typeset=True),
        "tlb0049.lvt": Latex2eCase(("tlb0049.aux",), typeset=True),
        "tlb0056.lvt": Latex2eCase(("tlb0056.aux",), typeset=True),
        "tlb0063.lvt": Latex2eCase(("tlb0063.aux",), typeset=True, diagnostics=True),
        "tlb0130.lvt": Latex2eCase(("tlb0130.aux",), typeset=True),
        "tlb0143.lvt": Latex2eCase(("tlb0143.aux",), typeset=True, diagnostics=True),
        "tlb0230.lvt": Latex2eCase(("tlb0230.aux",), typeset=True),
        "tlb0327.lvt": Latex2eCase(("tlb0327.aux",), typeset=True),
        "tlb0406.lvt": Latex2eCase(diagnostics=True),
        "tlb0480.lvt": Latex2eCase(("tlb0480.aux",), typeset=True),
        "tlb0557.lvt": Latex2eCase(("tlb0557.aux",), typeset=True),
        "tlb0667.lvt": Latex2eCase(("tlb0667.aux",), typeset=True),
        "tlb0747.lvt": Latex2eCase(("tlb0747.aux",), typeset=True, diagnostics=True),
        "tlb0759.lvt": Latex2eCase(("tlb0759.aux",), typeset=True),
        "tlb0830.lvt": Latex2eCase(("tlb0830.aux",), typeset=True),
        "tlb0848.lvt": Latex2eCase(("tlb0848.aux",), typeset=True),
        "tlb0881.lvt": Latex2eCase(("tlb0881.aux",), typeset=True),
        "tlb0942.lvt": Latex2eCase(diagnostics=True),
        "tlb0985.lvt": Latex2eCase(("tlb0985.aux",), typeset=True),
        "tlb1020.lvt": Latex2eCase(("tlb1020.aux",), typeset=True, diagnostics=True),
        "tlb1061.lvt": Latex2eCase(("tlb1061.aux",), typeset=True),
        "tlb1180.lvt": Latex2eCase(("tlb1180.aux",), typeset=True),
        "tlb1217.lvt": Latex2eCase(("tlb1217.aux",), typeset=True),
        "tlb1521.lvt": Latex2eCase(("tlb1521.aux",), typeset=True),
        "tlb1612.lvt": Latex2eCase(("tlb1612.aux",), typeset=True),
        "tlb1621.lvt": Latex2eCase(("tlb1621.aux",), typeset=True, diagnostics=True),
        "tlb1664.lvt": Latex2eCase(("tlb1664.aux",), typeset=True, diagnostics=True),
        "tlb1771.lvt": Latex2eCase(("tlb1771.aux",), typeset=True),
        "tlb1895.lvt": Latex2eCase(("tlb1895.aux",), typeset=True),
        "tlb1909.lvt": Latex2eCase(("tlb1909.aux",), typeset=True),
        "tlb1915.lvt": Latex2eCase(("tlb1915.aux",), typeset=True),
        "tlb2004.lvt": Latex2eCase(),
        "tlb2145.lvt": Latex2eCase(("tlb2145.aux",), typeset=True),
        "tlb2432.lvt": Latex2eCase(("tlb2432.aux",), typeset=True),
        "tlb2661.lvt": Latex2eCase(("tlb2661.aux",), typeset=True),
        "tlb2815.lvt": Latex2eCase(("tlb2815.aux",), typeset=True, diagnostics=True),
        "tlb3357.lvt": Latex2eCase(("tlb3357.aux",), typeset=True),
        "tlb3473.lvt": Latex2eCase(("tlb3473.aux",), typeset=True),
        "tlb3492.lvt": Latex2eCase(("tlb3492.aux",), typeset=True),
        "tlb3693.lvt": Latex2eCase(diagnostics=True),
        "tlb4092.lvt": Latex2eCase(("tlb4092.aux",), typeset=True),
        "tlb4192.lvt": Latex2eCase(diagnostics=True),
        "tlb4443.lvt": Latex2eCase(("tlb4443.aux",), typeset=True),
        "tlcs03.lvt": Latex2eCase(("tlcs03.aux",), typeset=True),
        "tlxs03.lvt": Latex2eCase(("tlxs03.aux",), typeset=True),
        "tnfss3.lvt": Latex2eCase(("tnfss3.aux",), typeset=True),
        "github-0022c.lvt": Latex2eCase(("github-0022c0.sty", "github-0022c1.sty")),
        "github-0070.lvt": Latex2eCase(("github-0070.aux",), typeset=True),
        "github-0070b.lvt": Latex2eCase(("github-0070b.aux",), typeset=True),
        "github-0271.lvt": Latex2eCase(("github-0271.aux",), typeset=True),
        "github-0367.lvt": Latex2eCase(("github-0367.aux",), typeset=True),
        "github-0386.lvt": Latex2eCase(("pkg-fixed.sty",)),
        "github-0617.lvt": Latex2eCase(("gh617.sty",)),
        "github-0626.lvt": Latex2eCase(("github-0626-1.tex", "github-0626-2.tex", "github-0626.aux", "github-0626-2.aux")),
        "github-0735.lvt": Latex2eCase(("github-0735.aux",), diagnostics=True),
        "github-0782.lvt": Latex2eCase(("github-0782.aux",), typeset=True),
        "github-0828.lvt": Latex2eCase(("demo.sty",)),
        "github-0862.lvt": Latex2eCase(("github-0862.sty",)),
        "github-0885.lvt": Latex2eCase(("testpackage.sty", "github-0885.aux"), diagnostics=True),
        "github-0918.lvt": Latex2eCase(("github-0918.aux",), typeset=True),
        "github-0992.lvt": Latex2eCase(("foo.sty", "foo-2017-01-01.sty")),
        "github-1279.lvt": Latex2eCase(("github-1279.cls", "github-1279.sty"), diagnostics=True),
        "github-1298.lvt": Latex2eCase(("github-1298.sty",)),
        "github-1619a.lvt": Latex2eCase(("testpackage.sty",)),
        "github-1619b.lvt": Latex2eCase(("testpackage.sty",)),
        "github-1619c.lvt": Latex2eCase(("testpackage.sty",)),
        "github-1619d.lvt": Latex2eCase(("testpackage.sty",)),
        "github-1619e.lvt": Latex2eCase(("testpackage.sty",), diagnostics=True),
        "github-1641.lvt": Latex2eCase(("github-1641.aux",), typeset=True, diagnostics=True),
        "github-2110.lvt": Latex2eCase(("github-2110.sty",)),
        "sockets-000.lvt": Latex2eCase(diagnostics=True),
        "sx237381.lvt": Latex2eCase(),
        "tlb-commaaccent-001.lvt": Latex2eCase(("tlb-commaaccent-001.aux",), typeset=True, diagnostics=True),
        "tlb-label-001.lvt": Latex2eCase(("tlb-label-001.aux",)),
        "tlb0014.lvt": Latex2eCase(("tlb0014.aux",), typeset=True),
        "tlb0073.lvt": Latex2eCase(("tlb0073.aux",), typeset=True),
        "tlb0376.lvt": Latex2eCase(("tlb0376.aux",), typeset=True),
        "tlb0380.lvt": Latex2eCase(("tlb0380.aux",), typeset=True),
        "tlb0438.lvt": Latex2eCase(("tlb0438.aux",), typeset=True, diagnostics=True),
        "tlb0480-2015.lvt": Latex2eCase(("tlb0480-2015.aux",), typeset=True),
        "tlb0554.lvt": Latex2eCase(("tlb0554.aux",), typeset=True),
        "tlb1184.lvt": Latex2eCase(("tlb1184.aux",), typeset=True),
        "tlb1202.lvt": Latex2eCase(("tlb1202.aux",), typeset=True),
        "tlb1214.lvt": Latex2eCase(("tlb1214.aux",), typeset=True),
        "tlb1233.lvt": Latex2eCase(("tlb1233.aux",), typeset=True),
        "tlb1664-2015.lvt": Latex2eCase(("tlb1664-2015.aux",), typeset=True, diagnostics=True),
        "tlb1684.lvt": Latex2eCase(("tlb1684.aux",), typeset=True),
        "tlb2727.lvt": Latex2eCase(("tlb2727.aux",), typeset=True),
        "tlb2783.lvt": Latex2eCase(("tlb2783.aux",), typeset=True, diagnostics=True),
        "tlb3480.lvt": Latex2eCase(("tlb3480.aux",), typeset=True, diagnostics=True),
        "github-0198.lvt": Latex2eCase(
            ("test-base.sty", "test-sub.sty", "github-0198.aux"), compare_final_pass=True),
        "github-0385.lvt": Latex2eCase(("github-0385.aux",), typeset=True, compare_final_pass=True),
        "github-0418.lvt": Latex2eCase(("github-0418.aux",), compare_final_pass=True),
        "github-0504.lvt": Latex2eCase(("myexpl3pkg.sty",), compare_final_pass=True),
        "github-0938.lvt": Latex2eCase(("myclass.cls", "github-0938.aux"), compare_final_pass=True),
        "github-1099.lvt": Latex2eCase(("github-1099.aux",), diagnostics=True, compare_final_pass=True),
        "tlb-ealloc-002.lvt": Latex2eCase(("tlb-ealloc-002.aux",), typeset=True, compare_final_pass=True),
        "tlb-filename-01.lvt": Latex2eCase(
            ("file here.txt", "tlb-filename-01.aux"), diagnostics=True, compare_final_pass=True),
        "tlb-footref-001.lvt": Latex2eCase(("tlb-footref-001.aux",), typeset=True, compare_final_pass=True),
        "tlb-latexrelease-rollback-001.lvt": Latex2eCase(
            ("tlb-latexrelease-rollback-001.aux",), diagnostics=True, compare_final_pass=True),
        "tlb-latexrelease-rollback-2020-10-01.lvt": Latex2eCase(
            ("tlb-latexrelease-rollback-2020-10-01.aux",), compare_final_pass=True),
        "tlb-latexrelease-rollback-2026-11-01.lvt": Latex2eCase(
            ("tlb-latexrelease-rollback-2026-11-01.aux",), compare_final_pass=True),
        "tlb00009-fleqn.lvt": Latex2eCase(
            ("tlb00009-fleqn.aux",), typeset=True, diagnostics=True, compare_final_pass=True),
        "tlb0009.lvt": Latex2eCase(("tlb0009.aux",), typeset=True, diagnostics=True, compare_final_pass=True),
        "tlb0024.lvt": Latex2eCase(("tlb0024.aux",), typeset=True, diagnostics=True, compare_final_pass=True),
        "tlb0084-2015.lvt": Latex2eCase(("tlb0084-2015.aux",), typeset=True, compare_final_pass=True),
        "tlb0202.lvt": Latex2eCase(("tlb0202.aux",), typeset=True, compare_final_pass=True),
        "tlb0613.lvt": Latex2eCase(("tlb0613.aux",), typeset=True, compare_final_pass=True),
        "tlb1573.lvt": Latex2eCase(("tlb1573.aux",), diagnostics=True, compare_final_pass=True),
        "tlb1638.lvt": Latex2eCase(("tlb1638.aux",), typeset=True, compare_final_pass=True),
        "tlb1683.lvt": Latex2eCase(("tlb1683.aux",), typeset=True, compare_final_pass=True),
        "tlb1944.lvt": Latex2eCase(("tlb1944.aux",), typeset=True, compare_final_pass=True),
        "tlb2133.lvt": Latex2eCase(("tlb2133.aux",), typeset=True, compare_final_pass=True),
        "tlb2138.lvt": Latex2eCase(("tlb2138.aux",), typeset=True, compare_final_pass=True),
        "tlb2153.lvt": Latex2eCase(("tlb2153.sty", "tlb2153.aux"), diagnostics=True, compare_final_pass=True),
        "tlb2153a.lvt": Latex2eCase(("tlb2153a.sty", "tlb2153.sty", "tlb2153a.aux"), compare_final_pass=True),
        "tlb2153b.lvt": Latex2eCase(("tlb2153b.sty", "tlb2153.sty", "tlb2153b.aux"), compare_final_pass=True),
        "tlb2153c.lvt": Latex2eCase(("tlb2153c.sty", "tlb2153.sty", "tlb2153c.aux"), compare_final_pass=True),
        "tlb2203.lvt": Latex2eCase(("tlb2203.aux",), typeset=True, compare_final_pass=True),
        "tlb2499.lvt": Latex2eCase(("tlb2499.aux",), typeset=True, compare_final_pass=True),
        "tlb2558.lvt": Latex2eCase(("tlb2558.aux",), typeset=True, diagnostics=True, compare_final_pass=True),
        "tlb2583-2015.lvt": Latex2eCase(("tlb2583-2015.aux",), typeset=True, compare_final_pass=True),
        "tlb2583.lvt": Latex2eCase(("tlb2583.aux",), typeset=True, compare_final_pass=True),
        "tlb3752.lvt": Latex2eCase(("tlb3752.aux",), typeset=True, diagnostics=True, compare_final_pass=True),
        "tlb3752e.lvt": Latex2eCase(
            ("tlb3752e.aux",), typeset=True, diagnostics=True, compare_final_pass=True),
        "tlb4169.lvt": Latex2eCase(("tlb4169.aux",), diagnostics=True, compare_final_pass=True),
        "tlb4179.lvt": Latex2eCase(("tlb4179.aux",), diagnostics=True, compare_final_pass=True),
        "tlxs09.lvt": Latex2eCase(("tlxs09.aux",), typeset=True, compare_final_pass=True),
        "tlb-rollback-005.lvt": Latex2eCase(("tlb-rollback-005.aux",), typeset=True, diagnostics=True),
        "github-0415.lvt": Latex2eCase(("föö.tex",), compare_final_pass=True, pdf_output=True),
        "github-0479-often.lvt": Latex2eCase(("github-0479-often.aux",), diagnostics=True),
        "github-1033.lvt": Latex2eCase(("github-1033.aux",), typeset=True, pdf_output=True),
        "github-1712.lvt": Latex2eCase(
            ("github-1712.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "github-2070.lvt": Latex2eCase(("github-2070.aux",), typeset=True, pdf_output=True),
        "tlb-inputenc-001.lvt": Latex2eCase(
            ("tlb-inputenc-001.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "tlb-rollback-004-often.lvt": Latex2eCase(),
        "tlb-utf8-dec-cp1252-2017.lvt": Latex2eCase(
            ("tlb-utf8-dec-cp1252-2017.aux",), typeset=True, pdf_output=True),
        "tlb-utf8-dec-cp1252.lvt": Latex2eCase(
            ("tlb-utf8-dec-cp1252.aux",), typeset=True, pdf_output=True),
        "tlb-utf8-dec-utf8-2017.lvt": Latex2eCase(
            ("tlb-utf8-dec-utf8-2017.aux",), typeset=True, pdf_output=True),
        "tlb-utf8-dec-utf8.lvt": Latex2eCase(
            ("tlb-utf8-dec-utf8.aux",), typeset=True, pdf_output=True),
        "tlb-utf8-filecontents-1.lvt": Latex2eCase(
            ("tlb-utf8-filecontents-1.aux",), pdf_output=True),
        "tlb-utf8-undec-cp1252-2017.lvt": Latex2eCase(
            ("tlb-utf8-undec-cp1252-2017.aux",), typeset=True, pdf_output=True),
        "tlb-utf8-undec-cp1252.lvt": Latex2eCase(
            ("tlb-utf8-undec-cp1252.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "tlb-utf8-undec-utf8-2017.lvt": Latex2eCase(
            ("tlb-utf8-undec-utf8-2017.aux",), typeset=True, pdf_output=True),
        "tlb-utf8-undec-utf8.lvt": Latex2eCase(
            ("tlb-utf8-undec-utf8.aux",), typeset=True, pdf_output=True),
        "tlb1135.lvt": Latex2eCase(typeset=True),
        "github-0049.lvt": Latex2eCase(("github-0049.aux",), typeset=True),
        "github-0049b.lvt": Latex2eCase(("github-0049b.aux",), typeset=True),
        "github-0060.lvt": Latex2eCase(
            ("github-0060.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "github-0593.lvt": Latex2eCase(("github-0593.aux",), typeset=True, pdf_output=True),
        "github-0687.lvt": Latex2eCase(("github-0687.aux",), typeset=True),
        "github-0710.lvt": Latex2eCase(("mypkg.sty", "github-0710.aux"), diagnostics=True),
        "github-1028.lvt": Latex2eCase(
            ("github-1028.aux",), typeset=True, diagnostics=True),
        "github-1756.lvt": Latex2eCase(("testpackage.sty",), diagnostics=True),
        "sockets-001.lvt": Latex2eCase(diagnostics=True),
        "sockets-002.lvt": Latex2eCase(diagnostics=True),
        "tlb-rollback-003.lvt": Latex2eCase(
            ("testpkg-rb003-beta.sty", "testpkg-rb003.sty",
             "testpkg-rb003-2014-01-01.sty", "testpkg-rb003-2018-10-01.sty",
             "testpkg-rb003-2018-10-02.sty"), typeset=True, diagnostics=True),
        "tlb0150.lvt": Latex2eCase(("tlb0150.aux",), typeset=True),
        "tlb0320.lvt": Latex2eCase(("tlb0320.aux",), typeset=True),
        "tlb1519.lvt": Latex2eCase(("tlb1519.aux",), typeset=True),
        "tlb1647.lvt": Latex2eCase(("tlb1647.aux",), typeset=True),
        "tlb4023.lvt": Latex2eCase(("tlb4023.aux",), typeset=True),
        "tnfss7.lvt": Latex2eCase(("tnfss7.aux",), typeset=True),
        "aliasctr-test-base.lvt": Latex2eCase(
            ("aliasctr-test-base.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "aliasctr-test-resets.lvt": Latex2eCase(
            ("aliasctr-test-resets.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "github-0408.lvt": Latex2eCase(
            ("package-test-first.sty", "package-test-before.sty", "package-test-after.sty",
             "package-test-nest.sty", "package-test.sty", "github-0408.aux"), pdf_output=True),
        "github-0825.lvt": Latex2eCase(("github-0825.aux",), typeset=True, pdf_output=True),
        "github-1638.lvt": Latex2eCase(
            ("github-1638.aux", "github-1638.toc"), typeset=True,
            compare_final_pass=True, pdf_output=True),
        "properties-001.lvt": Latex2eCase(
            ("properties-001.aux",), typeset=True, diagnostics=True,
            compare_final_pass=True, pdf_output=True),
        "properties-002-multiply.lvt": Latex2eCase(
            ("properties-002-multiply.aux",), typeset=True,
            compare_final_pass=True, pdf_output=True),
        "sx172785.lvt": Latex2eCase(("sx172785.toc",), typeset=True, pdf_output=True),
        "tlb-latexrelease-rollback-003-often.lvt": Latex2eCase(
            ("tlb-latexrelease-rollback-003-often.aux",), diagnostics=True, compare_final_pass=True),
        "tlb0027a.lvt": Latex2eCase(
            ("tlb0027a.aux", "tlb0027a.toc"), typeset=True, compare_final_pass=True),
        "tlb0027b.lvt": Latex2eCase(
            ("tlb0027b.aux", "tlb0027b.toc"), typeset=True, compare_final_pass=True),
        "tlb0057-2015.lvt": Latex2eCase(
            ("tlb0057-2015.aux", "tlb0057-2015.toc"), typeset=True,
            diagnostics=True, compare_final_pass=True),
        "tlb0057.lvt": Latex2eCase(
            ("tlb0057.aux", "tlb0057.toc"), typeset=True, diagnostics=True,
            compare_final_pass=True),
        "tlb0152.lvt": Latex2eCase(
            ("tlb0152.aux", "tlb0152.toc"), typeset=True, compare_final_pass=True),
        "tlb0427.lvt": Latex2eCase(
            ("tlb0427.aux", "tlb0427.toc"), typeset=True, compare_final_pass=True),
        "tlb0574.lvt": Latex2eCase(
            ("tlb0574.aux", "tlb0574.toc"), typeset=True, compare_final_pass=True),
        "tlb1352.lvt": Latex2eCase(("tlb1352.aux",), typeset=True, compare_final_pass=True),
        "tlb1378.lvt": Latex2eCase(
            ("tlb1378.aux", "tlb1378.toc"), typeset=True,
            compare_final_pass=True, pdf_output=True),
        "tlb1503.lvt": Latex2eCase(
            ("tlb1503.aux", "tlb1503.toc"), typeset=True, compare_final_pass=True),
        "tlb1903.lvt": Latex2eCase(
            ("tlb1903.aux", "tlb1903.toc"), typeset=True, compare_final_pass=True),
        "vlatex02.lvt": Latex2eCase(
            ("vlatex02.aux", "vlatex02.toc", "vlatex02.lof"), typeset=True,
            compare_final_pass=True),
        "vlatex03-2015.lvt": Latex2eCase(
            ("vlatex03-2015.aux", "vlatex03-2015.idx"), typeset=True,
            diagnostics=True, compare_final_pass=True),
        "vlatex06-2015.lvt": Latex2eCase(
            ("vlatex06-2015.aux", "vlatex06-2015.toc"), typeset=True,
            diagnostics=True, compare_final_pass=True),
        "vtl2e02.lvt": Latex2eCase(
            ("vtl2e02.aux", "vtl2e02.toc", "vtl2e02.lof"), typeset=True,
            compare_final_pass=True),
        "vtl2e03-2015.lvt": Latex2eCase(
            ("vtl2e03-2015.aux", "vtl2e03-2015.idx"), typeset=True,
            diagnostics=True, compare_final_pass=True),
        "vtl2e06.lvt": Latex2eCase(
            ("vtl2e06.aux", "vtl2e06.toc"), typeset=True,
            diagnostics=True, compare_final_pass=True),
        "github-0022.lvt": Latex2eCase(
            ("github-0022.sty", "github-0022.aux"),
            diagnostics=True, compare_final_pass=True),
        "github-0022b.lvt": Latex2eCase(
            ("github-0022b-1.sty", "github-0022b-2.sty", "github-0022b.aux"),
            compare_final_pass=True),
        "github-0052.lvt": Latex2eCase(
            ("github-0052.aux", "github-0052-test.sty"), typeset=True, pdf_output=True),
        "github-0238.lvt": Latex2eCase(
            ("github-0238-0.vrb",), diagnostics=True, compare_final_pass=True),
        "github-0256.lvt": Latex2eCase(
            ("github-0256.aux", "github-0256.xxx"), typeset=True,
            diagnostics=True, compare_final_pass=True),
        "github-0864.lvt": Latex2eCase(
            ("github-0864.sty", "github-0864.aux"), compare_final_pass=True),
        "github-0864a.lvt": Latex2eCase(
            ("github-0864a.sty", "github-0864a.aux"), compare_final_pass=True),
        "tlb2140.lvt": Latex2eCase(
            ("pr2140a.tex", "pr2140b.tex", "pr2140a.aux", "pr2140b.aux", "tlb2140.aux"),
            typeset=True, compare_final_pass=True),
        "vlatex05.lvt": Latex2eCase(
            ("addcontents.aux", "vlatex05.aux", "vlatex05.toc", "vlatex05.lof"),
            typeset=True, compare_final_pass=True),
        "vtl2e05.lvt": Latex2eCase(
            ("addcontents.aux", "vtl2e05.aux", "vtl2e05.toc", "vtl2e05.lof"),
            typeset=True, compare_final_pass=True),
        "github-0528.lvt": Latex2eCase(
            ("my{file}$with~sp&cials.tex#", "github-0528.aux"), typeset=True),
        "github-0577.lvt": Latex2eCase(("github-0577.sty",), diagnostics=True),
        "tlb0084.lvt": Latex2eCase(
            ("tlb0084.aux",), typeset=True, compare_final_pass=True),
        "tl2e2.lvt": Latex2eCase(
            ("tl2e2.aux",), typeset=True, diagnostics=True, compare_final_pass=True),
        "tnfss2.lvt": Latex2eCase(
            ("tnfss2.aux",), typeset=True, diagnostics=True),
        "tlb-syntonly-001.lvt": Latex2eCase(
            ("tlb-syntonly-001.aux",), typeset=True, compare_final_pass=True),
        "vlatex03.lvt": Latex2eCase(
            ("vlatex03.aux", "vlatex03.idx"), typeset=True, compare_final_pass=True),
        "vlatex06.lvt": Latex2eCase(
            ("vlatex06.aux", "vlatex06.toc"), typeset=True,
            diagnostics=True, compare_final_pass=True),
        "vtl2e03.lvt": Latex2eCase(
            ("vtl2e03.aux", "vtl2e03.idx"), typeset=True, compare_final_pass=True),
    }, support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                       ("base/testfiles/helpers", ("*",)))),
    "l3build-latex2e-base-TU": Latex2eSuite("base", {
        "tu-texligs01.lvt": Latex2eCase(("tu-texligs01.aux",)),
    }, checkruns=2, testfiles="testfiles-TU", config="config-TU.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                       ("base/testfiles/helpers", ("*",)))),
    "l3build-latex2e-1run": Latex2eSuite("base", {
        "github-1238.lvt": Latex2eCase(),
        "github-1238b.lvt": Latex2eCase(),
    }, checkruns=1, testfiles="testfiles-1run", config="config-1run.lua"),
    "l3build-latex2e-lthooks": Latex2eSuite("base", {
        "github-0675.lvt": Latex2eCase(),
        "github-0697.lvt": Latex2eCase(),
        "filehook-004.lvt": Latex2eCase(),
        "filehook-013.lvt": Latex2eCase(),
        "filehook-bug-140.lvt": Latex2eCase(),
        "github-0464.lvt": Latex2eCase(),
        "github-0648b.lvt": Latex2eCase(),
        "github-0818.lvt": Latex2eCase(diagnostics=True),
        "github-1243a.lvt": Latex2eCase(),
        "github-1243b.lvt": Latex2eCase(),
        "ltcmdhooks-004.lvt": Latex2eCase(),
        "ltcmdhooks-010.lvt": Latex2eCase(),
        "ltcmdhooks-012.lvt": Latex2eCase(),
        "lthooks-001.lvt": Latex2eCase(),
        "lthooks-002.lvt": Latex2eCase(),
        "lthooks-003.lvt": Latex2eCase(),
        "lthooks-004.lvt": Latex2eCase(),
        "lthooks-005.lvt": Latex2eCase(diagnostics=True),
        "lthooks-006.lvt": Latex2eCase(),
        "lthooks-007.lvt": Latex2eCase(),
        "lthooks-011.lvt": Latex2eCase(),
        "lthooks-016.lvt": Latex2eCase(),
        "lthooks-017.lvt": Latex2eCase(),
        "lthooks-019.lvt": Latex2eCase(diagnostics=True),
        "lthooks-022.lvt": Latex2eCase(),
        "lthooks-024.lvt": Latex2eCase(diagnostics=True),
        "lthooks-025.lvt": Latex2eCase(),
        "lthooks-032.lvt": Latex2eCase(),
        "filehook-002.lvt": Latex2eCase(),
        "filehook-007.lvt": Latex2eCase(),
        "filehook-009.lvt": Latex2eCase(),
        "filehook-011.lvt": Latex2eCase(),
        "filehook-012.lvt": Latex2eCase(diagnostics=True),
        "github-0888.lvt": Latex2eCase(),
        "github-1591.lvt": Latex2eCase(diagnostics=True),
        "ltcmdhooks-006.lvt": Latex2eCase(diagnostics=True),
        "ltcmdhooks-007.lvt": Latex2eCase(diagnostics=True),
        "lthooks-018.lvt": Latex2eCase(),
        "shipout-000.lvt": Latex2eCase(),
        "shipout-006.lvt": Latex2eCase(typeset=True),
        "github-1459.lvt": Latex2eCase(typeset=True),
        "github-0674.lvt": Latex2eCase(("github-0674.aux",), typeset=True, diagnostics=True),
        "github-1162.lvt": Latex2eCase(("github-1162.aux",), typeset=True, diagnostics=True),
        "ltcmdhooks-003.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "ltcmdhooks-009.lvt": Latex2eCase(("ltcmdhooks-009.aux",), typeset=True, diagnostics=True),
        "ltcmdhooks-011.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "lthooks-023.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "filehook-003.lvt": Latex2eCase(("filehook-003.aux",), pdf_output=True),
        "github-0387.lvt": Latex2eCase(("github-0387.aux",), typeset=True, pdf_output=True),
        "ltcmdhooks-005.lvt": Latex2eCase(
            ("ltcmdhooks-005.aux",), diagnostics=True, pdf_output=True),
        "ltcmdhooks-005a.lvt": Latex2eCase(
            ("ltcmdhooks-005a.aux",), diagnostics=True, pdf_output=True),
        "lthooks-008.lvt": Latex2eCase(("lthooks-008.aux",), pdf_output=True),
        "lthooks-010.lvt": Latex2eCase(
            ("lthooks-010.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "lthooks-013.lvt": Latex2eCase(
            ("lthooks-013.aux",), typeset=True, pdf_output=True),
        "lthooks-020.lvt": Latex2eCase(("lthooks-020.aux",), pdf_output=True),
        "lthooks-021.lvt": Latex2eCase(("lthooks-021.aux",), pdf_output=True),
        "shipout-002.lvt": Latex2eCase(("shipout-002.aux",), typeset=True, pdf_output=True),
        "shipout-005.lvt": Latex2eCase(("shipout-005.aux",), typeset=True, pdf_output=True),
    }, checkruns=1, testfiles="testfiles-lthooks", config="config-lthooks.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                       ("base/testfiles-lthooks/helpers", ("**/*",)))),
    "l3build-latex2e-lthooks2": Latex2eSuite("base", {
        "lthooks2-004.lvt": Latex2eCase(),
        "lthooks2-005.lvt": Latex2eCase(),
        "lthooks2-006.lvt": Latex2eCase(),
        "ltpara-004.lvt": Latex2eCase(("ltpara-004.aux",), diagnostics=True),
        "ltpara-003.lvt": Latex2eCase(("ltpara-003.aux",), typeset=True, pdf_output=True),
        "shipout2-006.lvt": Latex2eCase(
            ("shipout2-006.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "shipout2-010.lvt": Latex2eCase(
            ("shipout2-010.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "shipout2-014.lvt": Latex2eCase(
            ("shipout2-014.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "shipout2-016.lvt": Latex2eCase(
            ("shipout2-016.aux",), typeset=True, diagnostics=True, pdf_output=True),
    }, checkruns=2, testfiles="testfiles-lthooks2", config="config-lthooks2.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                       ("base/testfiles-lthooks2/helpers", ("**/*",)))),
    "l3build-latex2e-ltcmd": Latex2eSuite("base", {
        "github-0569.lvt": Latex2eCase(diagnostics=True),
        "github-0639.lvt": Latex2eCase(),
        "github-0876.lvt": Latex2eCase(diagnostics=True),
        "github-1009.lvt": Latex2eCase(diagnostics=True),
        "ltcmd002.lvt": Latex2eCase(diagnostics=True, typeset=True),
        "ltcmd010.lvt": Latex2eCase(),
        "github-1204.lvt": Latex2eCase(("github-1204.aux",), typeset=True, diagnostics=True),
        "github-2139.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "ltcmd001.lvt": Latex2eCase(("ltcmd001.aux",), typeset=True, diagnostics=True),
        "ltcmd003.lvt": Latex2eCase(("ltcmd003.aux",), typeset=True, diagnostics=True),
        "ltcmd005.lvt": Latex2eCase(("ltcmd005.aux",), typeset=True, diagnostics=True),
        "ltcmd008.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "ltcmd009.lvt": Latex2eCase(("ltcmd009.aux",), typeset=True, diagnostics=True),
    }, checkruns=1, testfiles="testfiles-ltcmd", config="config-ltcmd.lua",
        support_trees=(("support", ("*",)),)),
    "l3build-latex2e-lttemplates": Latex2eSuite("base", {
        "lttemplates005.lvt": Latex2eCase(diagnostics=True, typeset=True),
        "lttemplates006.lvt": Latex2eCase(diagnostics=True),
        "lttemplates009.lvt": Latex2eCase(diagnostics=True),
        "lttemplates001.lvt": Latex2eCase(("lttemplates001.aux",), typeset=True, diagnostics=True),
        "lttemplates002.lvt": Latex2eCase(("lttemplates002.aux",), typeset=True, diagnostics=True),
        "lttemplates003.lvt": Latex2eCase(("lttemplates003.aux",), typeset=True, diagnostics=True),
        "lttemplates004.lvt": Latex2eCase(("lttemplates004.aux",), typeset=True, diagnostics=True),
        "lttemplates007.lvt": Latex2eCase(("lttemplates007.aux",), typeset=True, diagnostics=True),
        "lttemplates008.lvt": Latex2eCase(("lttemplates008.aux",), typeset=True, diagnostics=True),
    }, checkruns=1, testfiles="testfiles-lttemplates", config="config-lttemplates.lua",
        support_trees=(("support", ("*",)),)),
    "l3build-latex2e-amsmath": Latex2eSuite("required/amsmath", {
        "github-0793.lvt": Latex2eCase(("github-0793.aux",), typeset=True),
        "github-2025.lvt": Latex2eCase(("github-2025.aux",), typeset=True),
        "github-amsrobust-0123.lvt": Latex2eCase(("github-amsrobust-0123.aux",), typeset=True),
        "tlb-dots-001.lvt": Latex2eCase(("tlb-dots-001.aux",), typeset=True),
        "tlb-mathstrut-02.lvt": Latex2eCase(("tlb-mathstrut-02.aux",), typeset=True),
        "amsldoc-3.lvt": Latex2eCase(("amsldoc-3.aux",), typeset=True),
        "amsldoc-5.lvt": Latex2eCase(("amsldoc-5.aux",), typeset=True),
        "amsldoc-6.lvt": Latex2eCase(("amsldoc-6.aux",), typeset=True),
        "github-0126.lvt": Latex2eCase(("github-0126.aux",), typeset=True),
        "github-0216.lvt": Latex2eCase(),
        "github-0734.lvt": Latex2eCase(diagnostics=True),
        "github-1609.lvt": Latex2eCase(("github-1609.aux",), typeset=True),
        "github-1775.lvt": Latex2eCase(("github-1775.aux",), typeset=True, diagnostics=True),
        "github-amsmath-0005.lvt": Latex2eCase(("github-amsmath-0005.aux",), typeset=True),
        "github-amsmath-0216.lvt": Latex2eCase(diagnostics=True),
        "github-amsmath-0716.lvt": Latex2eCase(("github-amsmath-0716.aux",), typeset=True),
        "tlb-binom-01.lvt": Latex2eCase(("tlb-binom-01.aux",), typeset=True, diagnostics=True),
        "tlb-intertext-001.lvt": Latex2eCase(("tlb-intertext-001.aux",), diagnostics=True),
        "tlb-muskip-001.lvt": Latex2eCase(("tlb-muskip-001.aux",), typeset=True),
        "tlb-overunderset01.lvt": Latex2eCase(("tlb-overunderset01.aux",), typeset=True),
        "tlb-amsmath-load.lvt": Latex2eCase(("tlb-amsmath-load.aux",), compare_final_pass=True),
        "github-0423.lvt": Latex2eCase(("github-0423.aux",), compare_final_pass=True),
        "tlb-utex-001.lvt": Latex2eCase(("tlb-utex-001.aux",), compare_final_pass=True),
        "amsldoc-1.lvt": Latex2eCase(("amsldoc-1.aux",), typeset=True, compare_final_pass=True),
        "amsldoc-2.lvt": Latex2eCase(("amsldoc-2.aux",), typeset=True, compare_final_pass=True),
        "amsldoc-4.lvt": Latex2eCase(("amsldoc-4.aux",), typeset=True, compare_final_pass=True),
        "amsldoc-4-fleqn.lvt": Latex2eCase(("amsldoc-4-fleqn.aux",), typeset=True, compare_final_pass=True),
        "github-1289.lvt": Latex2eCase(("github-1289.aux",), typeset=True, pdf_output=True),
        "github-amsmath-0049.lvt": Latex2eCase(("github-amsmath-0049.aux",), typeset=True),
        "github-amsmath-0049b.lvt": Latex2eCase(("github-amsmath-0049b.aux",), typeset=True),
        "github-amsmath-1815.lvt": Latex2eCase(
            ("github-amsmath-1815.aux",), typeset=True, compare_final_pass=True),
    }, AMSMATH_PACKAGE),
    "l3build-latex2e-amsmath-TU": Latex2eSuite("required/amsmath", {
        "tlb-lualatex-math-move.lvt": Latex2eCase(),
    }, AMSMATH_PACKAGE, checkruns=2, testfiles="testfiles-TU",
        config="config-TU.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),)),
    "l3build-latex3-format": Latex2eSuite("l3kernel", {
        "m3clist006.lvt": Latex2eCase(("m3clist006.aux",)),
        "m3fp-logic003.lvt": Latex2eCase(("m3fp-logic003.aux",)),
        "m3keyval005.lvt": Latex2eCase(("m3keyval005.aux",)),
        "m3regex013.lvt": Latex2eCase(("m3regex013.aux",)),
        "m3seq009.lvt": Latex2eCase(("m3seq009.aux",)),
        "m3str002.lvt": Latex2eCase(),
        "m3tl014.lvt": Latex2eCase(),
        "m3basics003.lvt": Latex2eCase(diagnostics=True),
        "m3basics004.lvt": Latex2eCase(diagnostics=True),
        "m3box003.lvt": Latex2eCase(("m3box003.aux",), diagnostics=True),
        "m3box004.lvt": Latex2eCase(("m3box004.aux",), diagnostics=True),
        "m3cctab001.lvt": Latex2eCase(),
        "m3clist003.lvt": Latex2eCase(("m3clist003.aux",)),
        "m3clist004.lvt": Latex2eCase(("m3clist004.aux",)),
        "m3clist005.lvt": Latex2eCase(("m3clist005.aux",)),
        "m3coffins002.lvt": Latex2eCase(("m3coffins002.aux",), diagnostics=True),
        "m3debug001.lvt": Latex2eCase(("m3debug001.aux",), diagnostics=True),
        "m3expan003.lvt": Latex2eCase(diagnostics=True),
        "m3file003.lvt": Latex2eCase(),
        "m3fp-basics001.lvt": Latex2eCase(("m3fp-basics001.aux",), diagnostics=True),
        "m3fp-basics002.lvt": Latex2eCase(("m3fp-basics002.aux",), diagnostics=True),
        "m3fp-basics003.lvt": Latex2eCase(("m3fp-basics003.aux",), diagnostics=True),
        "m3fp-basics004.lvt": Latex2eCase(("m3fp-basics004.aux",), diagnostics=True),
        "m3fp-convert001.lvt": Latex2eCase(("m3fp-convert001.aux",), diagnostics=True),
        "m3fp-convert002.lvt": Latex2eCase(("m3fp-convert002.aux",)),
        "m3fp-round001.lvt": Latex2eCase(("m3fp-round001.aux",)),
        "m3fp-trig002.lvt": Latex2eCase(("m3fp-trig002.aux",), diagnostics=True),
        "m3fp-trig003.lvt": Latex2eCase(("m3fp-trig003.aux",), diagnostics=True),
        "m3fp-trig004.lvt": Latex2eCase(("m3fp-trig004.aux",), diagnostics=True),
        "m3fp002.lvt": Latex2eCase(("m3fp002.aux",), diagnostics=True),
        "m3ior003.lvt": Latex2eCase(("m3ior003.aux",), diagnostics=True),
        "m3keys004.lvt": Latex2eCase(("m3keys004.aux",), diagnostics=True),
        "m3keys005.lvt": Latex2eCase(("m3keys005.aux",), diagnostics=True),
        "m3keyval001.lvt": Latex2eCase(("m3keyval001.aux",), diagnostics=True),
        "m3keyval002.lvt": Latex2eCase(("m3keyval002.aux",), diagnostics=True),
        "m3keyval003.lvt": Latex2eCase(("m3keyval003.aux",), diagnostics=True),
        "m3keyval004.lvt": Latex2eCase(("m3keyval004.aux",)),
        "m3legacy001.lvt": Latex2eCase(("m3legacy001.aux",)),
        "m3msg001.lvt": Latex2eCase(("m3msg001.aux",), diagnostics=True),
        "m3msg002.lvt": Latex2eCase(("m3msg002.aux",), diagnostics=True),
        "m3prg003.lvt": Latex2eCase(("m3prg003.aux",), diagnostics=True),
        "m3prg004.lvt": Latex2eCase(("m3prg004.aux",)),
        "m3prop001.lvt": Latex2eCase(("m3prop001.aux",)),
        "m3prop002.lvt": Latex2eCase(("m3prop002.aux",)),
        "m3prop003.lvt": Latex2eCase(("m3prop003.aux",)),
        "m3prop004.lvt": Latex2eCase(("m3prop004.aux",)),
        "m3prop005.lvt": Latex2eCase(("m3prop005.aux",), diagnostics=True),
        "m3regex003.lvt": Latex2eCase(("m3regex003.aux",), diagnostics=True),
        "m3regex011.lvt": Latex2eCase(diagnostics=True),
        "m3seq002.lvt": Latex2eCase(("m3seq002.aux",), diagnostics=True),
        "m3seq003.lvt": Latex2eCase(("m3seq003.aux",)),
        "m3seq004.lvt": Latex2eCase(("m3seq004.aux",)),
        "m3seq006.lvt": Latex2eCase(("m3seq006.aux",)),
        "m3seq007.lvt": Latex2eCase(("m3seq007.aux",)),
        "m3seq008.lvt": Latex2eCase(("m3seq008.aux",)),
        "m3skip004.lvt": Latex2eCase(("m3skip004.aux",), diagnostics=True),
        "m3skip006.lvt": Latex2eCase(("m3skip006.aux",), diagnostics=True),
        "m3sort002.lvt": Latex2eCase(("m3sort002.aux",)),
        "m3str-convert003.lvt": Latex2eCase(("m3str-convert003.aux",)),
        "m3str-convert005.lvt": Latex2eCase(("m3str-convert005.aux",)),
        "m3str-convert006.lvt": Latex2eCase(("m3str-convert006.aux",)),
        "m3str-format001.lvt": Latex2eCase(("m3str-format001.aux",), diagnostics=True),
        "m3str001.lvt": Latex2eCase(("m3str001.aux",)),
        "m3str004.lvt": Latex2eCase(("m3str004.aux",)),
        "m3text-utils001.lvt": Latex2eCase(diagnostics=True),
        "m3text004.lvt": Latex2eCase(),
        "m3text006.lvt": Latex2eCase(),
        "m3text007.lvt": Latex2eCase(),
        "m3tl-build001.lvt": Latex2eCase(("m3tl-build001.aux",), diagnostics=True),
        "m3tl002.lvt": Latex2eCase(("m3tl002.aux",)),
        "m3tl003.lvt": Latex2eCase(("m3tl003.aux",)),
        "m3tl004.lvt": Latex2eCase(("m3tl004.aux",)),
        "m3tl006.lvt": Latex2eCase(("m3tl006.aux",)),
        "m3tl007.lvt": Latex2eCase(("m3tl007.aux",)),
        "m3tl008.lvt": Latex2eCase(("m3tl008.aux",)),
        "m3tl009.lvt": Latex2eCase(("m3tl009.aux",)),
        "m3tl010.lvt": Latex2eCase(),
        "m3tl011.lvt": Latex2eCase(("m3tl011.aux",)),
        "m3tl015.lvt": Latex2eCase(("m3tl015.aux",), diagnostics=True),
        "m3token002.lvt": Latex2eCase(("m3token002.aux",), diagnostics=True),
        "m3token003.lvt": Latex2eCase(("m3token003.aux",)),
        "m3token005.lvt": Latex2eCase(("m3token005.aux",)),
        "m3unicode001.lvt": Latex2eCase(("m3unicode001.aux",)),
        "m3bitset001.lvt": Latex2eCase(diagnostics=True),
        "m3bitset002.lvt": Latex2eCase(diagnostics=True),
        "m3clist007.lvt": Latex2eCase(diagnostics=True),
        "m3file002.lvt": Latex2eCase(diagnostics=True),
        "m3keys006.lvt": Latex2eCase(diagnostics=True),
        "m3peek003.lvt": Latex2eCase(diagnostics=True),
        "m3prop006.lvt": Latex2eCase(diagnostics=True),
        "m3regex001.lvt": Latex2eCase(diagnostics=True),
        "m3regex010.lvt": Latex2eCase(diagnostics=True),
        "m3skip003.lvt": Latex2eCase(diagnostics=True),
        "m3str003.lvt": Latex2eCase(diagnostics=True),
        "m3text001.lvt": Latex2eCase(diagnostics=True),
        "m3text002.lvt": Latex2eCase(diagnostics=True),
        "m3text005.lvt": Latex2eCase(diagnostics=True),
        "m3tl-analysis002.lvt": Latex2eCase(diagnostics=True),
        "m3tl001.lvt": Latex2eCase(),
        "m3tlist002.lvt": Latex2eCase(diagnostics=True),
        "m3box002.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "m3prg001.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "m3basics001.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "m3prg005.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "m3peek002.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "m3basics002.lvt": Latex2eCase(diagnostics=True),
        "m3cctab003.lvt": Latex2eCase(diagnostics=True),
        "m3clist002.lvt": Latex2eCase(diagnostics=True),
        "m3expan001.lvt": Latex2eCase(diagnostics=True),
        "m3expan002.lvt": Latex2eCase(diagnostics=True),
        "m3expan004.lvt": Latex2eCase(diagnostics=True),
        "m3flag001.lvt": Latex2eCase(diagnostics=True),
        "m3flag002.lvt": Latex2eCase(diagnostics=True),
        "m3fp-assign001.lvt": Latex2eCase(diagnostics=True),
        "m3fp-convert003.lvt": Latex2eCase(diagnostics=True),
        "m3fp-traps001.lvt": Latex2eCase(diagnostics=True),
        "m3fp001.lvt": Latex2eCase(diagnostics=True),
        "m3fparray001.lvt": Latex2eCase(diagnostics=True),
        "m3intarray001.lvt": Latex2eCase(diagnostics=True),
        "m3ior001.lvt": Latex2eCase(diagnostics=True),
        "m3ior002.lvt": Latex2eCase(diagnostics=True),
        "m3keys001.lvt": Latex2eCase(diagnostics=True),
        "m3keys003.lvt": Latex2eCase(diagnostics=True),
        "m3keys007.lvt": Latex2eCase(diagnostics=True),
        "m3msg003.lvt": Latex2eCase(diagnostics=True),
        "m3prg002.lvt": Latex2eCase(diagnostics=True),
        "m3prop007.lvt": Latex2eCase(diagnostics=True),
        "m3prop008.lvt": Latex2eCase(diagnostics=True),
        "m3quark001.lvt": Latex2eCase(diagnostics=True),
        "m3quark002.lvt": Latex2eCase(diagnostics=True),
        "m3regex006.lvt": Latex2eCase(diagnostics=True),
        "m3regex007.lvt": Latex2eCase(diagnostics=True),
        "m3regex009.lvt": Latex2eCase(diagnostics=True),
        "m3regex012.lvt": Latex2eCase(diagnostics=True),
        "m3seq005.lvt": Latex2eCase(diagnostics=True),
        "m3skip005.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "m3str-convert002.lvt": Latex2eCase(diagnostics=True),
        "m3keys008.lvt": Latex2eCase(diagnostics=True),
        "m3show002.lvt": Latex2eCase(diagnostics=True),
        "m3compare001.lvt": Latex2eCase(diagnostics=True),
    }, upstream="latex3", checkruns=1),
    "l3build-latex2e-tools": Latex2eSuite("required/tools", {
        "github-0042.lvt": Latex2eCase(("github-0042.aux",), typeset=True),
        "github-0053.lvt": Latex2eCase(("github-0053.aux",), typeset=True),
        "github-0102-tools.lvt": Latex2eCase(("github-0102-tools.aux",), typeset=True),
        "github-0148.lvt": Latex2eCase(("github-0148.aux",), typeset=True),
        "github-0152.lvt": Latex2eCase(("github-0152.aux",), typeset=True),
        "github-0237.lvt": Latex2eCase(("github-0237.aux",), typeset=True),
        "github-0270.lvt": Latex2eCase(("github-0270.aux",), typeset=True),
        "github-0297-rollback.lvt": Latex2eCase(("github-0297-rollback.aux",), typeset=True),
        "github-0297.lvt": Latex2eCase(("github-0297.aux",), typeset=True),
        "github-0322.lvt": Latex2eCase(("github-0322.aux",), typeset=True),
        "github-0614.lvt": Latex2eCase(("github-0614.aux",), typeset=True),
        "github-0822.lvt": Latex2eCase(),
        "github-1160.lvt": Latex2eCase(("github-1160.aux",), typeset=True),
        "github-1323.lvt": Latex2eCase(("github-1323.aux",), typeset=True),
        "github-1378.lvt": Latex2eCase(("github-1378.aux",), typeset=True, diagnostics=True),
        "github-1730.lvt": Latex2eCase(("github-1730.aux",), typeset=True),
        "github-1765.lvt": Latex2eCase(("github-1765.aux",), typeset=True),
        "github-2227.lvt": Latex2eCase(("github-2227.aux",), typeset=True),
        "sx121692.lvt": Latex2eCase(("sx121692.aux",), typeset=True),
        "sx231401.lvt": Latex2eCase(("sx231401.aux",), typeset=True),
        "sx68732.lvt": Latex2eCase(("sx68732.aux",), typeset=True, diagnostics=True),
        "tlb-multicol-003.lvt": Latex2eCase(("tlb-multicol-003.aux",), typeset=True),
        "tlb-tabularx-001.lvt": Latex2eCase(("tlb-tabularx-001.aux",), typeset=True),
        "tlb-xr-001.lvt": Latex2eCase(typeset=True),
        "tlb0560.lvt": Latex2eCase(("tlb0560.aux",), typeset=True),
        "tlb1571.lvt": Latex2eCase(("tlb1571.aux",), typeset=True),
        "tlb1828.lvt": Latex2eCase(("tlb1828.aux",), typeset=True),
        "tlb2149.lvt": Latex2eCase(("tlb2149.aux",), typeset=True),
        "tlb2632.lvt": Latex2eCase(("tlb2632.aux",), typeset=True),
        "tlb3722.lvt": Latex2eCase(("tlb3722.aux",), typeset=True),
        "tlb3726.lvt": Latex2eCase(("tlb3726.aux",), typeset=True),
        "tlb3747.lvt": Latex2eCase(("tlb3747.aux",), typeset=True),
        "tlb3747e.lvt": Latex2eCase(("tlb3747e.aux",), typeset=True),
        "tlb4200.lvt": Latex2eCase(("tlb4200.aux",), typeset=True),
        "tub-38-02-fmi.lvt": Latex2eCase(("tub-38-02-fmi.aux",), typeset=True, diagnostics=True),
        "tlb-trace-001.lvt": Latex2eCase(("tlb-trace-001.aux",), typeset=True, diagnostics=True),
        "tlb3572.lvt": Latex2eCase(diagnostics=True),
        "github-0766.lvt": Latex2eCase(("github-0766.aux",), typeset=True, diagnostics=True),
        "sx197130.lvt": Latex2eCase(("sx197130.aux",), typeset=True, diagnostics=True),
        "tlb-multicol-002.lvt": Latex2eCase(("tlb-multicol-002.aux",), typeset=True, compare_final_pass=True),
        "tlb-multicol-004.lvt": Latex2eCase(("tlb-multicol-004.aux",), typeset=True, compare_final_pass=True),
        "tlb2131.lvt": Latex2eCase(("tlb2131.aux",), typeset=True, compare_final_pass=True),
        "tlb4173.lvt": Latex2eCase(("tlb4173.aux",), typeset=True, compare_final_pass=True),
        "tlb3476.lvt": Latex2eCase(("tlb3476.aux",), typeset=True, diagnostics=True),
        "github-0131.lvt": Latex2eCase(("github-0131.aux",), typeset=True),
        "github-2112.lvt": Latex2eCase(("github-2112.aux",), diagnostics=True),
        "tlb-multicol-006.lvt": Latex2eCase(diagnostics=True),
        "tlb-multicol-eisuke.lvt": Latex2eCase(("tlb-multicol-eisuke.aux",), typeset=True),
        "github-1128.lvt": Latex2eCase(("github-1128.aux",), typeset=True, pdf_output=True),
        "github-1245.lvt": Latex2eCase(("github-1245.aux",), typeset=True, pdf_output=True),
        "tlb4159.lvt": Latex2eCase(("tlb4159.aux",), typeset=True, compare_final_pass=True),
        "github-1002.lvt": Latex2eCase(
            ("github-1002.aux",), typeset=True, pdf_output=True),
    }, TOOLS_PACKAGE, checkruns=3, testfiles="testfiles", support_trees=(
        ("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
        ("required/tools/testfiles/support", ("**/*",)))),
    "l3build-latex2e-tools-search": Latex2eSuite("required/tools", {
        "xr-properties-6.lvt": Latex2eCase(("test-aux6.aux", "xr-properties-6.aux"),
                                          typeset=True, diagnostics=True),
        "tlb2563.lvt": Latex2eCase(("tlb2563.aux", "tlb2563.idx"), typeset=True, pdf_output=True),
        "tlb-varioref-001.lvt": Latex2eCase(
            ("tlb-varioref-001.aux",), typeset=True, compare_final_pass=True),
        "tlb-varioref-002.lvt": Latex2eCase(
            ("tlb-varioref-002.aux",), typeset=True, compare_final_pass=True),
        "tlb2968.lvt": Latex2eCase(("tlb2968.aux", "tlb2968.idx"), typeset=True, pdf_output=True),
        "xr-newlabel-1-v5.lvt": Latex2eCase(
            ("test-aux1.aux", "test-aux2.aux", "test-aux3.aux", "xr-newlabel-1-v5.aux"),
            typeset=True, diagnostics=True, pdf_output=True),
        "xr-newlabel-1.lvt": Latex2eCase(
            ("test-aux1.aux", "test-aux2.aux", "test-aux3.aux", "xr-newlabel-1.aux"),
            typeset=True, diagnostics=True, pdf_output=True),
        "xr-newlabel-5.lvt": Latex2eCase(
            ("test-aux3.aux", "test-aux4.aux", "test-aux5.aux", "xr-newlabel-5.aux"),
            typeset=True, diagnostics=True, pdf_output=True),
    }, TOOLS_SEARCH_PACKAGE, checkruns=3, testfiles="testfiles-search",
        config="config-search.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),)),
    "l3build-latex2e-tools-legacy": Latex2eSuite("required/tools", {
        "github-0212.lvt": Latex2eCase(("github-0212.aux",), typeset=True, diagnostics=True),
    }, TOOLS_LEGACY_PACKAGE, checkruns=3, testfiles="testfiles-legacy",
        config="config-legacy.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),)),
    "l3build-latex2e-cyrillic": Latex2eSuite("required/cyrillic", {
        "tlb2888.lvt": Latex2eCase(diagnostics=True),
    }, CYRILLIC_PACKAGE, checkruns=2,
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),)),
    "l3build-latex2e-graphics": Latex2eSuite("required/graphics", {
        "endlinechar-gh286.lvt": Latex2eCase(("endlinechar-gh286.aux",), typeset=True),
        "github-0355.lvt": Latex2eCase(),
        "github-0776-rollback-2019-09-30.lvt": Latex2eCase(),
        "github-0776-rollback-2021-11-15.lvt": Latex2eCase(),
        "github-0776.lvt": Latex2eCase(),
        "github-0901.lvt": Latex2eCase(("github-0901.aux",), typeset=True),
        "mathcolor-01.lvt": Latex2eCase(("mathcolor-01.aux",), typeset=True),
        "mathcolor-02.lvt": Latex2eCase(("mathcolor-02.aux",), typeset=True),
        "mathcolor-03.lvt": Latex2eCase(("mathcolor-03.aux",), typeset=True),
        "mathcolor-04.lvt": Latex2eCase(("mathcolor-04.aux",), typeset=True, diagnostics=True),
        "robust-color-gh208.lvt": Latex2eCase(("robust-color-gh208.aux",), typeset=True),
        "robust-graphics-gh208.lvt": Latex2eCase(("robust-graphics-gh208.aux",), typeset=True),
        "robust-graphicx-gh208.lvt": Latex2eCase(("robust-graphicx-gh208.aux",), typeset=True),
        "tlb-scale-001.lvt": Latex2eCase(),
        "tlb3446.lvt": Latex2eCase(("tlb3446.aux",), typeset=True),
        "tlb3635.lvt": Latex2eCase(),
        "tlb-clubpenalty-001.lvt": Latex2eCase(("tlb-clubpenalty-001.aux",), typeset=True, diagnostics=True),
        "github-0516.lvt": Latex2eCase(("graph-test.1",), diagnostics=True),
        "github-0178.lvt": Latex2eCase(("github-0178.aux",), typeset=True, diagnostics=True),
    }, GRAPHICS_PACKAGE, testfiles="testfiles", support_trees=(
        ("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
        ("required/graphics/testfiles/support", ("**/*",)))),
    "l3build-latex3-xparse": Latex2eSuite("l3packages/xparse", {
        "xparse000.lvt": Latex2eCase(),
        "xparse007.lvt": Latex2eCase(),
        "xparse008.lvt": Latex2eCase(),
        "xparse002.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "xparse001.lvt": Latex2eCase(("xparse001.aux",), typeset=True, diagnostics=True),
        "xparse003.lvt": Latex2eCase(("xparse003.aux",), typeset=True, diagnostics=True),
        "xparse004.lvt": Latex2eCase(("xparse004.aux",), typeset=True, diagnostics=True),
        "xparse005.lvt": Latex2eCase(("xparse005.aux",), typeset=True, diagnostics=True),
        "xparse006.lvt": Latex2eCase(typeset=True, diagnostics=True),
        "xparse009.lvt": Latex2eCase(diagnostics=True),
    }, Latex2ePackage(
        ("*.dtx", "*.ins", "*-????-??-??.sty", "xparse-generic.tex"),
        ("xparse.ins",),
        ("xparse.sty", "xparse.ltx", "xparse-generic.tex"),
        (),
    ), upstream="latex3", checkruns=1),
    "l3build-latex3-xtemplate": Latex2eSuite("l3packages/xtemplate", {
        "xtemplate000.lvt": Latex2eCase(),
        "xtemplate002.lvt": Latex2eCase(),
        "xtemplate005.lvt": Latex2eCase(),
        "xtemplate006.lvt": Latex2eCase(diagnostics=True),
        "xtemplate001.lvt": Latex2eCase(("xtemplate001.aux",), typeset=True, diagnostics=True),
        "xtemplate003.lvt": Latex2eCase(("xtemplate003.aux",), typeset=True, diagnostics=True),
        "xtemplate004.lvt": Latex2eCase(("xtemplate004.aux",), typeset=True, diagnostics=True),
    }, Latex2ePackage(
        ("*.dtx", "*.ins", "*-????-??-??.sty"),
        ("xtemplate.ins",),
        ("xtemplate.sty",),
        (),
    ), upstream="latex3", checkruns=1),
    "l3build-latex3-xfp": Latex2eSuite("l3packages/xfp", {
        "xfp000.lvt": Latex2eCase(),
    }, Latex2ePackage(
        ("*.dtx", "*.ins"),
        ("xfp.ins",),
        ("xfp.sty",),
        (),
    ), upstream="latex3", checkruns=1),
    "l3build-latex3-l3keys2e": Latex2eSuite("l3packages/l3keys2e", {
        "m3keys2e000.lvt": Latex2eCase(),
    }, Latex2ePackage(
        ("*.dtx", "*.ins"),
        ("l3keys2e.ins",),
        ("l3keys2e.sty",),
        (),
    ), upstream="latex3", checkruns=1),
    "l3build-latex3-xcoffins": Latex2eSuite("l3experimental/xcoffins", {
        "xcoffins000.lvt": Latex2eCase(),
    }, Latex2ePackage(
        ("*.dtx", "*.ins"),
        ("xcoffins.ins",),
        ("xcoffins.sty",),
        (),
    ), upstream="latex3", checkruns=1),
    "l3build-latex3-backend": Latex2eSuite("l3kernel", {
        "d3dvipdfmx.lvt": Latex2eCase(diagnostics=True),
        "d3dvips.lvt": Latex2eCase(diagnostics=True),
        "d3dvisvgm.lvt": Latex2eCase(("d3dvisvgm.aux",), typeset=True, diagnostics=True),
    }, upstream="latex3", checkruns=1, testfiles="testfiles-backend",
        config="config-backend.lua",
        support_trees=(("l3kernel/testfiles-backend/support", ("**/*",)),)),
    "l3build-latex2e-doc": Latex2eSuite("base", {
        "github-0750.lvt": Latex2eCase(diagnostics=True),
        "github-0205.lvt": Latex2eCase(("github-0205.aux",), typeset=True, diagnostics=True),
        "github-0023.lvt": Latex2eCase(("github-0023.aux",), typeset=True),
        "github-0075.lvt": Latex2eCase(("github-0075.aux",), typeset=True),
    }, TOOLS_PACKAGE, checkruns=2, testfiles="testfiles-doc", config="config-doc.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                       ("base/testfiles/helpers", ("*",)))),
    "l3build-latex2e-legacy": Latex2eSuite("base", {
        "github-1333-rollback.lvt": Latex2eCase(),
        "github-0069.lvt": Latex2eCase(("github-0069.aux",), typeset=True),
        "tlb-textcomp-005.lvt": Latex2eCase(("tlb-textcomp-005.aux",), typeset=True),
        "github-0663.lvt": Latex2eCase(("github-0663.aux",)),
        "github-0255.lvt": Latex2eCase(("github-0255.aux",), typeset=True),
        "github-0255-2019.lvt": Latex2eCase(("github-0255-2019.aux",), typeset=True),
        "github-0484.lvt": Latex2eCase(("github-0484.aux",), typeset=True, pdf_output=True),
        "github-0723.lvt": Latex2eCase(
            ("github-0723.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "github-0762.lvt": Latex2eCase(
            ("github-0762.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "tl2e7.lvt": Latex2eCase(("tl2e7.aux",), typeset=True),
        "tlb-textcomp-001.lvt": Latex2eCase(("tlb-textcomp-001.aux",), typeset=True),
        "tlb-textcomp-002.lvt": Latex2eCase(("tlb-textcomp-002.aux",), typeset=True),
        "utf8-test-002.lvt": Latex2eCase(pdf_output=True),
    }, CYRILLIC_PACKAGE, checkruns=2, testfiles="testfiles-legacy", config="config-legacy.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                       ("base/testfiles/helpers", ("*",)))),
    "l3build-latex2e-search": Latex2eSuite("base", {
        "tlb-nfssaxes-003.lvt": Latex2eCase(("tlb-nfssaxes-003.aux",)),
        "github-0277b.lvt": Latex2eCase(("github-0277b.aux",), typeset=True),
        "github-0621.lvt": Latex2eCase(("github-0621.aux",), compare_final_pass=True),
    }, checkruns=2, testfiles="testfiles-search", config="config-search.lua",
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),)),
    "l3build-latex2e-firstaid": Latex2eSuite("required/firstaid", {
        "firstaid-000.lvt": Latex2eCase(),
    }, FIRSTAID_DEPENDENCY_PACKAGE, checkruns=2,
        support_trees=(("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),)),
    "l3build-latex2e-latex-lab": Latex2eSuite("required/latex-lab", {
        "documentmetadata-support-002-language.lvt": Latex2eCase(),
        "gh-tagging998.lvt": Latex2eCase(("gh-tagging998.aux",), compare_final_pass=True),
        "tlb-context-002.lvt": Latex2eCase(("tlb-context-002.aux",), compare_final_pass=True),
        "gh-tagging994.lvt": Latex2eCase(
            ("gh-tagging994.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-gh34.lvt": Latex2eCase(
            ("tagging-gh34.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "new-or-001.lvt": Latex2eCase(
            typeset=True, diagnostics=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=4, support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-OR": Latex2eSuite("required/latex-lab", {
        "footmisc-005-tagging-off.lvt": Latex2eCase(
            ("footmisc-005-tagging-off.aux",), typeset=True,
            compare_final_pass=True, pdf_output=True),
        "footmisc-005.lvt": Latex2eCase(
            ("footmisc-005.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-001.lvt": Latex2eCase(
            ("tagging-001.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=2, testfiles="testfiles-OR",
        config="config-OR.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-firstaid": Latex2eSuite("required/latex-lab", {
        "test-amsthm-835.lvt": Latex2eCase(
            ("test-amsthm-835.aux",), typeset=True,
            compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=4, testfiles="testfiles-firstaid",
        config="config-firstaid.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-footnote": Latex2eSuite("required/latex-lab", {
        "check-declarations.lvt": Latex2eCase(("check-declarations.aux",), typeset=True),
        "footnote-float-above.lvt": Latex2eCase(
            ("footnote-float-above.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-twocol-floats-000.lvt": Latex2eCase(
            ("footmisc-twocol-floats-000.aux",), typeset=True, pdf_output=True),
        "footnote-patches-failed.lvt": Latex2eCase(
            ("footnote-patches-failed.aux",), typeset=True, diagnostics=True,
            compare_final_pass=True, pdf_output=True),
        "footmisc-000.lvt": Latex2eCase(typeset=True, pdf_output=True),
        "footmisc-009-multiple.lvt": Latex2eCase(
            ("footmisc-009-multiple.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-011-para.lvt": Latex2eCase(
            ("footmisc-011-para.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-000.lvt": Latex2eCase(
            ("footmisc-floats-000.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-001.lvt": Latex2eCase(
            ("footmisc-floats-001.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-002.lvt": Latex2eCase(
            ("footmisc-floats-002.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-003.lvt": Latex2eCase(
            ("footmisc-floats-003.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-004.lvt": Latex2eCase(
            ("footmisc-floats-004.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-005.lvt": Latex2eCase(
            ("footmisc-floats-005.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-abovefloats-flushbottom.lvt": Latex2eCase(
            ("footmisc-floats-abovefloats-flushbottom.aux",), typeset=True,
            compare_final_pass=True, pdf_output=True),
        "footmisc-floats-abovefloats.lvt": Latex2eCase(
            ("footmisc-floats-abovefloats.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "footmisc-floats-latex-flushbottom.lvt": Latex2eCase(
            ("footmisc-floats-latex-flushbottom.aux",), typeset=True, pdf_output=True),
        "footmisc-floats-latex.lvt": Latex2eCase(
            ("footmisc-floats-latex.aux",), typeset=True, pdf_output=True),
        "footmisc-symbols-001.lvt": Latex2eCase(
            ("footmisc-symbols-001.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "footmisc-symbols-002.lvt": Latex2eCase(
            ("footmisc-symbols-002.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "footmisc-twocol-floats-latex-flushbottom.lvt": Latex2eCase(
            ("footmisc-twocol-floats-latex-flushbottom.aux",), typeset=True, pdf_output=True),
        "footmisc-twocol-floats-latex.lvt": Latex2eCase(
            ("footmisc-twocol-floats-latex.aux",), typeset=True, pdf_output=True),
        "tagging-845.lvt": Latex2eCase(
            ("tagging-845.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=2, testfiles="testfiles-footnote",
        config="config-footnote.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-math": Latex2eSuite("required/latex-lab", {
        "mathcapture-003.lvt": Latex2eCase(("mathcapture-003.aux",), typeset=True),
        "mathcapture-015.lvt": Latex2eCase(("mathcapture-015.aux",), typeset=True),
        "mathcapture-016.lvt": Latex2eCase(
            ("mathcapture-016.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "mtag-005-intertext.lvt": Latex2eCase(
            ("mtag-005-intertext.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-762.lvt": Latex2eCase(
            ("tagging-762.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-809.lvt": Latex2eCase(
            ("tagging-809.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=2, testfiles="testfiles-math",
        config="config-math.lua",
        support_trees=(*LATEXLAB_SUPPORT_TREES,
                       ("required/latex-lab/testfiles-math/support", ("*",)))),
    "l3build-latex2e-latex-lab-block": Latex2eSuite("required/latex-lab", {
        "blocks-gh2015.lvt": Latex2eCase(("blocks-gh2015.aux",), typeset=True),
        "blocks-quote-03.lvt": Latex2eCase(
            ("blocks-quote-03.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "blocks-verse-01.lvt": Latex2eCase(
            ("blocks-verse-01.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-0996.lvt": Latex2eCase(
            ("tagging-0996.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-1276.lvt": Latex2eCase(
            ("tagging-1276.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-1279.lvt": Latex2eCase(
            ("tagging-1279.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-1328.lvt": Latex2eCase(
            ("tagging-1328.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "blocks-alltt.lvt": Latex2eCase(
            ("blocks-alltt.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "blocks-item-02.lvt": Latex2eCase(
            ("blocks-item-02.aux",), typeset=True, diagnostics=True,
            compare_final_pass=True, pdf_output=True),
        "blocks-item-03.lvt": Latex2eCase(
            ("blocks-item-03.aux",), typeset=True, diagnostics=True,
            compare_final_pass=True, pdf_output=True),
        "blocks-verbatim-02.lvt": Latex2eCase(
            ("blocks-verbatim-02.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "problem-blocks-tabbing.lvt": Latex2eCase(
            ("problem-blocks-tabbing.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "tagging-0730.lvt": Latex2eCase(
            ("tagging-0730.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "blocks-key-handling.lvt": Latex2eCase(
            ("blocks-key-handling.aux",), typeset=True, diagnostics=True, pdf_output=True),
        "blocks-verbatim-03.lvt": Latex2eCase(
            ("blocks-verbatim-03.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=3, testfiles="testfiles-block",
        config="config-block.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-sec": Latex2eSuite("required/latex-lab", {
        "tagging-1521.lvt": Latex2eCase(
            ("tagging-1521.aux",), typeset=True, diagnostics=True,
            compare_final_pass=True, pdf_output=True),
        "test-gh725-opt-arg.lvt": Latex2eCase(
            ("test-gh725-opt-arg.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "test-gh830-comma.lvt": Latex2eCase(
            ("test-gh830-comma.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "test-prefix.lvt": Latex2eCase(
            ("test-prefix.aux",), typeset=True, diagnostics=True,
            compare_final_pass=True, pdf_output=True),
        "test-report-gh1984.lvt": Latex2eCase(
            ("test-report-gh1984.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "test-runin.lvt": Latex2eCase(
            ("test-runin.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "test-sec-running.lvt": Latex2eCase(
            ("test-sec-running.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "test-startsection-def.lvt": Latex2eCase(
            ("test-startsection-def.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=3, testfiles="testfiles-sec",
        config="config-sec.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-table-pdftex": Latex2eSuite("required/latex-lab", {
        "table-001.lvt": Latex2eCase(
            ("table-001.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-002.lvt": Latex2eCase(
            ("table-002.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-003.lvt": Latex2eCase(
            ("table-003.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-004-tabularx.lvt": Latex2eCase(
            ("table-004-tabularx.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-005.lvt": Latex2eCase(
            ("table-005.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-006-longtable.lvt": Latex2eCase(
            ("table-006-longtable.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-007-longtable.lvt": Latex2eCase(
            ("table-007-longtable.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-008-disable.lvt": Latex2eCase(
            ("table-008-disable.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-008-multi.lvt": Latex2eCase(
            ("table-008-multi.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-009.lvt": Latex2eCase(
            ("table-009.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-012-caption.lvt": Latex2eCase(
            ("table-012-caption.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-016-math.lvt": Latex2eCase(
            ("table-016-math.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "table-026-multirow.lvt": Latex2eCase(
            ("table-026-multirow.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=2, testfiles="testfiles-table-pdftex",
        config="config-table-pdftex.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-float": Latex2eSuite("required/latex-lab", {
        "float-001.lvt": Latex2eCase(
            ("float-001.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "float-002.lvt": Latex2eCase(
            ("float-002.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "float-003.lvt": Latex2eCase(
            ("float-003.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "float-007-gh55.lvt": Latex2eCase(
            ("float-007-gh55.aux", "float-007-gh55.lof"), typeset=True,
            compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=3, testfiles="testfiles-float",
        config="config-float.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-bib": Latex2eSuite("required/latex-lab", {
        "bib-001.lvt": Latex2eCase(
            ("bib-001.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
        "bib-003.lvt": Latex2eCase(
            ("bib-003.aux",), typeset=True, compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=4, testfiles="testfiles-bib",
        config="config-bib.lua",
        support_trees=(*LATEXLAB_SUPPORT_TREES,
                       ("required/latex-lab/testfiles-bib/support", ("*",)))),
    "l3build-latex2e-latex-lab-minipage": Latex2eSuite("required/latex-lab", {
        "minipage-005-footnote.lvt": Latex2eCase(
            ("minipage-005-footnote.aux",), typeset=True,
            compare_final_pass=True, pdf_output=True),
        "text-phantom.lvt": Latex2eCase(
            ("text-phantom.aux",), typeset=True,
            compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=3, testfiles="testfiles-minipage",
        config="config-minipage.lua", support_trees=LATEXLAB_SUPPORT_TREES),
    "l3build-latex2e-latex-lab-toc": Latex2eSuite("required/latex-lab", {
        "toc-math-leaders.lvt": Latex2eCase(
            ("toc-math-leaders.aux", "toc-math-leaders.toc"), typeset=True,
            compare_final_pass=True, pdf_output=True),
    }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=3, testfiles="testfiles-toc",
        config="config-toc.lua",
        support_trees=(*LATEXLAB_SUPPORT_TREES,
                       ("required/latex-lab/testfiles-toc/support", ("*",)))),
    "l3build-latex2e-base-xparse": Latex2eSuite("base", {
        "github-1022.lvt": Latex2eCase(
            ("github-1022.aux",), typeset=True, diagnostics=True,
            compare_final_pass=True),
    }, checkruns=2, support_trees=(
        ("support", LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
        ("base/testfiles/helpers", ("*",)),
        LATEX2E_XPARSE_TREE, LATEX2E_GRAPHICS_DEF_TREE)),
    "l3build-latex2e-ltcmd-xparse": Latex2eSuite("base", {
        "ltcmd006.lvt": Latex2eCase(diagnostics=True),
        "ltcmd007.lvt": Latex2eCase(diagnostics=True),
    }, checkruns=1, testfiles="testfiles-ltcmd", config="config-ltcmd.lua",
        support_trees=(("support", ("*",)), LATEX2E_XPARSE_TREE)),
    "l3build-latex2e-latex-lab-float-xparse": Latex2eSuite(
        "required/latex-lab", {
            "float-005-double.lvt": Latex2eCase(
                ("float-005-double.aux",), typeset=True,
                compare_final_pass=True, pdf_output=True),
        }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=3, testfiles="testfiles-float",
        config="config-float.lua",
        support_trees=(*LATEXLAB_SUPPORT_TREES,
                       LATEX2E_XPARSE_TREE, LATEX2E_GRAPHICS_DEF_TREE)),
    "l3build-latex2e-latex-lab-footnote-xparse": Latex2eSuite(
        "required/latex-lab", {
            "footmisc-012-side.lvt": Latex2eCase(
                ("footmisc-012-side.aux",), typeset=True,
                compare_final_pass=True, pdf_output=True),
        }, LATEXLAB_DEPENDENCY_PACKAGE, checkruns=2, testfiles="testfiles-footnote",
        config="config-footnote.lua",
        support_trees=(*LATEXLAB_SUPPORT_TREES,
                       LATEX2E_XPARSE_TREE, LATEX2E_GRAPHICS_DEF_TREE)),
    "l3build-testfiles": Latex2eSuite("", {
        "02-OMIT.lvt": Latex2eCase(),
    }, L3BUILD_REGRESSION_PACKAGE, upstream="l3build", checkruns=1,
        support_trees=(("testfiles/support", ("regression-test.cfg",)),)),
    "l3build-example-simple-flat": l3build_example_suite(
        "examples/Simple-Flat", "examples/Simple-Flat", "simple-flat"),
    "l3build-example-simple-tree": l3build_example_suite(
        "examples/Simple-Tree", "examples/Simple-Tree/code", "simple-tree"),
    "l3build-example-bundle-flat-module-one": l3build_example_suite(
        "examples/Bundle-Flat/Module-One", "examples/Bundle-Flat/Module-One", "module-one"),
    "l3build-example-bundle-flat-module-two": l3build_example_suite(
        "examples/Bundle-Flat/Module-Two", "examples/Bundle-Flat/Module-Two", "module-two"),
    "l3build-example-bundle-tree-module-one": l3build_example_suite(
        "examples/Bundle-Tree/Module-One", "examples/Bundle-Tree/Module-One/code", "module-one"),
    "l3build-example-bundle-tree-module-two": l3build_example_suite(
        "examples/Bundle-Tree/Module-Two", "examples/Bundle-Tree/Module-Two/code", "module-two"),
}
PROFILES = {"native-pdf", "source-initex", "source-format", "l3build-plain", *LATEX2E_SUITES}


class ContractError(Exception):
    pass


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def report_value(value):
    if isinstance(value, dict):
        return {key: report_value(item) for key, item in value.items() if key not in {"stdout", "stderr"}}
    if isinstance(value, list):
        return [report_value(item) for item in value]
    return value


def within(root, relative):
    relative = Path(relative)
    if relative.is_absolute() or ".." in relative.parts:
        raise ContractError(f"expected a contained relative path: {relative}")
    result = (root / relative).resolve()
    if not result.is_relative_to(root.resolve()):
        raise ContractError(f"path escapes its workspace: {relative}")
    return result


def load_cases(manifest, catalog):
    value = json.loads(manifest.read_text(encoding="utf-8"))
    if value.get("version") != 1 or not isinstance(value.get("cases"), list):
        raise ContractError("manifest requires version:1 and a cases array")
    cases = [(case, False) for case in value["cases"]]
    if catalog.exists():
        value = json.loads(catalog.read_text(encoding="utf-8"))
        if value.get("version") != 1 or not isinstance(value.get("cases"), list):
            raise ContractError("upstream catalog requires version:1 and a cases array")
        cases.extend((case, True) for case in value["cases"])
    seen = set()
    result = []
    for original, upstream in cases:
        if not isinstance(original, dict):
            raise ContractError("each case must be an object")
        case = dict(original)
        identity = case.get("id")
        if not isinstance(identity, str) or not re.fullmatch(r"[A-Za-z0-9_.-]+", identity):
            raise ContractError(f"invalid case id: {identity!r}")
        if identity in seen:
            raise ContractError(f"duplicate case id: {identity}")
        seen.add(identity)
        case["catalogEntry"] = upstream
        case["adapted"] = not upstream or isinstance(case.get("adapter"), dict)
        if upstream and case["adapted"]:
            adapter = case["adapter"]
            unexpected = set(adapter) - ADAPTER_FIELDS
            if unexpected:
                raise ContractError(f"adapter cannot replace catalog identity or provenance fields: {sorted(unexpected)}")
            case.update(adapter)
        if case.get("purpose", "compatibility") not in {"compatibility", "reject", "unsupported"}:
            raise ContractError(f"unknown case purpose for {identity}: {case['purpose']!r}")
        result.append(case)
    return result


def case_counts(cases):
    upstream = sum(bool(case["catalogEntry"]) for case in cases)
    return {"local": len(cases) - upstream, "upstream": upstream, "total": len(cases)}


def scope_summary(scope):
    def counts(name):
        value = scope.get(name)
        return "not selected" if value is None else f"{value['local']} local + {value['upstream']} upstream ({value['total']} total)"
    selection = f"cases={scope['caseIds']!r}" if scope["caseIds"] else f"filter={scope['filter']!r}"
    presence = "present" if scope["catalogPresent"] else "absent"
    requirement = "required" if scope["catalogRequired"] else "optional for smoke"
    return (f"Inventory: {counts('inventory')}\n"
            f"Suite-eligible: {counts('suiteEligible')}; after filter: {counts('filtered')}; selected: {counts('selected')}\n"
            f"Selection: suite={scope['suite']}; {selection}; limit={scope['limit']}\n"
            f"Catalog: {presence}, {requirement}: {scope['catalogPath']}\n")


class WindowsOwnedJob:
    """A private kernel-owned process tree; closing the handle kills its members.

    The child is a gated Python wrapper, so assignment happens before it can
    create the requested executable. PID reuse and a parent exiting before its
    descendants cannot detach those descendants from this ownership boundary.
    """

    def __init__(self):
        import ctypes
        from ctypes import wintypes

        class BasicLimits(ctypes.Structure):
            _fields_ = [("processTime", ctypes.c_longlong), ("jobTime", ctypes.c_longlong),
                        ("flags", wintypes.DWORD), ("minimumWorkingSet", ctypes.c_size_t),
                        ("maximumWorkingSet", ctypes.c_size_t), ("activeProcessLimit", wintypes.DWORD),
                        ("affinity", ctypes.c_size_t), ("priorityClass", wintypes.DWORD),
                        ("schedulingClass", wintypes.DWORD)]

        class IoCounters(ctypes.Structure):
            _fields_ = [(name, ctypes.c_ulonglong) for name in ("readOperations", "writeOperations", "otherOperations", "readBytes", "writeBytes", "otherBytes")]

        class ExtendedLimits(ctypes.Structure):
            _fields_ = [("basic", BasicLimits), ("io", IoCounters),
                        ("processMemoryLimit", ctypes.c_size_t), ("jobMemoryLimit", ctypes.c_size_t),
                        ("peakProcessMemoryUsed", ctypes.c_size_t), ("peakJobMemoryUsed", ctypes.c_size_t)]

        class Accounting(ctypes.Structure):
            _fields_ = [("totalUserTime", ctypes.c_longlong), ("totalKernelTime", ctypes.c_longlong),
                        ("periodUserTime", ctypes.c_longlong), ("periodKernelTime", ctypes.c_longlong),
                        ("pageFaults", wintypes.DWORD), ("totalProcesses", wintypes.DWORD),
                        ("activeProcesses", wintypes.DWORD), ("terminatedProcesses", wintypes.DWORD)]

        self.ctypes, self.accounting = ctypes, Accounting
        self.api = ctypes.WinDLL("kernel32", use_last_error=True)
        signatures = {
            "CreateJobObjectW": ([ctypes.c_void_p, wintypes.LPCWSTR], wintypes.HANDLE),
            "SetInformationJobObject": ([wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD], wintypes.BOOL),
            "AssignProcessToJobObject": ([wintypes.HANDLE, wintypes.HANDLE], wintypes.BOOL),
            "QueryInformationJobObject": ([wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p], wintypes.BOOL),
            "TerminateJobObject": ([wintypes.HANDLE, wintypes.UINT], wintypes.BOOL),
            "CloseHandle": ([wintypes.HANDLE], wintypes.BOOL),
        }
        for name, (arguments, result) in signatures.items():
            function = getattr(self.api, name)
            function.argtypes, function.restype = arguments, result
        self.handle = self.api.CreateJobObjectW(None, None)
        if not self.handle:
            raise ContractError(f"cannot create owned Windows job: {ctypes.WinError(ctypes.get_last_error())}")
        limits = ExtendedLimits()
        limits.basic.flags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if not self.api.SetInformationJobObject(self.handle, 9, ctypes.byref(limits), ctypes.sizeof(limits)):
            error = ctypes.WinError(ctypes.get_last_error())
            self.close()
            raise ContractError(f"cannot configure owned Windows job: {error}")

    def assign(self, proc):
        if not self.api.AssignProcessToJobObject(self.handle, int(proc._handle)):
            raise ContractError(f"cannot assign gated process to owned Windows job: {self.ctypes.WinError(self.ctypes.get_last_error())}")

    def active(self):
        counters = self.accounting()
        if not self.api.QueryInformationJobObject(self.handle, 1, self.ctypes.byref(counters), self.ctypes.sizeof(counters), None):
            raise ContractError(f"cannot inspect owned Windows job: {self.ctypes.WinError(self.ctypes.get_last_error())}")
        return counters.activeProcesses

    def terminate(self):
        if not self.api.TerminateJobObject(self.handle, 125):
            raise ContractError(f"cannot terminate owned Windows job: {self.ctypes.WinError(self.ctypes.get_last_error())}")

    def close(self):
        if self.handle:
            self.api.CloseHandle(self.handle)
            self.handle = None


WINDOWS_GATE = """import os, sys
if os.read(0, 1) != b'G':
    sys.exit(125)
import subprocess
child = subprocess.Popen(sys.argv[2:], stdin=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)
with open(sys.argv[1], 'w', encoding='ascii') as record:
    record.write(str(child.pid))
sys.exit(child.wait())
"""


def posix_group_live(group):
    try:
        os.killpg(group, 0)
    except ProcessLookupError:
        return False
    # An orphan killed in a container can remain a zombie until PID 1 reaps it.
    # Zombies hold no executable work or inherited log files and are stopped.
    procfs = Path("/proc")
    if sys.platform.startswith("linux") and procfs.is_dir():
        found = False
        for member in procfs.iterdir():
            if not member.name.isdigit():
                continue
            try:
                fields = (member / "stat").read_text().rsplit(")", 1)[1].split()
                if int(fields[2]) == group:
                    found = True
                    if fields[0] not in {"Z", "X"}:
                        return True
            except (OSError, IndexError, ValueError):
                continue
        if found:
            return False
    try:
        os.killpg(group, 0)
    except ProcessLookupError:
        return False
    return True


def terminate_owned(proc, metadata, job=None):
    """Stop only this run's assigned job or newly created POSIX session group."""
    if job is not None:
        active = job.active()
        metadata["ownedJob"] = {"activeBeforeCleanup": active}
        if active:
            job.terminate()
        deadline = time.monotonic() + 10
        while job.active():
            if time.monotonic() >= deadline:
                raise ContractError("owned Windows job still has active processes after termination")
            time.sleep(.01)
        metadata["ownedJob"]["activeAfterCleanup"] = 0
    else:
        live = posix_group_live(proc.pid)
        metadata["ownedProcessGroup"] = {"id": proc.pid, "liveBeforeCleanup": live}
        if live:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        deadline = time.monotonic() + 10
        while posix_group_live(proc.pid):
            if time.monotonic() >= deadline:
                raise ContractError("owned POSIX process group still has live processes after termination")
            time.sleep(.01)
        metadata["ownedProcessGroup"]["liveAfterCleanup"] = False
    proc.wait(timeout=10)
    metadata["ownedTreeStopped"] = True


def run_process(args, cwd, artifacts, label, timeout, environment=None):
    if not isinstance(timeout, (int, float)) or not math.isfinite(timeout) or timeout <= 0:
        raise ContractError("process timeout must be finite and positive")
    metadata = {"argv": [str(arg) for arg in args], "cwd": str(cwd), "startedUtc": dt.datetime.now(dt.timezone.utc).isoformat()}
    stdout_path, stderr_path = artifacts / (label + ".stdout.log"), artifacts / (label + ".stderr.log")
    metadata.update(stdoutPath=str(stdout_path), stderrPath=str(stderr_path))
    record = artifacts / (label + ".process.json")
    child_record = (artifacts / (label + ".command-pid")).resolve()
    started = time.perf_counter()
    env = dict(os.environ, MKTEXPK="0", MKTEXTFM="0", MKTEXMF="0", TEXMFOUTPUT=str(cwd))
    if environment:
        env.update(environment)
        metadata["environment"] = environment
    job = None
    assigned = False
    proc = None
    with stdout_path.open("wb") as stdout, stderr_path.open("wb") as stderr:
        try:
            job = WindowsOwnedJob() if os.name == "nt" else None
            command = [sys.executable, "-I", "-S", "-c", WINDOWS_GATE, str(child_record), *metadata["argv"]] if job else metadata["argv"]
            proc = subprocess.Popen(
                command, cwd=cwd, stdin=subprocess.PIPE if job else subprocess.DEVNULL,
                stdout=stdout, stderr=stderr, env=env,
                creationflags=(subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW) if job else 0,
                start_new_session=not bool(job),
            )
            metadata["pid"] = proc.pid
            if job:
                job.assign(proc)
                assigned = True
                metadata["ownership"] = "Windows job; child execution gated until assignment"
            else:
                metadata["ownership"] = "new POSIX session and process group"
            write_json(record, metadata)
            if job:
                proc.stdin.write(b"G")
                proc.stdin.flush()
                proc.stdin.close()
            while proc.poll() is None:
                if time.perf_counter() - started > timeout:
                    metadata["timedOut"] = True
                    break
                if stdout_path.stat().st_size > MAX_LOG or stderr_path.stat().st_size > MAX_LOG:
                    metadata["logLimit"] = True
                    break
                time.sleep(0.025)
        finally:
            try:
                if proc is not None:
                    # Always clean the ownership boundary, even if the original
                    # parent has already exited and only descendants remain.
                    if job and not assigned:
                        proc.kill()
                        proc.wait(timeout=10)
                        metadata["gatedStartupStopped"] = True
                        metadata["ownedTreeStopped"] = True
                    else:
                        terminate_owned(proc, metadata, job)
            finally:
                if job:
                    job.close()
                if proc is not None:
                    if proc.poll() is None:
                        # Assignment failures occur while the wrapper is gated;
                        # it cannot have spawned an unowned command or child.
                        proc.kill()
                        proc.wait(timeout=10)
                    if proc.stdin and not proc.stdin.closed:
                        proc.stdin.close()
                    metadata.update(exit=proc.returncode, stopped=proc.poll() is not None,
                                    wallMs=(time.perf_counter() - started) * 1000)
                    if child_record.exists():
                        metadata["commandPid"] = int(child_record.read_text(encoding="ascii"))
                    write_json(record, metadata)
    if stdout_path.stat().st_size > MAX_LOG or stderr_path.stat().st_size > MAX_LOG:
        metadata["logLimit"] = True
    write_json(record, metadata)
    with stdout_path.open("rb") as output, stderr_path.open("rb") as diagnostic:
        metadata["stdout"] = output.read(MAX_LOG).decode("utf-8", errors="replace")
        metadata["stderr"] = diagnostic.read(MAX_LOG).decode("utf-8", errors="replace")
    return metadata


def stream_bytes(obj):
    match = re.search(rb"\bstream\r?\n", obj)
    length = re.search(rb"/Length\s+(\d+)\b", obj[:match.start()] if match else obj)
    if not match or not length or b"/Filter" in obj[:match.start()]:
        raise ContractError("native PDF extractor requires a direct-length uncompressed stream")
    result = obj[match.end():match.end() + int(length[1])]
    if len(result) != int(length[1]):
        raise ContractError("truncated PDF stream")
    return result


def native_pdf_text(contents, cmap):
    """Decode CID text blocks, joining positioned glyphs on the same baseline."""
    lines = []
    baseline = None
    number = rb"[-+]?(?:\d+(?:\.\d*)?|\.\d+)"
    matrix_pattern = rb"\s+".join(b"(" + number + b")" for _ in range(6)) + rb"\s+Tm\b"
    for block in re.findall(rb"\bBT\b(.*?)\bET\b", contents, re.S):
        line = []
        for encoded in re.findall(rb"<([0-9A-Fa-f]*)>", block):
            if len(encoded) % 4:
                raise ContractError("invalid two-byte CID text")
            for offset in range(0, len(encoded), 4):
                cid = int(encoded[offset:offset + 4], 16)
                if cid not in cmap:
                    raise ContractError(f"CID {cid} has no ToUnicode entry")
                line.append(cmap[cid])
        matrix = re.search(matrix_pattern, block)
        y = float(re.findall(number, matrix.group(0))[-1]) if matrix else None
        if not lines or y is None or baseline is None or abs(y - baseline) > 0.01:
            lines.append([])
        baseline = y
        lines[-1].extend(line)
    return " ".join("".join(line) for line in lines)


def native_pdf_observations(path):
    """Read our writer's xref/CID format, not a general-purpose PDF parser."""
    data = path.read_bytes()
    if not data.startswith(b"%PDF-") or not data.rstrip().endswith(b"%%EOF"):
        raise ContractError("invalid PDF header or EOF")
    pointer = re.search(rb"startxref\s+(\d+)\s+%%EOF\s*$", data)
    if not pointer:
        raise ContractError("missing PDF xref pointer")
    xref = int(pointer[1])
    if not 0 <= xref < len(data):
        raise ContractError("PDF xref pointer is outside the file")
    lines = data[xref:].splitlines()
    if len(lines) < 2 or lines[0] != b"xref" or not re.fullmatch(rb"0 \d+", lines[1]):
        raise ContractError("native PDF extractor requires one classic xref section")
    count = int(lines[1].split()[1])
    if count < 1 or count > len(lines) - 2:
        raise ContractError("native PDF xref entry count exceeds the available rows")
    offsets = {}
    for number, line in enumerate(lines[2:count + 2]):
        if not re.fullmatch(rb"\d{10} \d{5} [nf] ?", line):
            raise ContractError("malformed native PDF xref row")
        if line.endswith(b"n ") or line.endswith(b"n"):
            offset = int(line[:10])
            if not 0 <= offset < xref or not data[offset:].startswith(f"{number} 0 obj".encode()):
                raise ContractError("native PDF xref row does not identify its declared object")
            offsets[number] = offset
    if len(set(offsets.values())) != len(offsets):
        raise ContractError("native PDF xref rows alias the same object")
    ordered = sorted(offsets.items(), key=lambda entry: entry[1])
    objects = {number: data[offset:(ordered[i + 1][1] if i + 1 < len(ordered) else int(pointer[1]))]
               for i, (number, offset) in enumerate(ordered)}
    cmap = {}
    for obj in objects.values():
        if b"begincmap" not in obj:
            continue
        for block in re.findall(rb"beginbfchar\s+(.*?)\s+endbfchar", stream_bytes(obj), re.S):
            for source, target in re.findall(rb"<([0-9A-Fa-f]+)>\s*<([0-9A-Fa-f]+)>", block):
                cmap[int(source, 16)] = bytes.fromhex(target.decode()).decode("utf-16-be")
    if not cmap:
        raise ContractError("native PDF has no readable ToUnicode map")
    pages = [obj for obj in objects.values() if re.search(rb"/Type\s*/Page\b", obj)]
    text = []
    rule_count = 0
    for page in pages:
        content = re.search(rb"/Contents\s+(\d+)\s+0\s+R", page)
        if not content:
            raise ContractError("page has no direct contents reference")
        contents = stream_bytes(objects[int(content[1])])
        rule_count += len(re.findall(rb"\bre\s+f\b", contents))
        text.append(native_pdf_text(contents, cmap))
    return {"pages": len(pages), "text": " ".join(" ".join(text).split()),
            "embedded_font": any(b"/FontFile2" in obj for obj in objects.values()),
            "rules": rule_count, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}


def process_limit(process):
    if process.get("timedOut"):
        return "TIMEOUT"
    if process.get("logLimit"):
        return "LIMIT"
    return None


def l3build_exit_matches(exit_code, diagnostics):
    return exit_code != 0 if diagnostics else exit_code == 0


def png_ink(path):
    """Count nonwhite pixels in noninterlaced 8-bit renderer PNGs using stdlib."""
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ContractError("renderer output is not PNG")
    at, packed, dimensions = 8, bytearray(), None
    while at + 12 <= len(data):
        size = struct.unpack_from(">I", data, at)[0]
        kind, payload = data[at + 4:at + 8], data[at + 8:at + 8 + size]
        if kind == b"IHDR":
            dimensions = struct.unpack(">IIBBBBB", payload)
        elif kind == b"IDAT":
            packed.extend(payload)
        at += size + 12
    if not dimensions:
        raise ContractError("PNG has no dimensions")
    width, height, bits, color, compression, filtering, interlace = dimensions
    if width == 0 or height == 0 or width * height > 25_000_000:
        raise ContractError("renderer PNG exceeds 25 million pixels or has empty dimensions")
    if bits != 8 or color not in (0, 2, 6) or compression or filtering or interlace:
        raise ContractError("renderer PNG must use noninterlaced 8-bit gray/RGB/RGBA")
    channels = {0: 1, 2: 3, 6: 4}[color]
    stride = width * channels
    maximum = height * (stride + 1)
    decoder = zlib.decompressobj()
    raw = decoder.decompress(packed, maximum + 1)
    if not decoder.eof or decoder.unconsumed_tail:
        raise ContractError("PNG compressed data exceeds expected pixel budget")
    if len(raw) != height * (stride + 1):
        raise ContractError("PNG pixel byte count mismatch")
    previous, ink, digest = bytearray(stride), 0, hashlib.sha256(struct.pack(">III", width, height, channels))
    for row in range(height):
        method = raw[row * (stride + 1)]
        scan = bytearray(raw[row * (stride + 1) + 1:(row + 1) * (stride + 1)])
        for i in range(stride):
            left, up, upper_left = (scan[i - channels] if i >= channels else 0), previous[i], (previous[i - channels] if i >= channels else 0)
            if method == 1:
                predictor = left
            elif method == 2:
                predictor = up
            elif method == 3:
                predictor = (left + up) // 2
            elif method == 4:
                p = left + up - upper_left
                distances = [abs(p - left), abs(p - up), abs(p - upper_left)]
                predictor = [left, up, upper_left][distances.index(min(distances))]
            elif method == 0:
                predictor = 0
            else:
                raise ContractError("unknown PNG filter")
            scan[i] = (scan[i] + predictor) & 255
        ink += sum(any(channel < 250 for channel in scan[i:i + min(3, channels)]) for i in range(0, stride, channels))
        digest.update(scan)
        previous = scan
    return {"width": width, "height": height, "nonwhite_pixels": ink, "pixel_sha256": digest.hexdigest()}


def residual_tokens(stdout):
    residual = []
    for line in stdout.splitlines():
        if not re.search(r" \d+\.\.\d+ expansion=", line):
            continue
        if line.startswith("Space "):
            continue
        # Current CLI records actual primitive meaning separately from the
        # retained control spelling. Parse only the metadata position, never a
        # marker inside a quoted control name or source text. Older CLI traces
        # lack this field and retain their literal-par compatibility contract.
        paragraph = re.match(
            r'''^(?:Control\("(?:\\.|[^"\\])*"\)|Active\('(?:\\.|[^'\\])+'\)) \d+\.\.\d+ expansion=(?:None|Some\(\d+\)) paragraph_end=(true|false)(?: |$)''',
            line,
        )
        if paragraph is not None:
            if paragraph[1] == "true":
                continue
        elif line.startswith('Control("par") '):
            continue
        if re.match(r"^Character\('(?:\\.|[^'\\])+', (?:BeginGroup|EndGroup)\) \d+\.\.\d+ expansion=", line):
            continue
        residual.append(line)
    return residual


def tex_event_transcript(stderr, *, include_diagnostic_errors=False, include_input=False):
    """Remove CLI diagnostic envelopes without changing TeX event contents."""
    lines = []
    active = False
    event = r"warning: TeX (?:message|write|diagnostic)(?: \(log\))?"
    if include_input:
        event += r"|warning: TeX input"
    if include_diagnostic_errors:
        event += r"|error: TeX diagnostic"
    envelope = re.compile(rf"(?:.+:[0-9]+:[0-9]+: )?(?:{event}): (.*)")
    for line in stderr.splitlines():
        match = envelope.fullmatch(line)
        if match:
            lines.append(match[1])
            active = True
        elif active and not re.search(r"^(?:(?:.+:[0-9]+:[0-9]+: )?(?:error|warning|note):|Expanded source-format|Executed initialization|Initialization execution|Shipped source page)", line):
            lines.append(line)
        else:
            active = False
    return "\n".join(lines)


def expl3_plain_diagnostic(transcript):
    lines = transcript.splitlines()
    diagnostics = [line for line in lines if line.startswith("!")]
    markers = ("START-TEST-LOG", "OMIT", EXPL3_PLAIN_ERROR, "TIMO", "END-TEST-LOG")
    unique = all(lines.count(marker) == 1 for marker in markers)
    positions = [lines.index(marker) for marker in markers] if unique else []
    return {"diagnostics": diagnostics,
            "matched": unique and positions == sorted(positions) and diagnostics == [EXPL3_PLAIN_ERROR]}


def same_loader_path(reported, expected):
    def normalize(value):
        text = str(value)
        if text.startswith("\\\\?\\"):
            text = text[4:]
        try:
            text = str(Path(text).resolve())
        except OSError:
            pass
        return os.path.normcase(text)

    try:
        return normalize(reported) == normalize(expected)
    except (OSError, ValueError):
        return False


def matches_contract(case, process, workspace):
    expected = case.get("expect", {})
    text = process["stdout"] + "\n" + process["stderr"]
    errors, observations = [], {}
    exit_expected = expected.get("exit", 0)
    if exit_expected not in (0, "nonzero"):
        raise ContractError("expected exit must be 0 or 'nonzero'")
    if (process["exit"] == 0) != (exit_expected != "nonzero"):
        errors.append(f"expected exit {exit_expected}, got {process['exit']}")
    for message in expected.get("messages", []):
        if not isinstance(message, str) or not message.strip():
            raise ContractError("semantic messages must be nonempty strings")
        if message not in text:
            errors.append(f"missing message: {message}")
    for pattern in expected.get("patterns", []):
        if re.search(pattern, ""):
            raise ContractError("semantic patterns must not match empty input")
        if not re.search(pattern, text, re.M):
            errors.append(f"missing pattern: {pattern}")
    transcript = expected.get("transcript")
    if transcript:
        wanted = within(ROOT, transcript["path"]).read_text(encoding="utf-8").replace("\r\n", "\n")
        if transcript.get("channel", "tex-events") != "tex-events":
            raise ContractError("transcript channel must be tex-events")
        actual = tex_event_transcript(process["stderr"])
        def select(value):
            lines = value.splitlines()
            if transcript.get("start"):
                try:
                    lines = lines[lines.index(transcript["start"]) + 1:]
                except ValueError as error:
                    raise ContractError("transcript start marker is missing") from error
            if transcript.get("end"):
                try:
                    lines = lines[:lines.index(transcript["end"])]
                except ValueError as error:
                    raise ContractError("transcript end marker is missing") from error
            return [line for line in lines if not any(re.fullmatch(pattern, line) for pattern in transcript.get("ignore_lines", []))]
        selected_actual, selected_wanted = select(actual), select(wanted)
        if not any(line.strip() for line in selected_wanted) or not any(line.strip() for line in selected_actual):
            raise ContractError("transcript contract requires a nonempty semantic body")
        observations["transcript"] = {"actual": selected_actual, "expected": selected_wanted}
        if selected_actual != selected_wanted:
            errors.append("native TeX event transcript differs from pinned expected transcript")
    observations["files"] = {}
    for name, content in expected.get("files", {}).items():
        path = within(workspace, name)
        actual = path.read_bytes() if path.is_file() else None
        observations["files"][name] = {"bytes": len(actual) if actual is not None else None,
                                      "sha256": hashlib.sha256(actual).hexdigest() if actual is not None else None}
        if isinstance(content, str):
            same = actual == content.encode("utf-8")
        elif isinstance(content, dict) and any(key in content for key in ("hex", "sha256", "same_as")):
            same = actual is not None
            if "hex" in content:
                same = same and actual == bytes.fromhex(content["hex"])
            if "sha256" in content:
                same = same and hashlib.sha256(actual).hexdigest() == content["sha256"]
            if "same_as" in content:
                same = same and actual == within(ROOT, content["same_as"]).read_bytes()
        else:
            raise ContractError("file expectation requires UTF-8 text or {hex,sha256,same_as}")
        if not same:
            errors.append(f"generated file bytes differ: {name}")
    if case.get("profile") == "native-pdf" and process["exit"] == 0:
        observed = native_pdf_observations(workspace / "result.pdf")
        observations["pdf"] = observed
        pdf = expected.get("pdf", {})
        if not pdf or not pdf.get("text"):
            raise ContractError("native-pdf compatibility contracts require expected PDF text")
        for key in ("pages", "embedded_font", "rules", "sha256"):
            if key in pdf and observed[key] != pdf[key]:
                errors.append(f"PDF {key}: expected {pdf[key]!r}, got {observed[key]!r}")
        for fragment in pdf.get("text", []):
            if not isinstance(fragment, str) or not fragment.strip():
                raise ContractError("PDF text expectations must be nonempty strings")
            if " ".join(fragment.split()) not in observed["text"]:
                errors.append(f"missing PDF text: {fragment}")
    if case.get("profile") == "source-format" and process["exit"] == 0:
        observations["residualTokens"] = residual_tokens(process["stdout"])
        pages = []
        pattern = r"Shipped source page (\d+): (-?\d+)sp wide, (-?\d+)sp high, (-?\d+)sp deep, (\d+) top-level nodes"
        for match in re.finditer(pattern, process["stderr"]):
            pages.append(dict(zip(("width_sp", "height_sp", "depth_sp", "nodes"), map(int, match.groups()[1:]))))
        observations["semantic_pages"] = pages
        if "semantic_pages" in expected and pages != expected["semantic_pages"]:
            errors.append(f"semantic pages differ: expected {expected['semantic_pages']!r}, got {pages!r}")
    return errors, observations


def copy_workspace(case, destination):
    source = within(ROOT, case["path"])
    workspace = within(ROOT, case.get("workspace", str(Path(case["path"]).parent)))
    if not source.is_relative_to(workspace) or not source.is_file():
        raise ContractError("case source must be an existing file within its workspace")
    if case.get("catalogEntry"):
        if not case.get("sha256"):
            raise ContractError("adapted upstream case requires a pinned source sha256")
        if hashlib.sha256(source.read_bytes()).hexdigest() != case["sha256"]:
            raise ContractError("upstream source hash differs from its pinned catalog")
        if case.get("expectedfile") and case.get("expectedSha256"):
            expected = within(ROOT, case["expectedfile"])
            if hashlib.sha256(expected.read_bytes()).hexdigest() != case["expectedSha256"]:
                raise ContractError("upstream expected transcript hash differs from its pinned catalog")
    for path in workspace.rglob("*"):
        if path.is_symlink():
            raise ContractError(f"workspace contains a symlink; adapt explicitly: {path}")
    shutil.copytree(workspace, destination)
    for original, name in case.get("extra_files", {}).items():
        extra = within(ROOT, original)
        staged = within(destination, name)
        if not extra.is_file():
            raise ContractError(f"extra staged input is not a file: {original}")
        if staged.exists():
            raise ContractError(f"extra staged input would overwrite workspace contents: {name}")
        staged.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(extra, staged)
    return destination / source.relative_to(workspace), workspace


def reference_program(case, args):
    engine = (case.get("reference") or {}).get("engine", "pdflatex" if case["profile"] == "native-pdf" else "pdftex")
    if engine not in {"pdftex", "pdflatex"}:
        raise ContractError("reference engine must be the supported pdftex or pdflatex oracle profile")
    if args.reference_bin:
        path = Path(args.reference_bin)
        return str(path / (engine + (".exe" if os.name == "nt" else ""))) if path.is_dir() else str(path)
    return shutil.which(engine)


def run_reference(case, args, artifacts, source_root):
    program = reference_program(case, args)
    if not program or not Path(program).is_file():
        return ["requested reference engine is unavailable"], {"unavailable": True}
    workspace = artifacts / "reference"
    source, _ = copy_workspace(case, workspace)
    options = [program, "-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape"]
    reference = case.get("reference", {})
    processes = []
    if case["profile"] == "source-format":
        init = within(ROOT, case["init"])
        if not init.is_relative_to(source_root):
            raise ContractError("format initialization must be inside the copied workspace")
        init_result = run_process(options + ["-ini", "-etex", "-jobname=reference-format", str(workspace / init.relative_to(source_root))], workspace, artifacts, "reference-init", args.timeout)
        processes.append(init_result)
        if process_limit(init_result):
            return ["reference initialization exceeded its process resource bound"], {"processes": processes}
        if init_result["exit"] != 0:
            return ["reference format initialization failed"], {"processes": processes}
        options += ["-fmt=" + str(workspace / "reference-format.fmt")]
    elif case["profile"] == "source-initex":
        options += ["-ini", "-etex"]
    process = run_process(options + ["-jobname=" + source.stem, str(source)], workspace, artifacts, "reference", args.timeout)
    processes.append(process)
    if process_limit(process):
        return ["reference execution exceeded its process resource bound"], {"processes": processes}
    errors = []
    if process["exit"] != 0:
        errors.append(f"reference execution failed with {process['exit']}")
    native_text = (artifacts / "native.stdout.log").read_text(encoding="utf-8", errors="replace") + (artifacts / "native.stderr.log").read_text(encoding="utf-8", errors="replace")
    reference_text = process["stdout"] + process["stderr"]
    comparisons = []
    for pattern in reference.get("events", []):
        actual, expected = re.findall(pattern, native_text, re.M), re.findall(pattern, reference_text, re.M)
        same = actual == expected and bool(actual)
        comparisons.append({"pattern": pattern, "native": actual, "reference": expected, "equal": same})
        if not same:
            errors.append(f"reference events differ or are empty: {pattern}")
    for name in reference.get("files", []):
        native, external = within(artifacts / "native", name), within(workspace, name)
        same = native.is_file() and external.is_file() and native.read_bytes() == external.read_bytes()
        comparisons.append({"file": name, "equal": same})
        if not same:
            errors.append(f"reference generated bytes differ: {name}")
    if not comparisons:
        raise ContractError("reference adapter requires explicit event or file comparisons")
    return errors, {"processes": processes, "comparisons": comparisons}


def stage_pinned_trees(trees, destination):
    """Verify exact source membership/bytes before running copied upstream code."""
    manifest = []
    for tree in trees:
        source = within(ROOT, tree["path"])
        files = set()
        for pattern in tree["patterns"]:
            if Path(pattern).is_absolute() or ".." in Path(pattern).parts:
                raise ContractError("upstream tree patterns must stay contained")
            files.update(path for path in source.glob(pattern) if path.is_file())
        if any(path.is_symlink() for path in files):
            raise ContractError("upstream runtime tree contains a symlink")
        members = [(path.relative_to(source).as_posix(), hashlib.sha256(path.read_bytes()).hexdigest())
                   for path in sorted(files, key=lambda path: path.relative_to(source).as_posix())]
        encoded = json.dumps(members, ensure_ascii=True, separators=(",", ":")).encode("ascii")
        if len(members) != tree["files"] or hashlib.sha256(encoded).hexdigest() != tree["sha256"]:
            raise ContractError(f"upstream runtime file set differs from pinned catalog: {tree['path']}")
        for name, digest in members:
            output = within(destination, tree["stage"] + "/" + name)
            if output.exists():
                raise ContractError(f"upstream runtime stages collide: {output}")
            output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(within(source, name), output)
            if hashlib.sha256(output.read_bytes()).hexdigest() != digest:
                raise ContractError("upstream runtime bytes changed while staging")
            manifest.append({"source": str(within(source, name)), "staged": str(output), "sha256": digest})
    write_json(destination / "inputs.json", manifest)


class Latex2eRuntime:
    def __init__(self, directory, args, programs, metrics, max_tokens, suite, pdf_output=False):
        self.directory = directory
        self.runtime = directory / "runtime"
        self.reference_format = directory / "reference-format/latex-reference.fmt"
        self.native_format = directory / "native-format/latex-native.ltf"
        self.normalizer = directory / "normalize.lua"
        self.report = directory / "setup.json"
        self.programs = programs
        self.metrics = metrics
        self.suite = suite
        self.pdf_output = pdf_output
        self.package_files = []
        self.binary = str(args.binary)
        self.timeout = args.timeout
        if suite.upstream == "latex3":
            directories = ("expl3", "format-support", "base", "unicode", "pdftex", "pdftex-config", "latex-config")
        else:
            directories = ("base", "firstaid", "expl3", "unicode")
        if pdf_output:
            if suite.upstream == "latex3":
                raise ContractError("reviewed PDF output mode requires the LaTeX2e l3build runtime")
            directories += ("pdftex-config",)
        roots = [self.runtime / name for name in directories]
        self.native_options = [value for root in roots + metrics for value in ("-I", str(root))]
        self.native_options += ["--max-tokens", str(max_tokens)]
        self.tex_environment = dict(LATEX2E_ENVIRONMENT, TEXINPUTS=os.pathsep.join(map(str, [Path("."), *roots])),
                                    TFMFONTS=os.pathsep.join(map(str, metrics)))
        self.roots = roots

    def stage_workspace(self, workspace):
        """Mirror the reviewed l3build checkinit copies from unpacked install files."""
        if self.suite.upstream == "latex3":
            copies = ((self.runtime / "expl3", L3KERNEL_TEST_PATTERNS),)
        else:
            copies = ((self.runtime / "base", BASE_INSTALL_PATTERNS),
                      (self.runtime / "firstaid", FIRSTAID_INSTALL_PATTERNS))
        for root, patterns in copies:
            for pattern in patterns:
                for path in sorted(root.glob(pattern)):
                    if not path.is_file():
                        continue
                    destination = workspace / path.name
                    if destination.exists():
                        continue
                    shutil.copyfile(path, destination)
                    if hashlib.sha256(destination.read_bytes()).hexdigest() != hashlib.sha256(path.read_bytes()).hexdigest():
                        raise ContractError("staged test support bytes changed during copy")

    def prepare(self, trees):
        self.runtime.mkdir(parents=True)
        evidence = {"runtimeManifest": str(self.runtime / "inputs.json"), "processes": []}
        try:
            status, reason = self._build(trees, evidence)
        except (OSError, ValueError, KeyError, TypeError, ContractError, subprocess.SubprocessError) as error:
            status, reason = "ERROR", f"{type(error).__name__}: {error}"
        evidence.update(status=status, reason=reason)
        write_json(self.report, evidence)
        return evidence

    def _build(self, trees, evidence):
        stage_pinned_trees(trees, self.runtime)
        (self.runtime / "job-support").mkdir(exist_ok=True)
        if not all(path.is_dir() for path in self.roots):
            raise ContractError("pinned LaTeX2e runtime is incomplete")
        evidence["installedMetricInputs"] = [{"path": str(path), "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
                                             for root in self.metrics for path in sorted(root.glob("*.tfm"))]

        def run(command, cwd, label, env=None):
            process = run_process(command, cwd, self.directory, label, self.timeout, env)
            evidence["processes"].append(report_value(process))
            return process

        if self.suite.upstream == "latex3":
            unpack_steps = (("expl3", "pdftex", "l3.ins", [Path(".")]),)
        else:
            unpack_steps = (("base", "tex", "unpack.ins", [self.runtime / "base"]),
                            ("firstaid", "tex", "firstaid.ins", [self.runtime / "firstaid", self.runtime / "base"]))
        for stage, engine, driver, inputs in unpack_steps:
            process = run([self.programs[engine], "-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape", driver],
                          self.runtime / stage, stage + "-unpack", dict(LATEX2E_ENVIRONMENT, TEXINPUTS=os.pathsep.join(map(str, inputs))))
            if process_limit(process):
                return process_limit(process), "upstream extraction exceeded its process bound"
            if process["exit"] != 0:
                return "FAIL", f"pinned {stage} extraction failed"

        if self.suite.package:
            package = self.runtime / "package-unpack"
            environment = dict(LATEX2E_ENVIRONMENT, TEXINPUTS=os.pathsep.join(map(str, (package, *self.roots[:2]))))
            for driver in self.suite.package.drivers:
                process = run([self.programs["pdftex"], "-interaction=nonstopmode", "-halt-on-error",
                               "-no-shell-escape", driver], package, Path(driver).stem + "-unpack", environment)
                limit = process_limit(process)
                if limit:
                    return limit, f"pinned package driver {driver} exceeded its process bound"
                if process["exit"] != 0:
                    return "FAIL", f"pinned package driver {driver} failed"
            for filename in self.suite.package.generated_files:
                if not (package / filename).is_file():
                    return "FAIL", f"pinned package extraction did not produce {filename}"
            package_files = {*package.glob("*.sty"), *package.glob("*.cls")}
            package_files.update(package / filename for filename in self.suite.package.generated_files)
            for pattern in self.suite.package.generated_patterns:
                matches = {path for path in package.glob(pattern) if path.is_file()}
                if not matches:
                    return "FAIL", f"pinned package extraction produced no files matching {pattern}"
                package_files.update(matches)
            self.package_files = sorted(package_files)
            evidence["packageFiles"] = [{"path": str(path), "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
                                        for path in self.package_files]

        reference_dir = self.reference_format.parent
        shutil.copytree(self.runtime / "job-support", reference_dir)
        if self.suite.upstream == "latex3":
            reference_init = "latex.ini"
        else:
            reference_init = "init.tex"
            content = "\\input pdftexconfig.tex\n\\input latex.ltx\n" if self.pdf_output else "\\input latex.ltx\n"
            (reference_dir / reference_init).write_text(content, encoding="ascii")
        process = run([self.programs["pdftex"], "-ini", "-etex", "-interaction=nonstopmode", "-halt-on-error",
                       "-no-shell-escape", "-jobname=latex-reference", reference_init],
                      reference_dir, "reference-init", self.tex_environment)
        if process_limit(process):
            return process_limit(process), "reference kernel initialization exceeded its process bound"
        if process["exit"] != 0 or not self.reference_format.is_file():
            return "FAIL", "pinned reference kernel initialization failed"

        native_dir = self.native_format.parent
        native_dir.mkdir()
        wrapper = native_dir / "init.tex"
        wrapper.write_text(
            "\\input pdftexconfig.tex\n\\input latex.ltx\n" if self.pdf_output else "\\input latex.ltx\n",
            encoding="ascii")
        native_mode = ["--input-mode", "classic-bytes"] if self.suite.upstream == "latex3" else (
            ["--pdftex-compat"] if self.pdf_output else [])
        process = run([self.binary, "make-format", str(wrapper), "-o", str(self.native_format), *native_mode, *self.native_options],
                      native_dir, "native-init")
        if process_limit(process):
            return process_limit(process), "pinned native kernel initialization exceeded its process bound"
        if process["exit"] != 0 or not self.native_format.is_file():
            gap = re.search(r"unsupported|not (?:yet )?implemented|unavailable", process["stderr"], re.I)
            return ("UNSUPPORTED" if gap else "FAIL"), "pinned native kernel initialization failed"
        for name, path in (("referenceFormat", self.reference_format), ("nativeFormat", self.native_format)):
            evidence[name] = {"path": str(path), "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}

        exit_codes = ",".join(f"tonumber(arg[{i}])" for i in range(4, 4 + self.suite.checkruns))
        self.normalizer.write_text(f'''maxprintline=9999
stdengine="pdftex"
asciiengines={{"pdftex"}}
recordstatus=false
checkruns={self.suite.checkruns}
os_newline="\\n"
package.path=arg[1] .. "/?.lua;" .. package.path
dofile(arg[1] .. "/l3build-check.lua")
rewrite_log(arg[2],arg[3],"pdftex",{{{exit_codes}}})
''', encoding="ascii")
        return "PASS", None


def execute_l3build_latex2e(case, args, directory, result, latex_runtimes):
    if not args.reference or not args.texmf_root:
        return dict(result, status="SKIP", reason="LaTeX2e l3build replay requires --reference and --texmf-root. Allow --timeout 150")
    if args.include_dir or case.get("include_dirs"):
        raise ContractError("reviewed LaTeX2e upstream context does not accept additional native include roots")
    config = case["l3build"]
    suite = LATEX2E_SUITES[case["profile"]]
    source_path = Path(case["sourcePath"])
    review = suite.review(source_path)
    if (review is None or not case["catalogEntry"] or case.get("upstream") != suite.upstream
            or case.get("purpose", "compatibility") != "compatibility" or config.get("checkruns") != suite.checkruns
            or config.get("configuration") != suite.configuration):
        raise ContractError(f"{case['profile']} requires a reviewed {suite.checkruns}-pass case under {suite.configuration}")
    if case.get("managed_outputs", []) != list(review.managed_outputs):
        raise ContractError("pinned LaTeX2e case has different managed output grants than its review")
    if config.get("typeset", False) is not review.typeset:
        raise ContractError("pinned LaTeX2e case has a different replay mode than its review")
    if config.get("diagnostics", False) is not review.diagnostics:
        raise ContractError("pinned LaTeX2e case has a different diagnostic-exit mode than its review")
    if config.get("compare_final_pass", False) is not review.compare_final_pass:
        raise ContractError("pinned LaTeX2e case has a different pass-comparison mode than its review")
    if config.get("pdf_output", False) is not review.pdf_output:
        raise ContractError("pinned LaTeX2e case has a different PDF output mode than its review")
    pinned_source = Path("target/conformance/upstream") / suite.upstream / source_path
    if (Path(case["path"]) != pinned_source
            or Path(case["expectedfile"]) not in (pinned_source.with_suffix(".tlg"), pinned_source.with_suffix(".pdftex.tlg"))):
        raise ContractError("reviewed LaTeX2e source and baseline must use their pinned paths")
    pdftex = reference_program(case, args)
    programs = {"pdftex": pdftex}
    companions = ("texlua",) if suite.upstream == "latex3" else ("tex", "texlua")
    for name in companions:
        programs[name] = str(Path(pdftex).parent / (name + (".exe" if os.name == "nt" else ""))) if pdftex else None
    if not all(path and Path(path).is_file() for path in programs.values()):
        return dict(result, status="SKIP", reason="requested TeX programs are unavailable: " + ", ".join(programs))
    programs = {name: str(Path(path).absolute()) for name, path in programs.items()}
    metric_dirs = LATEX2E_METRICS
    if review.pdf_output:
        metric_dirs += ("public/pdftex",)
    if suite.package:
        metric_dirs += tuple(directory for directory in suite.package.metric_dirs if directory not in metric_dirs)
    metric_root = args.texmf_root.resolve() / "fonts/tfm"
    metrics = [metric_root / suffix for suffix in metric_dirs]
    missing = [path.relative_to(metric_root).as_posix() for path in metrics if not path.is_dir()]
    if missing:
        return dict(result, status="SKIP", reason=f"explicit texmf root lacks TFM directories {', '.join(missing)}")
    source = within(ROOT, case["path"])
    baseline = within(ROOT, case["expectedfile"])
    source_bytes, baseline_bytes = source.read_bytes(), baseline.read_bytes()
    if (hashlib.sha256(source_bytes).hexdigest() != case["sha256"]
            or hashlib.sha256(baseline_bytes).hexdigest() != case["expectedSha256"]):
        raise ContractError("upstream source or baseline differs from its pinned catalog")
    expected = baseline_bytes.decode("utf-8").replace("\r\n", "\n").replace("\r", "\n")
    if len([line for line in expected.splitlines() if line.strip()]) <= 2:
        raise ContractError("upstream log contract requires a body beyond its header")

    trees = config["runtime_trees"]
    key = json.dumps([case["profile"], review.pdf_output, trees, programs, list(map(str, metrics)),
                      str(args.binary), case["max_tokens"]], sort_keys=True)
    reused = key in latex_runtimes
    if not reused:
        setup_name = case["profile"].removeprefix("l3build-")
        setup_dir = directory.parent / "shared-runtime" / f"{setup_name}-{len(latex_runtimes) + 1}"
        runtime = Latex2eRuntime(
            setup_dir, args, programs, metrics, case["max_tokens"], suite, review.pdf_output)
        latex_runtimes[key] = runtime, runtime.prepare(trees)
    runtime, setup = latex_runtimes[key]
    result["context"] = {"configuration": config["configuration"], "checkruns": suite.checkruns,
                         "scope": "complete normalized source-event transcript under pinned real kernel; no PDF contract",
                         "sourceSha256": case["sha256"], "baselineSha256": case["expectedSha256"],
                         "runtimeManifest": setup["runtimeManifest"],
                         "managedOutputs": list(review.managed_outputs), "typeset": review.typeset,
                         "diagnostics": review.diagnostics, "compareFinalPass": review.compare_final_pass,
                         "pdfOutput": review.pdf_output}
    processes = []
    result["upstreamRuntime"] = {"setup": str(runtime.report), "reusedSetup": reused, "processes": processes}
    if setup["status"] != "PASS":
        return dict(result, status=setup["status"], reason=setup["reason"])
    for name in ("nativeFormat", "referenceFormat"):
        result["upstreamRuntime"][name] = setup[name]

    def run(command, cwd, label, env=None):
        process = run_process(command, cwd, directory, label, args.timeout, env)
        processes.append(report_value(process))
        return process

    def complete(value):
        lines = value.splitlines()
        return lines.count("START-TEST-LOG") == lines.count("END-TEST-LOG") == 1 and lines.index("START-TEST-LOG") < lines.index("END-TEST-LOG")

    def normalize(raw, label, exits):
        output = directory / (label + ".tlg")
        exit_codes = exits + [0] * (suite.checkruns - len(exits))
        process = run([programs["texlua"], str(runtime.normalizer), str(runtime.runtime / "normalizer"),
                       str(raw), str(output), *map(str, exit_codes)], directory, label + "-normalize")
        return process, output.read_text(encoding="utf-8") if process["exit"] == 0 and output.is_file() else None

    observations = {"referencePasses": [], "nativePasses": []}
    result["observations"] = observations
    job_options = ["--typeset"] if review.typeset else []
    job_options.extend(option for name in review.managed_outputs for option in ("--managed-output", name))
    for role in ("reference", "native"):
        workspace = directory / role
        shutil.copytree(runtime.runtime / "job-support", workspace)
        for package_file in runtime.package_files:
            staged_package = workspace / package_file.name
            if staged_package.exists():
                raise ContractError(f"pinned package file collides with job support: {package_file.name}")
            shutil.copyfile(package_file, staged_package)
        runtime.stage_workspace(workspace)
        staged = workspace / pinned_source.name
        if staged.exists():
            raise ContractError(f"pinned job support already contains the case input: {pinned_source.name}")
        staged.write_bytes(source_bytes)
        (workspace / "ascii.tcx").write_text("\n", encoding="ascii")
        managed_artifacts = {name: within(workspace, name) for name in review.managed_outputs} if role == "native" else {}
        if any(path.exists() for path in managed_artifacts.values()):
            raise ContractError("pinned LaTeX2e job support contains a managed auxiliary output")
        reference_log = workspace / (pinned_source.stem + ".log")
        exits = []
        for iteration in range(1, suite.checkruns + 1):
            label = f"{role}-{iteration}"
            if role == "reference":
                reference_log.unlink(missing_ok=True)
                command = [programs["pdftex"], "-fmt=" + str(runtime.reference_format), "-translate-file", "./ascii.tcx",
                           "-interaction=nonstopmode", "-no-shell-escape", "-jobname=" + pinned_source.stem, "\\input " + pinned_source.name]
            else:
                interaction = ["--interaction=nonstopmode"] if review.diagnostics else []
                command = [str(args.binary), "run-format", "--format", str(runtime.native_format),
                           str(staged), *interaction, *runtime.native_options, *job_options]
            process = run(command, workspace, label, runtime.tex_environment)
            exits.append(process["exit"])
            if process_limit(process):
                return dict(result, status=process_limit(process), reason=f"{role} pass {iteration} exceeded its process bound")
            raw = directory / (label + ".events.log")
            if role == "native":
                raw.write_text(tex_event_transcript(process["stderr"], include_diagnostic_errors=review.diagnostics,
                                                    include_input=True) + "\n", encoding="utf-8")
            elif reference_log.is_file():
                shutil.copyfile(reference_log, raw)
            text = raw.read_text(encoding="utf-8", errors="replace") if raw.is_file() else ""
            if not l3build_exit_matches(process["exit"], review.diagnostics) or not complete(text):
                gap = role == "native" and re.search(r"unsupported|not (?:yet )?implemented|unavailable", process["stderr"], re.I)
                return dict(result, status="UNSUPPORTED" if gap else "FAIL", reason=f"{role} pass {iteration} failed or did not complete its exact upstream frame")
            normalizer_process, actual = normalize(raw, label, exits)
            if process_limit(normalizer_process):
                return dict(result, status=process_limit(normalizer_process), reason="upstream normalization exceeded its process bound")
            observed = {"iteration": iteration, "exit": process["exit"], "pinnedBaselineMatched": actual == expected,
                        "normalizedTranscript": actual.splitlines() if actual is not None else None}
            observations[role + "Passes"].append(observed)
            if actual != expected and not (review.compare_final_pass and iteration < suite.checkruns):
                return dict(result, status="FAIL", reason=f"{role} pass {iteration} complete transcript differs from the original upstream .tlg")
            if role == "native":
                observed["residualTokens"] = residual_tokens(process["stdout"])
                if observed["residualTokens"]:
                    return dict(result, status="UNSUPPORTED", reason="native upstream execution left unexecuted document tokens")
                if managed_artifacts:
                    if not all(path.is_file() for path in managed_artifacts.values()):
                        return dict(result, status="FAIL", reason=f"native pass {iteration} left a managed auxiliary output missing")
                    observed["managedOutputSha256"] = {
                        name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in managed_artifacts.items()}
    return dict(result, status="PASS", compatibilityPass=True)


def execute_l3build_plain(case, args, directory, result):
    """Reviewed one-pass config-plain/pdftex log protocols.

    Both engines load real plain.tex. Each case uses its own unchanged upstream
    support and compares the complete normalized log with its original .tlg.
    """
    if not args.reference or not args.texmf_root:
        return dict(result, status="SKIP", reason="l3build-plain requires --reference and --texmf-root for its actual plain format and upstream runtime")
    config = case["l3build"]
    identity = (case.get("upstream"), case.get("sourcePath"))
    reviewed = {("l3build", "testfiles-plain/plain-pdftex.lvt"): "config-plain.lua",
                EXPL3_PLAIN_CASE: "l3kernel/config-plain.lua"}
    if (identity not in reviewed or not case.get("catalogEntry")
            or case.get("purpose", "compatibility") != "compatibility"
            or config.get("configuration") != reviewed[identity] or config.get("checkruns") != 1):
        raise ContractError("l3build-plain supports only the reviewed one-pass plain/pdftex cases")
    expl3_plain = identity == EXPL3_PLAIN_CASE
    if expl3_plain and (args.include_dir or case.get("include_dirs")):
        raise ContractError("reviewed expl3 plain context does not accept additional native include roots")
    pdftex = reference_program(case, args)
    programs = {"pdftex": pdftex}
    for engine in ("tex", "texlua"):
        programs[engine] = str(Path(pdftex).parent / (engine + (".exe" if os.name == "nt" else ""))) if pdftex else None
    if not all(program and Path(program).is_file() for program in programs.values()):
        return dict(result, status="SKIP", reason="l3build-plain requires the installed pdftex, tex and texlua companion programs")
    texmf = args.texmf_root.resolve()
    roots = [texmf / suffix for suffix in ("tex/plain/base", "tex/generic/hyphen", "fonts/tfm/public/cm", "fonts/tfm/public/knuth-lib")]
    plain, hyphen, docstrip = roots[0] / "plain.tex", roots[1] / "hyphen.tex", texmf / "tex/latex/base/docstrip.tex"
    installed = [plain, hyphen] if expl3_plain else [plain, hyphen, docstrip]
    if not all(path.is_dir() for path in roots) or not all(path.is_file() for path in installed):
        return dict(result, status="SKIP", reason="explicit texmf root lacks required plain, hyphenation, DocStrip or TFM inputs")
    result["context"] = {"format": "real plain.tex with e-TeX extensions; fresh format for each engine",
                         "configuration": config["configuration"], "checkruns": 1,
                         "scope": "complete upstream normalized source-event transcript; no PDF or raster contract",
                         "installedInputs": [{"path": str(path), "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
                                             for path in [*installed, *sorted(roots[2].glob("*.tfm")), *sorted(roots[3].glob("*.tfm"))]]}
    baseline = within(ROOT, case["expectedfile"])
    runtime = directory / "runtime"
    runtime.mkdir()
    environment = {"max_print_line": "9999", "error_line": "79", "half_error_line": "50",
                   "SOURCE_DATE_EPOCH": "1463734800", "FORCE_SOURCE_DATE": "1"}
    if expl3_plain:
        source = within(ROOT, case["path"])
        source_bytes, baseline_bytes = source.read_bytes(), baseline.read_bytes()
        if (hashlib.sha256(source_bytes).hexdigest() != case["sha256"]
                or hashlib.sha256(baseline_bytes).hexdigest() != case["expectedSha256"]):
            raise ContractError("upstream source or baseline differs from its pinned catalog")
        expected = baseline_bytes.decode("utf-8").replace("\r\n", "\n")
        stage_pinned_trees(config["runtime_trees"], runtime)
        kernel, support, normalizer_root = (runtime / name for name in ("kernel", "job-support", "normalizer"))
        required = (kernel / "l3.ins", kernel / "docstrip.tex", support / "regression-test.tex", support / "regression-test.cfg",
                    normalizer_root / "l3build-check.lua", normalizer_root / "l3build-async.lua")
        if not all(path.is_file() for path in required):
            raise ContractError("pinned expl3 plain runtime is incomplete")
        driver, unpack_label, unpack_inputs = "l3.ins", "expl3-unpack", "."
        unpack_output = kernel / "expl3-generic.tex"
        result["context"].update(sourceSha256=case["sha256"], baselineSha256=case["expectedSha256"],
                                 runtimeManifest=str(runtime / "inputs.json"))
    else:
        for role in ("runtime_files", "support_files"):
            for item in config.get(role, []):
                original = within(ROOT, item["path"])
                if hashlib.sha256(original.read_bytes()).hexdigest() != item["sha256"]:
                    raise ContractError(f"upstream {role} hash differs from pinned catalog: {item['path']}")
                if role == "runtime_files":
                    staged = within(runtime, item["sourcePath"])
                    staged.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(original, staged)
        required = ("l3build.ins", "l3build.dtx", "l3build-check.lua", "l3build-async.lua", "config-plain.lua", "l3build-variables.lua")
        if not all((runtime / name).is_file() for name in required):
            raise ContractError("pinned l3build runtime is incomplete")
        kernel = normalizer_root = runtime
        driver, unpack_label, unpack_inputs = "l3build.ins", "l3build-unpack", str(docstrip.parent) + os.pathsep
        unpack_output = runtime / "regression-test.tex"
        expected = baseline.read_text(encoding="utf-8")
    unpack = run_process([programs["tex"], "-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape", driver],
                         kernel, directory, unpack_label, args.timeout, dict(environment, TEXINPUTS=unpack_inputs))
    result["upstreamRuntime"] = {"unpack": unpack, "normalizer": "pinned l3build-check.lua rewrite_log", "normalizationProcesses": []}
    if process_limit(unpack):
        return dict(result, status=process_limit(unpack), reason="upstream docstrip unpack exceeded its process bound")
    if unpack["exit"] != 0 or not unpack_output.is_file():
        return dict(result, status="FAIL", reason=f"pinned {driver} extraction failed")
    if len([line for line in expected.splitlines() if line.strip()]) <= 2:
        raise ContractError("l3build transcript requires a semantic body beyond its two-line header")
    if expl3_plain:
        result["upstreamRuntime"]["expl3Loader"] = {"path": str(unpack_output),
                                                    "sha256": hashlib.sha256(unpack_output.read_bytes()).hexdigest()}
        staged_sources = []
        for role in ("native", "reference"):
            workspace = directory / role
            shutil.copytree(support, workspace)
            staged = workspace / source.name
            staged.write_bytes(source_bytes)
            staged_sources.append(staged)
        native_source, reference_source = staged_sources
    else:
        native_source, _ = copy_workspace(case, directory / "native")
        reference_source, _ = copy_workspace(case, directory / "reference")
        for source in (native_source, reference_source):
            shutil.copyfile(unpack_output, source.parent / "regression-test.tex")
    for source in (native_source, reference_source):
        workspace = source.parent
        (workspace / "plain-init.tex").write_text("\\input plain\n\\dump\n", encoding="ascii")
        (workspace / "ascii.tcx").write_text("\n", encoding="ascii")
    normalizer = directory / "normalize.lua"
    normalizer.write_text('''-- Call the pinned upstream normalizer, with its reviewed pdftex defaults.
maxprintline = 9999
stdengine = "pdftex"
asciiengines = {"pdftex"}
recordstatus = false
checkruns = 1
os_newline = "\\n"
package.path = arg[1] .. "/?.lua;" .. package.path
dofile(arg[1] .. "/l3build-check.lua")
rewrite_log(arg[2], arg[3], "pdftex", {tonumber(arg[4])})
''', encoding="ascii")
    processes = []
    def normalize(source, label, exit_code):
        output = directory / (label + ".tlg")
        process = run_process([programs["texlua"], str(normalizer), str(normalizer_root), str(source), str(output), str(exit_code)],
                              directory, directory, label + "-normalize", args.timeout)
        if output.is_file() and output.stat().st_size > MAX_LOG:
            process["logLimit"] = True
        result["upstreamRuntime"]["normalizationProcesses"].append(process)
        return output.read_text(encoding="utf-8") if not process_limit(process) and process["exit"] == 0 and output.is_file() else None
    reference_workspace = reference_source.parent
    support_roots = [kernel, runtime / "unicode"] if expl3_plain else []
    default_search = "" if expl3_plain else os.pathsep
    tex_environment = dict(environment,
                           TEXINPUTS=os.pathsep.join(map(str, [".", *support_roots, *roots[:2]])) + default_search,
                           TFMFONTS=os.pathsep.join(map(str, roots[2:])) + default_search)
    init = run_process([pdftex, "-ini", "-etex", "-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape",
                        "-jobname=plain-reference", "plain-init.tex"], reference_workspace, directory, "reference-init", args.timeout, tex_environment)
    processes.append(init)
    result["reference"] = {"processes": processes, "pinnedBaselineMatched": False}
    if process_limit(init):
        return dict(result, status=process_limit(init), reason="reference plain initialization exceeded its process bound")
    if init["exit"] != 0:
        return dict(result, status="FAIL", reason="reference plain format initialization failed")
    reference = run_process([pdftex, "-fmt=plain-reference.fmt", "-translate-file", "./ascii.tcx", "-interaction=nonstopmode",
                            "-no-shell-escape", "-jobname=" + reference_source.stem, "\\input " + reference_source.name],
                           reference_workspace, directory, "reference", args.timeout, tex_environment)
    processes.append(reference)
    if process_limit(reference):
        return dict(result, status=process_limit(reference), reason="reference upstream test exceeded its process bound")
    reference_log = reference_workspace / (reference_source.stem + ".log")
    if not reference_log.is_file():
        return dict(result, status="FAIL", reason="reference upstream test did not produce its runtime log")
    if reference_log.stat().st_size > MAX_LOG:
        return dict(result, status="LIMIT", reason="reference upstream runtime log exceeded its size bound")
    # A missing frame is never legitimized by l3build dropping the preamble.
    def complete_frame(value):
        lines = value.splitlines()
        return lines.count("START-TEST-LOG") == lines.count("END-TEST-LOG") == 1 and lines.index("START-TEST-LOG") < lines.index("END-TEST-LOG")
    reference_text = reference_log.read_text(encoding="utf-8", errors="replace")
    result["reference"]["transcriptComplete"] = complete_frame(reference_text)
    if not result["reference"]["transcriptComplete"]:
        return dict(result, status="FAIL", reason="reference upstream transcript is incomplete or ambiguously framed")
    if expl3_plain:
        diagnostic = expl3_plain_diagnostic(reference_text)
        result["reference"]["intentionalError"] = diagnostic
        if reference["exit"] != 1 or not diagnostic["matched"] or reference["stderr"].strip():
            return dict(result, status="FAIL", reason="reference must exit 1 with exactly the expl3 group error inside OMIT/TIMO")
    reference_normalized = normalize(reference_log, "reference", reference["exit"])
    limits = [process_limit(process) for process in result["upstreamRuntime"]["normalizationProcesses"]]
    if any(limits):
        return dict(result, status="TIMEOUT" if "TIMEOUT" in limits else "LIMIT", reason="upstream normalization exceeded its process bound")
    result["reference"]["pinnedBaselineMatched"] = reference_normalized == expected
    result["reference"]["normalizedTranscript"] = reference_normalized.splitlines() if reference_normalized is not None else None
    if reference["exit"] == 0 or reference_normalized != expected:
        return dict(result, status="FAIL", reason="live pdftex complete transcript/intentional-diagnostic exit differs from the original upstream .tlg")
    command = [str(args.binary), "run-format", str(native_source.parent / "plain-init.tex"), str(native_source)]
    if expl3_plain:
        command.append("--interaction=nonstopmode")
    for path in support_roots + roots + [Path(path).resolve() for path in args.include_dir]:
        command += ["-I", str(path)]
    if case.get("max_tokens"):
        command += ["--max-tokens", str(case["max_tokens"])]
    native = run_process(command, native_source.parent, directory, "native", args.timeout)
    result["process"] = native
    if process_limit(native):
        return dict(result, status=process_limit(native), reason="native upstream test exceeded its process bound")
    raw = tex_event_transcript(native["stderr"], include_diagnostic_errors=expl3_plain)
    (directory / "native.events.log").write_text(raw + "\n", encoding="utf-8")
    observations = {"transcriptComplete": complete_frame(raw), "residualTokens": residual_tokens(native["stdout"])}
    result["observations"] = observations
    if expl3_plain:
        diagnostic = expl3_plain_diagnostic(raw)
        errors = [line for line in native["stderr"].splitlines()
                  if re.fullmatch(r"(?:.+:[0-9]+:[0-9]+: )?error:.*|latech:.*", line)]
        event = re.fullmatch(r"(.+):[0-9]+:[0-9]+: error: TeX diagnostic: (.*)", errors[0]) if len(errors) == 1 else None
        diagnostic["cliErrors"] = errors
        diagnostic["loaderMatched"] = bool(event and event[2] == EXPL3_PLAIN_ERROR
                                           and same_loader_path(event[1], unpack_output))
        observations["intentionalError"] = diagnostic
        if native["exit"] != 1 or not diagnostic["matched"] or not diagnostic["loaderMatched"]:
            return dict(result, status="FAIL", reason="native must exit 1 with exactly the recovered expl3 group error from the pinned loader inside OMIT/TIMO")
    elif re.search(r"(?:^|\n)(?:.+:[0-9]+:[0-9]+: )?error:", native["stderr"]):
        return dict(result, status="FAIL", reason="native execution reported an actual error; live reference matched")
    if not observations["transcriptComplete"]:
        gap = re.search(r"unsupported|not (?:yet )?implemented|unavailable", native["stderr"], re.I)
        return dict(result, status="UNSUPPORTED" if gap else "FAIL", reason="native execution did not complete the unchanged upstream transcript; live reference matched")
    native_normalized = normalize(directory / "native.events.log", "native", native["exit"])
    if process_limit(result["upstreamRuntime"]["normalizationProcesses"][-1]):
        return dict(result, status=process_limit(result["upstreamRuntime"]["normalizationProcesses"][-1]), reason="native transcript normalization exceeded its process bound")
    observations["transcript"] = {"actual": native_normalized.splitlines() if native_normalized is not None else None,
                                   "expected": expected.splitlines()}
    observations["pinnedBaselineMatched"] = native_normalized == expected
    if native["exit"] == 0 or native_normalized != expected:
        return dict(result, status="FAIL", reason="native complete transcript/intentional-diagnostic exit differs from the original upstream .tlg")
    if observations["residualTokens"]:
        return dict(result, status="UNSUPPORTED", reason="native execution left unexecuted upstream document tokens")
    return dict(result, status="PASS", compatibilityPass=True)


def execute_case(case, args, directory, latex_runtimes=None):
    result = {"id": case["id"], "profile": case.get("profile", case.get("targetprofile")),
              "upstream": case.get("upstream"), "compatibilityPass": False, "robustnessPassed": False}
    if not case["adapted"]:
        return dict(result, status="UNADAPTED", reason="catalog entry has no execution adapter")
    if case.get("profile") not in PROFILES:
        return dict(result, status="ERROR", reason="adapter has no recognized execution profile")
    directory.mkdir(parents=True)
    try:
        if case["profile"] in LATEX2E_SUITES:
            return execute_l3build_latex2e(case, args, directory, result, latex_runtimes if latex_runtimes is not None else {})
        if case["profile"] == "l3build-plain":
            return execute_l3build_plain(case, args, directory, result)
        if case.get("purpose", "compatibility") not in {"compatibility", "reject", "unsupported"}:
            raise ContractError("case purpose must be compatibility, reject or unsupported")
        source, source_root = copy_workspace(case, directory / "native")
        command = [str(args.binary)]
        if case["profile"] == "native-pdf":
            command += ["compile", str(source), "-o", str(directory / "native/result.pdf")]
        elif case["profile"] == "source-initex":
            command += ["initex", str(source)]
        else:
            init = within(ROOT, case["init"])
            if not init.is_relative_to(source_root):
                raise ContractError("format initialization must be inside the copied workspace")
            command += ["run-format", str(directory / "native" / init.relative_to(source_root)), str(source)]
            for path in case.get("managed_outputs", []):
                within(source.parent, path)
                command += ["--managed-output", path]
        for path in case.get("include_dirs", []) + args.include_dir:
            command += ["-I", str((ROOT / path).resolve())]
        if case["profile"] != "native-pdf" and case.get("max_tokens"):
            command += ["--max-tokens", str(case["max_tokens"])]
        process = run_process(command, directory / "native", directory, "native", args.timeout)
        result["process"] = process
        if process_limit(process):
            return dict(result, status=process_limit(process), reason="owned process stopped after resource bound")
        purpose = case.get("purpose", "compatibility")
        if purpose == "compatibility" and process["exit"] != 0 and re.search(r"unsupported|not (?:yet )?implemented|unavailable|source-profile PDF serialization", process["stderr"], re.I):
            return dict(result, status="UNSUPPORTED", expected=False, reason="engine reported an execution capability gap")
        if purpose == "compatibility" and process["exit"] != 0 and not case.get("expect", {}).get("transcript"):
            return dict(result, status="FAIL", reason="a compatibility contract requires successful execution or a complete intentional-diagnostic transcript")
        if purpose != "reject" and case["profile"] == "source-format" and process["exit"] == 0 and residual_tokens(process["stdout"]):
            return dict(result, status="UNSUPPORTED", expected=purpose == "unsupported", reason="source-format left unexecuted document tokens", observations={"residualTokens": residual_tokens(process["stdout"])})
        errors, observations = matches_contract(case, process, directory / "native")
        result["observations"] = observations
        if purpose == "unsupported":
            if process["exit"] != 0 or observations.get("residualTokens"):
                return dict(result, status="UNSUPPORTED", expected=not errors, reason="declared compatibility gap", contractErrors=errors)
            return dict(result, status="FAIL", reason="expected unsupported feature unexpectedly appeared to succeed; add a positive semantic contract")
        if purpose == "reject":
            if process["exit"] == 0 or errors:
                return dict(result, status="FAIL", reason="rejection contract failed", contractErrors=errors)
            return dict(result, status="REJECTED", robustnessPassed=True)
        if observations.get("residualTokens"):
            return dict(result, status="UNSUPPORTED", reason="source-format left unexecuted document tokens", contractErrors=errors)
        if process["exit"] != 0 and re.search(r"unsupported|not (?:yet )?implemented|unavailable|source-profile PDF serialization", process["stderr"], re.I):
            return dict(result, status="UNSUPPORTED", expected=False, reason="engine reported an execution capability gap", contractErrors=errors)
        if errors:
            return dict(result, status="FAIL", contractErrors=errors)
        expected = case.get("expect", {})
        if case["profile"] != "native-pdf" and not any(expected.get(key) for key in ("messages", "patterns", "files", "semantic_pages", "transcript")):
            raise ContractError("source compatibility requires semantic observations; exit zero alone is insufficient")
        if args.reference and case.get("reference"):
            errors, reference = run_reference(case, args, directory, source_root)
            result["reference"] = reference
            limits = [process_limit(process) for process in reference.get("processes", [])]
            if "TIMEOUT" in limits or "LIMIT" in limits:
                return dict(result, status="TIMEOUT" if "TIMEOUT" in limits else "LIMIT", contractErrors=errors,
                            reason="reference process exceeded its resource bound")
            if errors:
                return dict(result, status="SKIP" if reference.get("unavailable") else "FAIL", contractErrors=errors)
        render = expected.get("render")
        if render:
            renderer = args.renderer or shutil.which("pdftoppm")
            if not renderer:
                return dict(result, status="SKIP", reason="render contract requires --renderer <pdftoppm>")
            process = run_process([renderer, "-r", str(render.get("dpi", 72)), "-png", "-singlefile", str(directory / "native/result.pdf"), str(directory / "render")], directory, directory, "render", args.timeout)
            result["renderProcess"] = process
            if process_limit(process):
                return dict(result, status=process_limit(process), reason="PDF renderer exceeded its resource bound")
            if process["exit"] != 0:
                return dict(result, status="FAIL", reason="PDF renderer failed")
            image = png_ink(directory / "render.png")
            result["observations"]["render"] = image
            if image["nonwhite_pixels"] < render.get("min_nonwhite_pixels", 1):
                return dict(result, status="FAIL", reason="rendered page has insufficient visible ink")
            if render.get("pixel_sha256") and image["pixel_sha256"] != render["pixel_sha256"]:
                return dict(result, status="FAIL", reason="rendered pixel snapshot differs")
        return dict(result, status="PASS", compatibilityPass=True)
    except (OSError, ValueError, KeyError, IndexError, TypeError, struct.error, zlib.error, ContractError, subprocess.SubprocessError) as error:
        return dict(result, status="ERROR", reason=f"{type(error).__name__}: {error}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", choices=("smoke", "full", "upstream"), default="smoke")
    selectors = parser.add_mutually_exclusive_group()
    selectors.add_argument("--filter", default="", help="case-id substring")
    selectors.add_argument("--case", dest="case_ids", action="append", default=[], help="exact case id (repeatable)")
    parser.add_argument("--limit", type=int)
    parser.add_argument("--timeout", type=float, default=30)
    parser.add_argument("--strict", action="store_true", help="fail also for unsupported, unadapted or skipped contracts")
    parser.add_argument("--quiet", action="store_true", help="print only the final summary")
    parser.add_argument("--reference", action="store_true", help="explicitly enable installed external TeX oracle comparisons")
    parser.add_argument("--reference-bin", help="reference engine executable or bin directory; requires --reference")
    parser.add_argument("--texmf-root", type=Path, help="explicit installed texmf-dist input root for opt-in upstream format execution")
    parser.add_argument("--renderer", help="optional pdftoppm executable for render contracts")
    parser.add_argument("--include-dir", action="append", default=[], help="extra native input root, repeatable")
    parser.add_argument("--binary", type=Path, default=ROOT / "target" / "debug" / ("latech.exe" if os.name == "nt" else "latech"))
    parser.add_argument("--manifest", type=Path, default=ROOT / "conformance/cases.json")
    parser.add_argument("--catalog", type=Path, default=ROOT / "conformance/upstream.json")
    parser.add_argument("--run-id", help="optional artifact directory name (must not exist)")
    args = parser.parse_args(argv)
    if not math.isfinite(args.timeout) or args.timeout <= 0 or (args.limit is not None and args.limit <= 0):
        parser.error("timeout must be finite and positive, and limit must be positive")
    if args.reference_bin and not args.reference:
        parser.error("--reference-bin requires --reference")
    if not args.binary.is_file():
        parser.error(f"compiler binary is missing; run cargo build -p latech-cli: {args.binary}")
    args.binary = args.binary.resolve()
    run_id = args.run_id or dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%S") + f"-{os.getpid()}"
    if not re.fullmatch(r"[A-Za-z0-9_.-]+", run_id):
        parser.error("invalid run id")
    directory = ROOT / "target/conformance/runs" / run_id
    directory.mkdir(parents=True, exist_ok=False)
    scope = {"manifestPath": str(args.manifest.resolve()), "catalogPath": str(args.catalog.resolve()),
             "catalogPresent": args.catalog.is_file(), "catalogRequired": args.suite in {"full", "upstream"},
             "suite": args.suite, "filter": args.filter, "caseIds": args.case_ids, "limit": args.limit,
             "inventory": None, "suiteEligible": None, "filtered": None, "selected": None,
             "allInventorySelected": False, "entireSuiteSelected": False}
    try:
        inventory = load_cases(args.manifest, args.catalog)
        scope["inventory"] = case_counts(inventory)
        if scope["catalogRequired"] and not scope["catalogPresent"]:
            raise ContractError(f"suite '{args.suite}' requires an upstream catalog file: {args.catalog.resolve()}; generate it explicitly with blood run latech.scripts.conformance_corpus.main -- catalog")
        eligible = [case for case in inventory if (
            args.suite == "full" or (args.suite == "upstream" and case["catalogEntry"]) or (
                args.suite == "smoke" and "smoke" in case.get("suite", []) and not case["catalogEntry"]))]
        scope["suiteEligible"] = case_counts(eligible)
        if args.case_ids:
            selected_ids = set(args.case_ids)
            unknown = selected_ids - {case["id"] for case in eligible}
            if unknown:
                raise ContractError(f"exact case IDs are outside the selected suite: {sorted(unknown)}")
            cases = [case for case in eligible if case["id"] in selected_ids]
        else:
            cases = [case for case in eligible if args.filter in case["id"]]
        scope["filtered"] = case_counts(cases)
        if args.limit:
            cases = cases[:args.limit]
        scope["selected"] = case_counts(cases)
        scope["allInventorySelected"] = scope["catalogPresent"] and len(cases) == len(inventory)
        scope["entireSuiteSelected"] = len(cases) == len(eligible)
        if not cases:
            raise ContractError("selection contains no cases")
        results = []
        latex_runtimes = {}
        with (directory / "results.jsonl").open("w", encoding="utf-8") as progress:
            for case in cases:
                result = report_value(execute_case(case, args, directory / case["id"], latex_runtimes))
                results.append(result)
                progress.write(json.dumps(result, ensure_ascii=False) + "\n")
                progress.flush()
                if not args.quiet:
                    print(f"{result['status']:10} {case['id']}", flush=True)
                if len(results) == 1 or len(results) % 100 == 0:
                    write_json(directory / "report.json", {"complete": False, "runId": run_id, "casesCompleted": len(results), "resultsLog": "results.jsonl", "scope": scope})
        counts = {status: sum(result["status"] == status for result in results) for status in sorted({result["status"] for result in results})}
        compatibility = sum(result["compatibilityPass"] for result in results)
        robustness = sum(result["robustnessPassed"] for result in results)
        report = {"version": 1, "complete": True, "runId": run_id, "suite": args.suite,
                  "referenceEnabled": args.reference, "binary": str(args.binary), "counts": counts,
                  "compatibilityPassed": compatibility, "robustnessPassed": robustness, "scope": scope, "cases": results}
        write_json(directory / "report.json", report)
        summary = scope_summary(scope) + f"{len(results)} selected; compatibility passed {compatibility}; rejection contracts passed {robustness}\n" + ", ".join(f"{status}={count}" for status, count in counts.items()) + f"\nArtifacts: {directory}\n"
        (directory / "summary.txt").write_text(summary, encoding="utf-8")
        print(summary, end="")
        return 1 if any(result["status"] in BAD or (args.strict and result["status"] not in {"PASS", "REJECTED"}) for result in results) else 0
    except (OSError, ValueError, ContractError) as error:
        write_json(directory / "report.json", {"version": 1, "complete": False, "runId": run_id, "suite": args.suite, "scope": scope, "error": str(error)})
        (directory / "summary.txt").write_text(scope_summary(scope) + f"ERROR: {error}\nArtifacts: {directory}\n", encoding="utf-8")
        print(f"conformance: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
