# Bundled font

`LibertinusSerif-Regular.ttf` is the unmodified static TrueType serif font from
[googlefonts/libertinus](https://github.com/googlefonts/libertinus), pinned to
commit `63b24ea7904a0ae69b38732b50dc6ebc277f9b68`.

- Source: https://raw.githubusercontent.com/googlefonts/libertinus/63b24ea7904a0ae69b38732b50dc6ebc277f9b68/fonts/ttf/LibertinusSerif-Regular.ttf
- Size: 603,444 bytes.
- SHA-256: `81ea17858245163742c9f5ddf19e9c54667ee5e026708556fb1bf5dce7f92fae`.
- Copyright: The Libertinus Serif Project Authors.
- License: SIL Open Font License 1.1, reproduced in `OFL.txt`.

The CLI executable contains the original font bytes, so it needs no system
fonts or network access. The article PDF contains one font program with the
glyphs used in the document and their composite components. This asset is not a Rust
package dependency; the parser, layout engine, TrueType reader, and PDF writer
are implemented locally with the standard library.
