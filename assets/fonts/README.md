# Bundled font

`LibertinusSerif-Regular.ttf` is the unmodified static TrueType serif font from
[googlefonts/libertinus](https://github.com/googlefonts/libertinus), pinned to
commit `63b24ea7904a0ae69b38732b50dc6ebc277f9b68`.

- Source: https://raw.githubusercontent.com/googlefonts/libertinus/63b24ea7904a0ae69b38732b50dc6ebc277f9b68/fonts/ttf/LibertinusSerif-Regular.ttf
- Size: 603,444 bytes.
- SHA-256: `81ea17858245163742c9f5ddf19e9c54667ee5e026708556fb1bf5dce7f92fae`.
- Copyright: The Libertinus Serif Project Authors.
- License: SIL Open Font License 1.1, reproduced in `OFL.txt`.

The compiler embeds the complete font once in each PDF, without modifying or
subsetting it. Its bytes are also embedded in the CLI executable, so no system
fonts or network access are required at compile time. This asset is not a Rust
package dependency; the parser, layout engine, TrueType reader, and PDF writer
are implemented locally with the standard library.
