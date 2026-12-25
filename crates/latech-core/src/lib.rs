//! Source analysis and the explicit article bootstrap compiler, without dependencies.

mod article;
mod article_parse;
pub mod biblatex;
pub mod bibtex;
mod bundled_font;
mod cff;
mod content;
mod cover_cache;
mod deflate;
mod dvi;
mod font;
mod font_math;
mod font_outline;
mod glyph_cache;
mod glyph_names;
mod glyph_raster;
mod input_journal;
mod lexer;
mod lint;
mod math;
mod math_raster;
mod math_render;
mod pdf_input;
mod pdf_version;
mod project;
mod raster;
mod raster_jpeg;
mod raster_png;
mod shaping;
mod source;
mod source_text;
mod stream_memo;
mod syntax;
mod tex;
mod tex_box_render;
mod tfm;
mod type1;
mod variation;

pub use article::{
    Document, Line, Page, Rule, TextRun, compile, compile_with_cancellation, compile_with_provider,
};
pub use dvi::serialize_dvi;
pub use font::{
    Cff1Charset, Cff1FontInfo, Font, FontOutlineFormat, GaspRange, Glyph, OwnedFont,
    VerticalMetrics,
};
pub use font_math::{
    MathConstant, MathConstants, MathDirection, MathGlyphAssembly, MathGlyphConstruction,
    MathGlyphInfo, MathGlyphPart, MathGlyphVariant, MathKern, MathKernCorner, MathTable,
    MathTableError, MathVariants,
};
pub use font_outline::{
    CubicPathCommand, GlyphContour, GlyphOutline, GlyphPoint, RasterGlyph, RasterOptions,
};
pub use glyph_names::{
    glyph_name_to_unicode, glyph_name_to_unicode_strict, glyph_name_to_unicode_zapf,
    glyph_name_to_unicode_zapf_strict, parse_type1_encoding,
};
pub use input_journal::{InputJournal, PrefixInputs, Recording, RemainingInputs};
pub use lexer::{Lexer, Token, TokenKind};
pub use lint::{Diagnostic, LintPolicy, Severity, lint, lint_with_provider};
pub use math::RgbColor;
pub use math_raster::{
    RasterMathOptions, RasterMathOutput, render_math_raster, render_math_raster_with_font,
};
pub use math_render::{
    MathFormat, MathOptions, MathOutput, render_math, render_math_format_with_font,
    render_math_with_font,
};
pub use pdf_input::annotations::{
    PdfAnnotation, PdfAnnotationAction, PdfAnnotationAdditionalAction,
};
pub use pdf_input::catalog as pdf_catalog;
pub use pdf_input::links::{
    PdfAction, PdfActionStep, PdfActionStructureDestination, PdfDestinationKey,
    PdfJavaScriptAction, PdfJavaScriptSource, PdfLaunchOperation, PdfLaunchTarget, PdfLaunchWin,
    PdfLink, PdfLinkSubtype, PdfLinkTarget, PdfOcgStateChange, PdfOcgStateOperation, PdfOutline,
    PdfOutlineStructureElement, PdfOutlineTarget, PdfPageDestination, PdfRemoteDestination,
    PdfRemoteFile, PdfRemoteStructureDestination, PdfRemoteTarget, PdfResetFormAction,
    PdfSetOcgStateAction, PdfSubmitFormAction, PdfSubmitFormFile, PdfUriTarget, PdfViewerAction,
};
pub use pdf_input::objects as pdf_objects;
pub use pdf_input::threads::{PdfThreadAction, PdfThreadBead, PdfThreadDestination, PdfThreadKey};
pub use pdf_input::{
    EncodedBody, ImportObjectKey, ImportObjectView, ImportSlot, PageGeometry, PdfInfo,
    PdfPageImage, SourceImage,
};
pub use pdf_version::PdfVersion;
pub use project::{
    BinaryFileInfo, BinaryInputSource, InputProvider, InputSnapshot, InputSource, JobClock,
    MemoryFiles, ProjectError, tex_input_candidates,
};
pub use raster::RasterImage;
pub use raster_jpeg::{JpegColor, JpegImage};
pub use raster_png::{
    EncodedPng, EncodedPngTransparency, MAX_PNG_INPUT_BYTES, PngColor, PngError, PngIccProfile,
    PngImage, PngPixelDimensions, PngScanlines, PngTransparency, decode_png, encode_png_rgba,
};
pub use source::{
    BinarySource, ChecksumSource, CompileError, ControlNames, ExpansionTrace, ExpansionTraces,
    GeneratedFile, LineIndex, Origin, Position, RawSourceSnapshot, RecoveredTexError, SourceFile,
    SourceMap, SourceRun, Span, SpanShift, TexLogMessage, TraceNote,
};
pub use source_text::{MAX_SOURCE_TEXT_BYTES, SourceText};
pub use stream_memo::retain_compressed_streams;
pub use syntax::{
    BibItem, BibliographyKind, BibliographyResource, Children, CitationCall, CitationSlot,
    CitationSlotKind, CitationSyntax, Name, NameId, Names, Node, NodeId, NodeKind, PreservedSyntax,
    SymbolKind, SymbolOccurrence, SyntaxSnapshot, SyntaxTree, parse,
};
pub use tex::plain_math::bootstrap_names;
pub use tex::{
    CatCode, DEFAULT_PDF_ORIGIN_SP, HyphenationPoint, MAX_EXECUTION_TOKEN_BUDGET,
    MAX_EXPANSION_DEPTH, MAX_INITIALIZATION_TOKEN_BUDGET, MAX_NATIVE_FORMAT_BYTES,
    MAX_TOKEN_BUDGET, MAX_UNPRODUCTIVE_EXPANSIONS, Magnification, ParagraphStatistics, PdfColor,
    PdfDestinationView, PdfDeviceColor, PdfGraphicsOperation, PdfInterwordSpaces, PdfLiteral,
    PdfLiteralMode, PdfLiteralOp, PdfObjectCompression, PdfStreamCompression,
    PdfStructureDestinationTarget, PdfTrailerId, PdfTransform, PreamblePoint, ShippedForm,
    ShippedGlyphComponent, ShippedItem, ShippedLayoutError, ShippedPage, ShippedPdfMark,
    ShippedPdfObject, ShippedSpecial, TexCodeLimits, TexEngine, TexFontSnapshot, TexFontSource,
    TexFormat, TexInputMode, TexInteractionMode, TexOutputMode, TexPreamble, TexToken,
    TexTokenKind, builtin_input,
};
pub use tfm::{
    ScaledTfm, ScaledTfmGlyph, Tfm, TfmExtensibleRecipe, TfmGlyph, TfmGlyphTag,
    TfmLigKernOperation, TfmLigKernStep,
};
pub use variation::{VariationAxis, VariationInstance};

pub const BUNDLED_FONT: &[u8] = include_bytes!("../../../assets/fonts/LibertinusSerif-Regular.ttf");
pub use type1::{
    Type1Encoding, Type1Font, Type1Outline, Type1PathCommand, Type1Program, Type1Subset, Type1Usage,
};

/// Native mathematical command names. Glyph availability still depends on the font.
pub fn math_commands() -> impl Iterator<Item = &'static str> {
    math::command_names()
}
