# Type 1 font-program fixtures

`cmr10.pfb` is the unchanged canonical Computer Modern Roman 10 Type 1 font
from AMSFonts 3.04, font version 003.002. Copyright (c) 1997, 2009 American
Mathematical Society. It is redistributed with the complete, unchanged
`OFL.txt` supplied by AMSFonts, under the SIL Open Font License 1.1. The
reserved font name and the font program have not been modified.

- Upstream package: <https://ctan.org/pkg/amsfonts>
- Upstream TDS archive: <https://mirrors.ctan.org/install/fonts/amsfonts.tds.zip>
- Archive font path: `fonts/type1/public/amsfonts/cm/cmr10.pfb`
- Archive license path: `doc/fonts/amsfonts/OFL.txt`
- Fixture source: the corresponding unchanged files installed by TeX Live 2026.
- Font size: 35,752 bytes.
- Font SHA-256: `fdcede8794018df5f2b58f0905fb20a2b418ed8f67b73ee12445855dfbe5b1be`.

The committed tests need no TeX installation or external tools. Expected
dictionary values, native encoding names, segment lengths and payload offsets
were independently checked against `t1disasm`, `t1rawafm` and `t1ascii` from
LCDF typetools/t1utils. The tests check font-program parsing and byte-preserving
PDF embedding data. The separate `type1_outlines.rs` regressions now decrypt and
execute charstrings, compare independent CMR10 geometry/advance goldens and check
native unhinted rasterization, flex, subroutines, seac and malformed programs.
General PostScript execution and hinting remain outside those claims. See
[TYPE1.md](../../../docs/TYPE1.md) for the current rendering boundary.

The small program fragments constructed in the Rust tests are original Latech
conformance data. Some deliberately reuse arbitrary opaque encrypted bytes: those
cases exercise clear-text/container handling and are not executable font fixtures.

The structural and lexical expectations follow these primary specifications:

- Adobe Technical Note 5040, section 3.3, segmented PFB containers:
  <https://adobe-type-tools.github.io/font-tech-notes/pdfs/5040.Download_Fonts.pdf>
- Adobe Type 1 Font Format, chapters 2 and 10, literal dictionary values,
  numeric arrays and encoding construction:
  <https://adobe-type-tools.github.io/font-tech-notes/pdfs/T1_SPEC.pdf>

Resource-limit checks exercise Latech's explicit parser policy, rather than
claiming that those limits are part of the Adobe format specification.
