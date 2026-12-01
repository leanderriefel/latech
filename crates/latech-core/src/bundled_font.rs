use std::sync::OnceLock;

use crate::{BUNDLED_FONT, Font};

impl Font<'static> {
    /// Reuse the validated, immutable bundled face for this process or WASM
    /// instance. The cache retains exactly one font and its parse result; fonts
    /// supplied by callers continue to use `Font::parse` independently.
    pub fn bundled() -> Result<&'static Self, &'static str> {
        static FONT: OnceLock<Result<Font<'static>, String>> = OnceLock::new();
        FONT.get_or_init(|| Font::parse(BUNDLED_FONT))
            .as_ref()
            .map_err(String::as_str)
    }
}
