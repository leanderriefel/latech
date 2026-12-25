//! LSP editor features over the shared raw-source syntax tree. Compiler
//! diagnostics come from the separate, category-aware execution path.
use std::{
    borrow::Cow,
    cell::{LazyCell, OnceCell},
    collections::HashMap,
    error::Error,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use latech_core::{
    BUNDLED_FONT, CitationSyntax, CompileError, Font, LineIndex, LintPolicy, Node, NodeKind,
    PreservedSyntax, Severity, SourceMap, Span, SymbolKind, SyntaxSnapshot, SyntaxTree, TokenKind,
    compile_with_cancellation, parse,
};
use latech_json::{Object as Map, Value, View};
use latech_lsp_wire::{
    Connection, ErrorCode, Inbound, Lifecycle, LifecycleAction, Message, Notification, Request,
    Response, TransportOptions,
};
#[macro_use]
mod json;
mod compiler;
mod interactive;
mod protocol;
mod semantic_tokens;
mod server_transport;
mod source_profile;
mod uri;
mod workspace;
use compiler::CompileQueue;
use json::ToJson;
use protocol::{
    Diagnostic, DiagnosticRelatedInformation, DiagnosticSeverity, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, Location, NumberOrString, Position,
    PublishDiagnosticsParams, Range, TextDocumentContentChangeEvent,
};
use server_transport::Output;
use uri::{Uri, file_uri_path, output_path, output_uri, same_path};
mod commands;
mod project;
use project::Project;

const MAX_OPEN_DOCUMENTS: usize = 128;
const MAX_DOCUMENT_BYTES: usize = 32 * 1024 * 1024;
const MAX_OPEN_BYTES: usize = 64 * 1024 * 1024;

const BUILTINS: &[(&str, &str)] = &[
    (
        "documentclass",
        "Execute a document class from a .cls file; the bundled article class uses native layout services.",
    ),
    (
        "LoadClass",
        "Execute a base class from the current class, with explicit options.",
    ),
    (
        "LoadClassWithOptions",
        "Execute a base class with the current class's options.",
    ),
    (
        "usepackage",
        "Execute package files in the document preamble.",
    ),
    (
        "RequirePackage",
        "Execute package files from a class, package, or document preamble.",
    ),
    (
        "RequirePackageWithOptions",
        "Execute a package with the current class or package's options.",
    ),
    (
        "ProvidesClass",
        "Declare the executing class's name and optional version metadata.",
    ),
    (
        "ProvidesPackage",
        "Declare the executing package's name and optional version metadata.",
    ),
    (
        "PassOptionsToClass",
        "Pass options to a class before loading it.",
    ),
    (
        "PassOptionsToPackage",
        "Pass options to a package before loading it.",
    ),
    (
        "DeclareOption",
        "Declare an option handler in the executing class or package.",
    ),
    (
        "ProcessOptions",
        "Execute the current class or package's declared option handlers.",
    ),
    (
        "AtBeginDocument",
        "Register tokens to execute when the document begins.",
    ),
    (
        "AtEndDocument",
        "Register tokens to execute when the document ends.",
    ),
    (
        "PackageWarning",
        "Report a nonfatal package warning with source provenance.",
    ),
    (
        "ClassWarning",
        "Report a nonfatal class warning with source provenance.",
    ),
    ("begin", "Begin an environment."),
    ("end", "End an environment."),
    ("def", "Define a TeX macro."),
    ("gdef", "Define a global TeX macro."),
    ("edef", "Define a macro after expansion."),
    ("xdef", "Globally define a macro after expansion."),
    ("newcommand", "Define a LaTeX-style command."),
    ("renewcommand", "Redefine a LaTeX-style command."),
    ("providecommand", "Define a command if absent."),
    (
        "DeclareMathOperator",
        "Declare an AMS math operator. Use the starred form to place limits above and below the operator in display math.",
    ),
    ("newenvironment", "Define an environment."),
    ("renewenvironment", "Redefine an environment."),
    (
        "NewDocumentCommand",
        "Define a command with an argument specification.",
    ),
    (
        "RenewDocumentCommand",
        "Redefine a command with an argument specification.",
    ),
    (
        "ProvideDocumentCommand",
        "Define a command with an argument specification if absent.",
    ),
    (
        "DeclareDocumentCommand",
        "Define or replace a command with an argument specification.",
    ),
    (
        "NewExpandableDocumentCommand",
        "Define an expandable command with an argument specification.",
    ),
    (
        "RenewExpandableDocumentCommand",
        "Redefine an expandable command with an argument specification.",
    ),
    (
        "ProvideExpandableDocumentCommand",
        "Define an expandable command with an argument specification if absent.",
    ),
    (
        "DeclareExpandableDocumentCommand",
        "Define or replace an expandable command with an argument specification.",
    ),
    (
        "NewDocumentEnvironment",
        "Define an environment with an argument specification.",
    ),
    (
        "RenewDocumentEnvironment",
        "Redefine an environment with an argument specification.",
    ),
    (
        "ProvideDocumentEnvironment",
        "Define an environment with an argument specification if absent.",
    ),
    (
        "DeclareDocumentEnvironment",
        "Define or replace an environment with an argument specification.",
    ),
    ("label", "Define a cross-reference label."),
    ("ref", "Reference a label."),
    ("pageref", "Reference a label's page."),
    (
        "eqref",
        "Reference an equation number in parentheses with amsmath.",
    ),
    (
        "autoref",
        "Reference a label with its object type using hyperref.",
    ),
    (
        "nameref",
        "Reference a section or caption by name with nameref.",
    ),
    (
        "vref",
        "Reference a label with contextual page information using varioref.",
    ),
    ("cref", "Reference a list of labels by type with cleveref."),
    (
        "Cref",
        "Start a sentence with a cleveref reference to one or more labels.",
    ),
    (
        "autopageref",
        "Reference a page by name and number with hyperref.",
    ),
    ("Vref", "Start a sentence with a varioref reference."),
    (
        "vpageref",
        "Reference a page with contextual text using varioref.",
    ),
    (
        "vrefrange",
        "Reference two endpoints with contextual page information.",
    ),
    (
        "Vrefrange",
        "Start a sentence with a varioref range using cleveref.",
    ),
    (
        "vpagerefrange",
        "Reference the page range between two labels with varioref.",
    ),
    ("fullref", "Reference a label and its page with varioref."),
    (
        "Fullref",
        "Start a sentence with a label and its page using cleveref.",
    ),
    (
        "crefrange",
        "Reference a range between two labels by type with cleveref.",
    ),
    ("Crefrange", "Start a sentence with a cleveref range."),
    (
        "cpageref",
        "Reference the pages of a list of labels with cleveref.",
    ),
    ("Cpageref", "Start a sentence with a cleveref page list."),
    (
        "cpagerefrange",
        "Reference the pages between two labels with cleveref.",
    ),
    (
        "Cpagerefrange",
        "Start a sentence with a cleveref page range.",
    ),
    (
        "labelcref",
        "Reference labels without the type name using cleveref.",
    ),
    (
        "labelcpageref",
        "Reference page numbers without the type name using cleveref.",
    ),
    ("namecref", "Print the type name of a label with cleveref."),
    (
        "nameCref",
        "Print a capitalized label type name with cleveref.",
    ),
    (
        "lcnamecref",
        "Print a lowercase label type name with cleveref.",
    ),
    (
        "namecrefs",
        "Print the plural type name of a label with cleveref.",
    ),
    (
        "nameCrefs",
        "Print a capitalized plural label type name with cleveref.",
    ),
    (
        "lcnamecrefs",
        "Print a lowercase plural label type name with cleveref.",
    ),
    (
        "cite",
        "Cite one or more comma-separated bibliography keys.",
    ),
    (
        "nocite",
        "Include bibliography entries without printing a citation. Use * for all entries.",
    ),
    (
        "bibitem",
        "Define a bibliography item and its citation key in thebibliography.",
    ),
    (
        "bibliography",
        "Select comma-separated BibTeX databases and include the bibliography.",
    ),
    (
        "addbibresource",
        "Register a bibliography file with biblatex, including the .bib extension.",
    ),
    ("citet", "Make a textual citation with natbib."),
    (
        "Citet",
        "Start a sentence with a textual citation using natbib.",
    ),
    ("citep", "Make a parenthetical citation with natbib."),
    (
        "Citep",
        "Make a capitalized parenthetical citation with natbib.",
    ),
    (
        "citealt",
        "Make a textual citation without parentheses using natbib.",
    ),
    (
        "Citealt",
        "Make a capitalized textual citation without parentheses using natbib.",
    ),
    (
        "citealp",
        "Omit the outer parentheses of a natbib parenthetical citation.",
    ),
    (
        "Citealp",
        "Capitalize a natbib parenthetical citation and omit its outer parentheses.",
    ),
    ("citeauthor", "Cite the authors with natbib or biblatex."),
    (
        "Citeauthor",
        "Start a sentence with the cited authors using natbib or biblatex.",
    ),
    ("citefullauthor", "Cite the full author list with natbib."),
    ("citeyear", "Cite the year with natbib or biblatex."),
    ("citeyearpar", "Cite the year in parentheses with natbib."),
    ("citenum", "Print the citation number with natbib."),
    (
        "citetalias",
        "Use a predefined natbib citation alias in the text.",
    ),
    (
        "citepalias",
        "Use a predefined natbib citation alias in parentheses.",
    ),
    ("Cite", "Start a sentence with a biblatex citation."),
    ("parencite", "Make a parenthetical citation with biblatex."),
    (
        "Parencite",
        "Make a capitalized parenthetical citation with biblatex.",
    ),
    (
        "autocite",
        "Use the citation form configured by the biblatex autocite option.",
    ),
    (
        "Autocite",
        "Use the configured biblatex citation form at the start of a sentence.",
    ),
    (
        "textcite",
        "Integrate the cited authors into the text with biblatex.",
    ),
    (
        "Textcite",
        "Start a sentence with a textual citation using biblatex.",
    ),
    ("footcite", "Place a biblatex citation in a footnote."),
    (
        "footcitetext",
        "Supply the text of a citation footnote without adding a marker using biblatex.",
    ),
    (
        "smartcite",
        "Let the biblatex style choose a citation form for text or footnotes.",
    ),
    (
        "Smartcite",
        "Use a capitalized context-sensitive citation with biblatex.",
    ),
    ("section", "Start a section."),
    ("subsection", "Start a subsection."),
    ("subsubsection", "Start a subsubsection."),
    ("textbf", "Set an argument in bold."),
    ("textit", "Set an argument in italics."),
    ("emph", "Emphasize an argument."),
    ("newpage", "Start a new page."),
    ("par", "End a paragraph."),
    ("relax", "Do nothing."),
    (
        "catcode",
        "Change a TeX category code. Raw editor analysis may be inaccurate afterward.",
    ),
    ("iftrue", "Begin a true conditional."),
    ("iffalse", "Begin a false conditional."),
    ("else", "Switch conditional branches."),
    ("fi", "End a conditional."),
    ("csname", "Construct a control sequence name."),
    ("endcsname", "End a constructed name."),
    ("expandafter", "Change token expansion order."),
    ("noexpand", "Prevent one token expansion."),
    (
        "protected",
        "Prefix a macro definition so the macro remains unexpanded while collecting an expanded definition.",
    ),
    (
        "unexpanded",
        "Return a balanced token list without expanding its contents, including in an expanded definition.",
    ),
    (
        "expanded",
        "Expand a balanced token list while preserving protected macros and explicitly unexpanded tokens, then replay it for the surrounding context.",
    ),
    (
        "everyeof",
        "Assign scoped tokens inserted once before a physical input's natural EOF; endinput suppresses the hook.",
    ),
    (
        "errhelp",
        "Assign scoped literal help tokens attached to a TeX errmessage diagnostic; assigning help never executes it.",
    ),
    (
        "errmessage",
        "Expand and report an explicit TeX error. Opted-in source jobs can continue in noninteractive modes and still exit nonzero.",
    ),
    (
        "detokenize",
        "Convert a balanced token list to character tokens, preserving spaces and separating control words.",
    ),
    (
        "meaning",
        "Convert an unexpanded token's current meaning to character tokens.",
    ),
    (
        "escapechar",
        "Set the scoped character code used to print control sequence names; a negative value omits the escape character.",
    ),
    (
        "endlinechar",
        "Set the scoped character appended to each physical input line: 0..255 selects a character, and other values suppress insertion. The value is captured when each line is read.",
    ),
    (
        "tracingrestores",
        "Report the values restored or retained when a TeX group closes. Positive values enable the trace.",
    ),
    (
        "globaldefs",
        "Override assignment scope: positive values force global assignments, negative values force local assignments, and zero uses each assignment's prefix.",
    ),
    (
        "newif",
        "Define a scoped boolean condition and its true/false setters.",
    ),
    (
        "ifdefined",
        "Test whether an unexpanded token has a defined meaning; ordinary character tokens are defined.",
    ),
    (
        "ifcsname",
        "Expand a name through endcsname and test its binding without creating a control sequence.",
    ),
    (
        "strcmp",
        "Compare two expanded token strings lexicographically, returning -1, 0, or 1.",
    ),
    (
        "pdfstrcmp",
        "Compare two expanded token strings lexicographically, returning -1, 0, or 1.",
    ),
    (
        "pdfmatch",
        "Match an expanded regular expression against an expanded string in pdfTeX mode. Returns 1 for a match, 0 for no match, or -1 for an invalid pattern.",
    ),
    (
        "pdflastmatch",
        "Return the byte offset and text of a pdfTeX capture as offset->text. Capture 0 is the whole match. Missing captures return -1->.",
    ),
    (
        "filesize",
        "Expand a file's raw byte length; a missing file expands to no tokens. File metadata remains a tracked dependency.",
    ),
    (
        "pdffilesize",
        "Expand a file's raw byte length; a missing file expands to no tokens. File metadata remains a tracked dependency.",
    ),
    (
        "mdfivesum",
        "Expand the uppercase MD5 of an expanded token string, or use file{...} to hash a file's raw bytes.",
    ),
    (
        "pdfmdfivesum",
        "Expand the uppercase MD5 of an expanded token string, or use file{...} to hash a file's raw bytes.",
    ),
    ("ifx", "Compare two unexpanded token meanings."),
    (
        "ifincsname",
        "Test whether expansion is currently scanning a control-sequence name inside csname or ifcsname. False outside name scanning.",
    ),
    (
        "currentiflevel",
        "Expand the current conditional nesting depth as an integer.",
    ),
    (
        "currentiftype",
        "Expand the innermost open test's signed one-based TeX command code; unless makes it negative, and zero means no open conditional.",
    ),
    (
        "currentifbranch",
        "Expand the current conditional branch: zero while scanning operands or outside a conditional, one in the selected then/or branch, and minus one in the selected else branch.",
    ),
    (
        "unless",
        "Reverse the following raw boolean conditional; aliases are accepted, while ifcase and expandable wrappers are rejected.",
    ),
    ("ifnum", "Compare two integer values."),
    ("ifdim", "Compare two dimensions in integral scaled points."),
    (
        "iffontchar",
        "Test whether a metric-backed font contains the character at the given code.",
    ),
    (
        "fontcharwd",
        "Read the given character code's scaled width from a metric-backed font.",
    ),
    (
        "fontcharht",
        "Read the given character code's scaled height from a metric-backed font.",
    ),
    (
        "fontchardp",
        "Read the given character code's scaled depth from a metric-backed font.",
    ),
    (
        "fontcharic",
        "Read the given character code's scaled italic correction from a metric-backed font.",
    ),
    ("ifcat", "Compare expanded character categories."),
    ("ifodd", "Test whether an integer is odd."),
    ("ifcase", "Select an integer-indexed conditional branch."),
    ("or", "Separate branches of an ifcase conditional."),
    (
        "numexpr",
        "Evaluate an internal integer expression with checked TeX integer bounds.",
    ),
    (
        "newtoks",
        "Allocate a token register; assignments preserve token categories.",
    ),
    ("toks", "Read or assign an indexed token register."),
    ("toksdef", "Define a token-register alias."),
    (
        "the",
        "Expand an internal integer, dimension, glue, math-glue, font identity, or token-register value.",
    ),
    (
        "show",
        "Report the next unexpanded token's meaning and source/expansion context. Execution continues; source INITEX and restored-format CLI jobs exit nonzero after diagnostic reports.",
    ),
    (
        "showthe",
        "Report an internal integer, dimension, glue, math-glue, font identity, or raw token-register value with source/expansion context. Execution continues; source INITEX and restored-format CLI jobs exit nonzero after diagnostic reports.",
    ),
    (
        "showtokens",
        "Expand while seeking the opening brace, then report balanced tokens without expanding their contents, including source/expansion context. Execution continues; source INITEX and restored-format CLI jobs exit nonzero after diagnostic reports.",
    ),
    (
        "showifs",
        "Report the active e-TeX conditionals from the innermost test outward, including nesting levels and opening lines.",
    ),
    (
        "showgroups",
        "Report the active TeX groups from the innermost group outward, including each group's type and nesting level.",
    ),
    (
        "font",
        "Define a scoped font control sequence from a metric or TrueType file, optionally at a dimension or scaled by an integer. As an internal font operand, select the current font identity. TFM metrics alone do not provide a visual face for PDF painting.",
    ),
    (
        "textfont",
        "Read or assign one of the sixteen scoped text-size math-family fonts; assigning it does not select the current text font.",
    ),
    (
        "scriptfont",
        "Read or assign one of the sixteen scoped script-size math-family fonts.",
    ),
    (
        "scriptscriptfont",
        "Read or assign one of the sixteen scoped scriptscript-size math-family fonts.",
    ),
    (
        "fontdimen",
        "Read or globally assign a numbered parameter of a font, such as its space width, x-height, or quad. A font parameter assignment survives groups.",
    ),
    (
        "fontname",
        "Expand a font's external name and any explicit size.",
    ),
    (
        "nullfont",
        "Select the font with no visible glyphs and zero metrics.",
    ),
    (
        "hyphenchar",
        "Read or globally assign a font's hyphen character code.",
    ),
    (
        "defaulthyphenchar",
        "Read or assign the scoped hyphen character code used when a new font instance is loaded.",
    ),
    (
        "skewchar",
        "Read or globally assign a font's skew character code.",
    ),
    (
        "defaultskewchar",
        "Read or assign the scoped skew character code used when a new font instance is loaded.",
    ),
    (
        "newbox",
        "Allocate a box register and globally bind its literal control sequence name.",
    ),
    (
        "setbox",
        "Assign a horizontal or vertical box to a scoped box register.",
    ),
    (
        "hbox",
        "Build a restricted horizontal list, optionally to a dimension or spread by a dimension; set glue while preserving child geometry.",
    ),
    (
        "vbox",
        "Build an internal vertical list with its baseline at the final box, including ordinary paragraphs, inline math and scoped list construction; optional to or spread controls packing.",
    ),
    (
        "vtop",
        "Build an internal vertical list with its baseline at the first box, including ordinary paragraphs, inline math and scoped list construction; optional to or spread controls packing.",
    ),
    (
        "vsplit",
        "Split a restricted vertical box to a requested height, replacing its register with the pruned remainder.",
    ),
    (
        "savingvdiscards",
        "Set a positive value to save glue, kerns and penalties discarded at the top of a page or the remainder of a vertical split.",
    ),
    (
        "pagediscards",
        "Append the items discarded at the top of the page to the current vertical list, then clear the saved list. Use \\savingvdiscards to retain these items.",
    ),
    (
        "splitdiscards",
        "Append the items discarded from the top of the last \\vsplit remainder to the current vertical list, then clear the saved list. Use \\savingvdiscards to retain these items.",
    ),
    (
        "vadjust",
        "Build a scoped internal vertical list in horizontal or math mode. Its immediate material migrates after the enclosing line or adjusted hbox; optional pre material precedes paragraph lines and direct adjusted hboxes. Display migration follows its equation number, with ordinary material before pre material. Stored boxes retain adjustments until an adjusted list is packaged.",
    ),
    (
        "insert",
        "Build a scoped internal vertical list for insertion class 0..254. The source page builder accounts for the class box, count scaling, skip and dimension limit, splits with captured settings, and extracts selected material into the class box for the output routine. Held material resumes before output-routine material and old contributions; box 255 is reserved for output.",
    ),
    (
        "ignorespaces",
        "Execute in the current mode: expand and discard spaces until the next nonspace token, retaining noexpand's temporary relax behavior.",
    ),
    (
        "special",
        "Source execution expands the special's tokens when constructing its whatsit and retains the exact bytes and origin at shipout. Source PDF rejects specials by default except zero-byte markers, which leave the page unchanged. The bounded dvips backend executes authorized header resources and supported native paint procedures. Unknown executed operations fail.",
    ),
    (
        "shipout",
        "Source execution ships a box, retains its semantic page tree and executes deferred file operations. Source PDF paints positioned glyphs and rules using explicit TFM/Type1 font bindings; backend resources require explicit capabilities. The native article profile uses its own renderer.",
    ),
    (
        "deadcycles",
        "INITEX/restored source formats only: read or assign the global count of output-routine cycles without a successful shipout. Native article PDFs do not run this output routine.",
    ),
    (
        "insertpenalties",
        "Source profiles: read or assign the global insertion counter. During page planning it contributes split/float costs; during output it reports held insertion nodes. Native article PDFs use a separate renderer.",
    ),
    (
        "holdinginserts",
        "Read or assign the scoped insertion holding parameter. Positive values retain nonpainting insertion nodes in source output box 255; zero and negative values extract selected material into class boxes.",
    ),
    (
        "floatingpenalty",
        "Read or assign the scoped float cost captured when an insertion group closes. Later insertions of a class already split on the current page add their captured cost to insertpenalties.",
    ),
    (
        "pagegoal",
        "INITEX/restored source formats only: read or assign the current page builder's target height. Native article PDFs use a separate renderer.",
    ),
    (
        "pagetotal",
        "INITEX/restored source formats only: read or assign the accumulated page height, excluding its final depth. Native article PDFs use a separate renderer.",
    ),
    (
        "pagestretch",
        "INITEX/restored source formats only: read or assign the page's finite glue stretch. Native article PDFs use a separate renderer.",
    ),
    (
        "pagefilstretch",
        "INITEX/restored source formats only: read or assign the page's first-order infinite glue stretch. Native article PDFs use a separate renderer.",
    ),
    (
        "pagefillstretch",
        "INITEX/restored source formats only: read or assign the page's second-order infinite glue stretch. Native article PDFs use a separate renderer.",
    ),
    (
        "pagefilllstretch",
        "INITEX/restored source formats only: read or assign the page's third-order infinite glue stretch. Native article PDFs use a separate renderer.",
    ),
    (
        "pageshrink",
        "INITEX/restored source formats only: read or assign the page's finite glue shrink. Native article PDFs use a separate renderer.",
    ),
    (
        "pagedepth",
        "INITEX/restored source formats only: read or assign the final box depth currently held by the page builder. Native article PDFs use a separate renderer.",
    ),
    (
        "badness",
        "Read the integer badness of the most recently packed TeX box. Use \\the\\badness to print it. An overfull box has badness 1000000.",
    ),
    (
        "lastpenalty",
        "INITEX/restored source formats only: read the final list node's penalty, or zero when it is not a penalty. Native article PDFs use a separate renderer.",
    ),
    (
        "lastkern",
        "INITEX/restored source formats only: read the final list node's kern dimension, or zero when it is not a kern. Native article PDFs use a separate renderer.",
    ),
    (
        "lastskip",
        "INITEX/restored source formats only: read the final list node's glue, including stretch and shrink, or zero glue. Native article PDFs use a separate renderer.",
    ),
    (
        "lastnodetype",
        "INITEX/restored source formats only: read the e-TeX type number of the current list's last node, or -1 for an empty list or write expansion. Native article PDFs use a separate renderer.",
    ),
    (
        "unskip",
        "INITEX/restored source formats only: remove final glue where TeX permits list-tail deletion. Native article PDFs use a separate renderer.",
    ),
    (
        "unkern",
        "INITEX/restored source formats only: remove the final kern where TeX permits list-tail deletion. Native article PDFs use a separate renderer.",
    ),
    (
        "unpenalty",
        "INITEX/restored source formats only: remove the final penalty where TeX permits list-tail deletion. Native article PDFs use a separate renderer.",
    ),
    (
        "mark",
        "Capture expanded immutable tokens in a class-zero mark node. INITEX/restored source formats support page marks; native article PDFs accept restricted-list marks only.",
    ),
    (
        "marks",
        "Capture expanded immutable mark tokens for class 0..32767; class zero shares mark data. INITEX/restored source formats support page marks; native article PDFs accept restricted-list marks only.",
    ),
    (
        "topmark",
        "Expand the class-zero mark inherited from the previous page in INITEX/restored source formats. Native article page-state queries remain unsupported.",
    ),
    (
        "firstmark",
        "Expand the first class-zero mark selected for the current output page in INITEX/restored source formats. Native article page-state queries remain unsupported.",
    ),
    (
        "botmark",
        "Expand the final class-zero mark selected for the current output page in INITEX/restored source formats. Native article page-state queries remain unsupported.",
    ),
    (
        "topmarks",
        "Expand the previous page's mark for class 0..32767 in INITEX/restored source formats. Native article page-state queries remain unsupported.",
    ),
    (
        "firstmarks",
        "Expand the first mark selected for the current output page for class 0..32767 in INITEX/restored source formats. Native article page-state queries remain unsupported.",
    ),
    (
        "botmarks",
        "Expand the final mark selected for the current output page for class 0..32767 in INITEX/restored source formats. Native article page-state queries remain unsupported.",
    ),
    (
        "splitfirstmark",
        "Expand the first class-zero top-level mark in the most recent vsplit result, preserving its original tokens and source origins.",
    ),
    (
        "splitbotmark",
        "Expand the last class-zero top-level mark in the most recent vsplit result; every split resets the global split-mark state.",
    ),
    (
        "splitfirstmarks",
        "Expand the first top-level mark for class 0..32767 in the most recent vsplit result; missing classes expand to nothing.",
    ),
    (
        "splitbotmarks",
        "Expand the last top-level mark for class 0..32767 in the most recent vsplit result; retrieval expands saved commands normally.",
    ),
    (
        "box",
        "Remove a box from a register and append it to the current list; the register becomes void.",
    ),
    (
        "copy",
        "Append a copy of a register's box while preserving the register.",
    ),
    (
        "wd",
        "Read or globally change a box register's width without repacking its contents; a void register remains void.",
    ),
    (
        "ht",
        "Read or globally change a box register's height without repacking its contents; a void register remains void.",
    ),
    (
        "dp",
        "Read or globally change a box register's depth without repacking its contents; a void register remains void.",
    ),
    (
        "ifvoid",
        "Test whether a box register is void. An allocated empty box is not void.",
    ),
    (
        "ifhbox",
        "Test whether a box register contains a horizontal box.",
    ),
    (
        "ifvbox",
        "Test whether a box register contains a vertical box, including a vtop.",
    ),
    (
        "vrule",
        "Append a vertical rule, with optional width, height, and depth. Omitted height and depth run to the containing horizontal box.",
    ),
    (
        "hrule",
        "Append a horizontal rule, with optional width, height, and depth. Omitted width runs to the containing vertical box.",
    ),
    (
        "kern",
        "Append a fixed dimension of spacing in the current horizontal or vertical list.",
    ),
    (
        "penalty",
        "Append a dimensionless break penalty to a restricted list or an INITEX/restored source-format page. Native article page penalties remain unsupported.",
    ),
    (
        "hskip",
        "Append horizontal glue with optional stretch and shrink.",
    ),
    (
        "vskip",
        "Append vertical glue with optional stretch and shrink.",
    ),
    (
        "hfil",
        "Append ordinary horizontal glue with zero width and one fil of stretch in boxes or source math; lastskip retains the full glue specification.",
    ),
    (
        "hfill",
        "Append ordinary horizontal glue with zero width and one fill of stretch in boxes or source math.",
    ),
    (
        "hss",
        "Append ordinary horizontal glue with one fil of stretch and shrink in boxes or source math.",
    ),
    (
        "hfilneg",
        "Append ordinary horizontal glue with negative one fil of stretch in boxes or source math; it can cancel matching positive fil glue.",
    ),
    (
        "vfil",
        "Append vertical glue with zero width and one fil of stretch.",
    ),
    (
        "vfill",
        "Append vertical glue with zero width and one fill of stretch.",
    ),
    (
        "vss",
        "Append vertical glue with one fil of stretch and shrink.",
    ),
    (
        "vfilneg",
        "Append vertical glue with negative one fil of stretch.",
    ),
    (
        "raise",
        "Shift the following box upward in a horizontal list.",
    ),
    (
        "lower",
        "Shift the following box downward in a horizontal list.",
    ),
    (
        "moveleft",
        "Shift the following box leftward in a vertical list.",
    ),
    (
        "moveright",
        "Shift the following box rightward in a vertical list.",
    ),
    (
        "unhbox",
        "Move the contents of a horizontal box into the current horizontal list and clear the register.",
    ),
    (
        "unhcopy",
        "Copy the contents of a horizontal box into the current horizontal list and preserve the register.",
    ),
    (
        "unvbox",
        "Move the contents of a vertical box into the current vertical list and clear the register.",
    ),
    (
        "unvcopy",
        "Copy the contents of a vertical box into the current vertical list and preserve the register.",
    ),
    (
        "lastbox",
        "Remove the final box from the current list; return a void box if its final node is not a box.",
    ),
    (
        "prevdepth",
        "Read or assign the previous box depth in a vertical list; -1000pt suppresses the next baseline glue.",
    ),
    (
        "spacefactor",
        "Read or assign the current horizontal list's space factor, from 1 to 32767.",
    ),
    (
        "sfcode",
        "Read or assign a character's scoped space-factor code.",
    ),
    (
        "spaceskip",
        "Read or assign explicit interword glue. Nonzero glue overrides the current font's normal space glue.",
    ),
    (
        "xspaceskip",
        "Read or assign explicit intersentence glue, used when the current space factor is at least 2000.",
    ),
    (
        "baselineskip",
        "Read or assign the baseline-distance glue between boxes in a vertical list.",
    ),
    (
        "lineskip",
        "Read or assign the fallback glue inserted when baseline spacing is too small.",
    ),
    (
        "lineskiplimit",
        "Read or assign the minimum gap permitted before lineskip replaces baseline glue.",
    ),
    (
        "boxmaxdepth",
        "Read or assign the greatest depth preserved when packing a vertical box; excess depth moves into its height.",
    ),
    (
        "splitmaxdepth",
        "Read or assign the maximum depth of the part returned by vsplit.",
    ),
    (
        "splittopskip",
        "Read or assign the glue inserted before the first box or rule in a pruned vertical remainder.",
    ),
    (
        "everyhbox",
        "Read or assign the scoped token list executed at the beginning of each horizontal box.",
    ),
    (
        "everyvbox",
        "Read or assign the scoped token list executed at the beginning of each vertical box.",
    ),
    (
        "noboundary",
        "Suppress the adjacent font ligature boundaries in a restricted horizontal box; intervening non-character commands end suppression.",
    ),
    (
        "/",
        "Append the preceding font glyph's italic correction to the current horizontal list.",
    ),
    (
        "openin",
        "Open a numbered text input stream without executing the file.",
    ),
    ("closein", "Close a numbered text input stream."),
    (
        "ifeof",
        "Test whether a numbered text input stream has reached its end.",
    ),
    (
        "read",
        "Read balanced text into a macro using the current category codes.",
    ),
    (
        "readline",
        "Read one physical line as character tokens without ordinary category processing.",
    ),
    (
        "immediate",
        "Execute an openout, write, or closeout command now; generated files are staged until the job succeeds.",
    ),
    (
        "openout",
        "Scan a text-output filename now and open it at shipout in INITEX/restored source formats. Immediate output works in both profiles; native article PDFs reject deferred operations.",
    ),
    (
        "closeout",
        "Close a text output stream at shipout in INITEX/restored source formats, or now with immediate. Native article PDFs reject deferred operations.",
    ),
    (
        "write",
        "Capture raw tokens now and expand them with current bindings at shipout in INITEX/restored source formats; immediate expands now. Native article PDFs reject deferred writes; shell execution remains unsupported.",
    ),
    (
        "newlinechar",
        "Read or assign the character converted into a line break in text output.",
    ),
    (
        "inputlineno",
        "Read the current physical input line number.",
    ),
    (
        "year",
        "Read or assign the scoped job year; the native host starts with UTC date fields.",
    ),
    ("month", "Read or assign the scoped job month."),
    ("day", "Read or assign the scoped job day of the month."),
    (
        "time",
        "Read or assign the scoped job time as minutes after midnight.",
    ),
    (
        "jobname",
        "Expand to the main source filename without its extension.",
    ),
    (
        "creationdate",
        "Expand the frozen job creation date as a PDF date string. Native jobs capture UTC seconds; a supplied civil clock keeps its known minute precision without inventing a timezone.",
    ),
    (
        "pdfcreationdate",
        "Alias of creationdate; it does not identify this engine as pdfTeX.",
    ),
    (
        "shellescape",
        "Read the shell execution capability as an internal integer: zero, because this engine does not execute shell commands.",
    ),
    (
        "pdfshellescape",
        "Alias of the read-only shellescape capability query.",
    ),
    (
        "eTeXversion",
        "Read the compatibility value 2; the native engine's e-TeX implementation remains incomplete.",
    ),
    (
        "eTeXrevision",
        "Expand the compatibility revision .0; the native engine remains experimental.",
    ),
    (
        "currentgrouplevel",
        "Read the current TeX group nesting depth as an internal integer; the outer level is zero.",
    ),
    (
        "interactionmode",
        "Read or set the global interaction value 0=batch, 1=nonstop, 2=scroll, 3=errorstop. Explicit TeX errors can continue in modes 0 through 2 when the source job opts into recovery.",
    ),
    (
        "batchmode",
        "Select global interaction value 0. Opted-in source jobs continue after explicit TeX errors and retain the transcript in diagnostics.",
    ),
    (
        "nonstopmode",
        "Select global interaction value 1. Opted-in source jobs continue after an explicit TeX error.",
    ),
    (
        "scrollmode",
        "Select global interaction value 2. Opted-in source jobs continue after an explicit TeX error.",
    ),
    (
        "errorstopmode",
        "Select global interaction value 3. The headless engine stops immediately on an error.",
    ),
    (
        "afterassignment",
        "Save one raw token globally and insert it after the next TeX assignment; a constructed setbox inserts it at box opening.",
    ),
    (
        "aftergroup",
        "Save one raw token for the current group; saved tokens run in order after the group's state is restored.",
    ),
    (
        "ifhmode",
        "Test the executing source horizontal mode, including paragraphs and restricted horizontal boxes or alignment entries.",
    ),
    (
        "ifvmode",
        "Test the executing source outer or internal vertical mode, including vertical boxes and alignment noalign lists.",
    ),
    (
        "ifmmode",
        "Test the executing source math mode, including inline formulas, outer displays and nested math fields.",
    ),
    (
        "ifinner",
        "Test for an inner source mode, including restricted boxes, inline math and nested math fields. An outer display is not an inner math mode.",
    ),
    (
        "everyjob",
        "Store the scoped job-start hook, replayed once when an in-memory source format starts a new job. Native article builds do not execute this hook; disk format loading remains unfinished.",
    ),
    (
        "everypar",
        "Store the scoped hook executed after an ordinary source paragraph's initial indentation. Resuming after a display does not run it again.",
    ),
    (
        "everymath",
        "Store the scoped hook executed on entry to source inline math or an equation-number math group, before its first token expands.",
    ),
    (
        "everydisplay",
        "Store the scoped hook queued on entry to an outer source display, after its dimensions and math-shift group are established. Pending page output runs before the queued hook tokens.",
    ),
    (
        "everycr",
        "Store the scoped source-alignment hook, executed after preamble completion and row termination before scanning the next row or noalign material.",
    ),
    (
        "halign",
        "Source execution: construct horizontal alignment rows from real scoped templates, spans, tabskip glue and optional to/spread dimensions. Supports noalign material and empty outer-display placement; source PDF uses explicit font bindings.",
    ),
    (
        "valign",
        "Source execution: construct alignment columns from scoped vertical entries, sharing resolved heights and tabskip glue. Supports spans, periodic templates, noalign and to/spread packing in horizontal mode; vertical mode starts a paragraph first. TeX math mode rejects valign.",
    ),
    (
        "cr",
        "Terminate a source alignment preamble or row at the current alignment brace level, preserving template scanning and entry scopes.",
    ),
    (
        "crcr",
        "Terminate a source alignment row; redundant row terminators are ignored while looking for the next row.",
    ),
    (
        "span",
        "Continue a source alignment entry across the next column without closing its scope. During preamble scanning, expand the following token once.",
    ),
    (
        "omit",
        "Omit the current entry's source alignment template when used at the beginning of that entry.",
    ),
    (
        "noalign",
        "Execute a scoped internal vertical list between horizontal alignment rows; the source noalign group has currentgrouptype 7.",
    ),
    (
        "tabskip",
        "Read or assign scoped alignment intercolumn glue. Preamble assignments capture the glue for each boundary, including stretch and shrink orders.",
    ),
    (
        "output",
        "Store the scoped source-page output routine with its selected page in box 255. Paragraph and pending display state survive nested callbacks; source PDF painting uses explicit font bindings.",
    ),
    (
        "lccode",
        "Read or assign a scoped character mapping used by lowercase.",
    ),
    (
        "uccode",
        "Read or assign a scoped character mapping used by uppercase.",
    ),
    (
        "mathcode",
        "Read or assign a scoped classic TeX mathematical character code.",
    ),
    (
        "delcode",
        "Read or assign a scoped classic TeX delimiter code.",
    ),
    (
        "lowercase",
        "Transform a balanced token list through lccode while retaining token categories and control sequences.",
    ),
    (
        "uppercase",
        "Transform a balanced token list through uccode while retaining token categories and control sequences.",
    ),
    (
        "mathchar",
        "Insert an encoded classic TeX math class, family and character slot into a source math list.",
    ),
    (
        "mathchardef",
        "Define a scoped classic TeX mathematical character code alias.",
    ),
    ("mathord", "Construct an ordinary source-math atom."),
    (
        "mathop",
        "Construct a source-math operator using the selected TFM family and limit parameters.",
    ),
    (
        "mathbin",
        "Construct a binary source-math atom, with contextual class normalization.",
    ),
    ("mathrel", "Construct a relation source-math atom."),
    ("mathopen", "Construct an opening source-math atom."),
    ("mathclose", "Construct a closing source-math atom."),
    ("mathpunct", "Construct a punctuation source-math atom."),
    ("mathinner", "Construct an inner source-math atom."),
    (
        "mathchoice",
        "Execute four scoped source-math lists in order, including assignments and side effects in every branch. Conversion selects the display, text, script or scriptscript list for the actual style and continues in that branch's resulting style.",
    ),
    (
        "vcenter",
        "Build a scoped internal vertical list in source math, optionally to or spread by a dimension. Conversion centers its total height and depth on the actual style's symbol-font axis, preserving paragraphs, hooks, scripts and source origins.",
    ),
    (
        "overline",
        "Build an ordinary source-math atom with a cramped nucleus and a running overbar using the selected extension font's rule thickness. Following scripts attach in the enclosing style; aliases and rules preserve physical source origins.",
    ),
    (
        "underline",
        "Build an ordinary source-math atom with a nucleus in the current style and a running underline using the selected extension font's rule thickness. Preserve nucleus height, add rule clearance and depth, and attach scripts in the enclosing style.",
    ),
    (
        "limits",
        "Place the immediately preceding operator's scripts above and below its nucleus.",
    ),
    (
        "nolimits",
        "Place the immediately preceding operator's scripts beside its nucleus.",
    ),
    (
        "displaylimits",
        "Use limits in display style and side scripts in smaller styles for the preceding operator.",
    ),
    (
        "displaystyle",
        "Select display style and its configured family fonts inside the current source math list. Source displays have their own paragraph, spacing and equation-number lifecycle.",
    ),
    (
        "textstyle",
        "Select text style inside the current source math list.",
    ),
    (
        "scriptstyle",
        "Select script style and its configured family fonts.",
    ),
    (
        "scriptscriptstyle",
        "Select scriptscript style and its configured family fonts.",
    ),
    (
        "mkern",
        "Append an explicit source-math kern measured in mu.",
    ),
    (
        "mskip",
        "Append source-math glue with mu width, stretch and shrink.",
    ),
    (
        "over",
        "Finish the current source-math numerator and collect a denominator, using the extension font's default rule thickness.",
    ),
    (
        "atop",
        "Build a source TeX fraction with no rule; braces select the numerator and denominator scope.",
    ),
    (
        "above",
        "Build an infix source TeX fraction using an explicit dimension as its rule thickness.",
    ),
    (
        "overwithdelims",
        "Scan two source TeX delimiters, then build an infix fraction with the default rule thickness.",
    ),
    (
        "atopwithdelims",
        "Scan two source TeX delimiters, then build an infix fraction without a rule.",
    ),
    (
        "abovewithdelims",
        "Scan two source TeX delimiters and an explicit rule thickness, then collect the denominator.",
    ),
    (
        "patterns",
        "Load global language-specific Liang patterns during format initialization; native article paragraph hyphenation remains unfinished.",
    ),
    (
        "hyphenation",
        "Load global explicit hyphenation exceptions during format initialization; native article paragraph hyphenation remains unfinished.",
    ),
    (
        "setlanguage",
        "Append a nonpainting language whatsit with current hyphenation minima in a source horizontal list; the language parameter remains unchanged.",
    ),
    (
        "lastlinefit",
        "Adjust the final line's spacing toward the preceding line's spacing. Positive values specify thousandths of the adjustment, capped at 1000. Fitting requires infinite stretch in \\parfillskip and finite stretch in the side skips.",
    ),
    (
        "parshapeindent",
        "Read the indent for a one-based line of \\parshape. Later lines reuse the last indent. A nonpositive index or an empty shape gives 0pt.",
    ),
    (
        "parshapelength",
        "Read the width for a one-based line of \\parshape. Later lines reuse the last width. A nonpositive index or an empty shape gives 0pt.",
    ),
    (
        "parshapedimen",
        "Read a dimension of \\parshape. Odd indices starting at 1 select indents and even indices starting at 2 select widths. The last pair repeats. A nonpositive index or an empty shape gives 0pt.",
    ),
    (
        "interlinepenalties",
        "Set a count followed by penalties after successive lines. Line numbering continues across a display. The last value repeats. Index 0 reads the count. A normal paragraph end clears this array.",
    ),
    (
        "clubpenalties",
        "Set a count followed by penalties after successive lines. Counting restarts after a display. The last value repeats. Index 0 reads the count.",
    ),
    (
        "widowpenalties",
        "Set a count followed by penalties for leaving one, two or more lines at the end of a paragraph. The last value repeats. Index 0 reads the count.",
    ),
    (
        "displaywidowpenalties",
        "Set a count followed by penalties for leaving one, two or more lines before a display. The last value repeats. Index 0 reads the count.",
    ),
    (
        "TeXXeTstate",
        "Set a positive value to enable e-TeX's explicit left-to-right and right-to-left text direction commands.",
    ),
    (
        "beginL",
        "Start a left-to-right text segment in horizontal mode when \\TeXXeTstate is positive. Close it with \\endL.",
    ),
    (
        "endL",
        "Close the left-to-right text segment opened by \\beginL and resume the enclosing direction.",
    ),
    (
        "beginR",
        "Start a right-to-left text segment in horizontal mode when \\TeXXeTstate is positive. Close it with \\endR.",
    ),
    (
        "endR",
        "Close the right-to-left text segment opened by \\beginR and resume the enclosing direction.",
    ),
    (
        "mathaccent",
        "Build a source TeX math accent from a 15-bit code and one field, using the current family, font skew kerns and width variants; character scripts can move inside the accent.",
    ),
    (
        "delimiter",
        "Read a classic 27-bit source TeX delimiter code, using its small math character in ordinary fields or variable variants when a delimiter scanner requests it.",
    ),
    (
        "radical",
        "Build a source TeX radical from a 27-bit delimiter code and one math field, with real font variants, extensible pieces and an overbar; scripts after the field attach to the radical.",
    ),
    (
        "left",
        "Begin a scoped source-math fence group. Delimiters use the entire body's dimensions, configured variants and extensible recipes.",
    ),
    (
        "middle",
        "Insert an e-TeX middle delimiter sized from the entire fenced body; finish the current fraction segment, restore its assignments and continue in a fresh fence scope.",
    ),
    (
        "right",
        "Close a source-math fence group. The complete fenced expression becomes an inner atom and accepts following scripts.",
    ),
    (
        "currentgrouptype",
        "Read the e-TeX code of the current modeled source group, including math fields (9), math-shift groups (15) for inline math/displays/equation numbers, and left/middle fence groups (16).",
    ),
    (
        "eqno",
        "Start a right-side equation number in the outer source display's current math-shift group. Its own text-style math group runs everymath and closes with the display's final two math shifts.",
    ),
    (
        "leqno",
        "Start a left-side equation number in the outer source display's current math-shift group. Crowded or zero-width numbers use TeX's separate-line placement.",
    ),
    (
        "predisplaysize",
        "Read or assign the scoped width of the preceding source paragraph's visible final line, computed at display entry with TeX's font-quad and active-glue rules.",
    ),
    (
        "predisplaydirection",
        "Read or set the text direction preceding a display. At display entry, e-TeX sets 1 for left-to-right, -1 for right-to-left and 0 outside an explicit direction segment.",
    ),
    (
        "displaywidth",
        "Read or assign the scoped source display width. Display entry derives it from the paragraph shape at the next display line.",
    ),
    (
        "displayindent",
        "Read or assign the scoped source display indentation, initialized from hanging indentation or parshape at display entry.",
    ),
    (
        "predisplaypenalty",
        "Read or assign the page-break penalty inserted before an outer source display.",
    ),
    (
        "postdisplaypenalty",
        "Read or assign the page-break penalty inserted after an outer source display and its equation number.",
    ),
    (
        "displaywidowpenalty",
        "Read or assign the final interline penalty used when breaking the source paragraph immediately before a display.",
    ),
    (
        "abovedisplayskip",
        "Read or assign the normal scoped glue above an outer source display, including stretch and shrink.",
    ),
    (
        "belowdisplayskip",
        "Read or assign the normal scoped glue below an outer source display, including stretch and shrink.",
    ),
    (
        "abovedisplayshortskip",
        "Read or assign the scoped short glue above a source display whose preceding line permits short spacing.",
    ),
    (
        "belowdisplayshortskip",
        "Read or assign the scoped short glue below a source display. Equation-number placement can select normal spacing or suppress the lower glue.",
    ),
    (
        "newdimen",
        "Allocate a dimension register and globally define its control sequence alias.",
    ),
    (
        "dimen",
        "Read or assign an indexed dimension register in integral scaled points.",
    ),
    ("dimendef", "Define a dimension-register alias."),
    (
        "newskip",
        "Allocate a glue register and globally define its control sequence alias.",
    ),
    (
        "skip",
        "Read or assign an indexed glue register with a width and optional stretch and shrink.",
    ),
    ("skipdef", "Define a glue-register alias."),
    (
        "newmuskip",
        "Allocate a math-glue register and globally define its control sequence alias.",
    ),
    (
        "muskip",
        "Read or assign an indexed math-glue register in mu units, with optional stretch and shrink.",
    ),
    ("muskipdef", "Define a math-glue-register alias."),
    (
        "dimexpr",
        "Evaluate a dimension expression with parentheses, arithmetic precedence, rounded division, and checked scaled-point bounds.",
    ),
    (
        "glueexpr",
        "Evaluate a glue expression with dimension widths, stretch and shrink orders, and checked arithmetic.",
    ),
    (
        "muexpr",
        "Evaluate a math-glue expression in mu units with checked arithmetic.",
    ),
    (
        "newlength",
        "Allocate a LaTeX length as a glue register; report an error if the target command is already defined.",
    ),
    (
        "setlength",
        "Assign a LaTeX length from a dimension or glue value.",
    ),
    (
        "addtolength",
        "Add a dimension or glue value to a LaTeX length.",
    ),
    (
        "gluestretch",
        "Extract a glue value's stretch amount as an internal dimension.",
    ),
    (
        "glueshrink",
        "Extract a glue value's shrink amount as an internal dimension.",
    ),
    (
        "gluestretchorder",
        "Extract a glue value's stretch order: 0 for finite glue, 1 for fil, 2 for fill, or 3 for filll.",
    ),
    (
        "glueshrinkorder",
        "Extract a glue value's shrink order: 0 for finite glue, 1 for fil, 2 for fill, or 3 for filll.",
    ),
    (
        "mutoglue",
        "Convert internal math glue to ordinary glue by reinterpreting its mu amounts as point amounts; stretch and shrink orders are preserved.",
    ),
    (
        "gluetomu",
        "Convert internal ordinary glue to math glue by reinterpreting its point amounts as mu amounts; stretch and shrink orders are preserved.",
    ),
    (
        "vfuzz",
        "Read or assign the scoped vertical-box overflow tolerance dimension. Full TeX box overflow diagnostics are not implemented.",
    ),
    (
        "hfuzz",
        "Read or assign the scoped horizontal-box overflow tolerance dimension. Full TeX box overflow diagnostics are not implemented.",
    ),
    (
        "overfullrule",
        "Read or assign the scoped overfull-box marker width. TeX overfull-box marker rendering is not implemented.",
    ),
    (
        "let",
        "Copy a token's current meaning to a control sequence. Later changes to the original do not change the copy.",
    ),
    (
        "futurelet",
        "Snapshot the next token's meaning for lookahead.",
    ),
    (
        "newcounter",
        "Allocate an independent LaTeX counter; parent resets remain unsupported.",
    ),
    ("setcounter", "Set a named LaTeX counter."),
    ("addtocounter", "Add an integer to a named LaTeX counter."),
    ("stepcounter", "Increment a named LaTeX counter."),
    (
        "value",
        "Expand to a named counter's integer-register reference.",
    ),
    (
        "ExecuteOptions",
        "Execute declared default option handlers in the current resource.",
    ),
    (
        "AtEndOfClass",
        "Register tokens to execute before the current resource finishes.",
    ),
    (
        "AtEndOfPackage",
        "Register tokens to execute before the current resource finishes.",
    ),
    (
        "PackageError",
        "Stop compilation with a source-located package error.",
    ),
    (
        "ClassError",
        "Stop compilation with a source-located class error.",
    ),
];

/// Prefix maxima preserve exact existential containment even for overlapping
/// recovery nodes. A query visits logarithmically many spans, not the full CST.
#[derive(Default)]
struct SpanIndex {
    spans: Vec<Span>,
}

impl SpanIndex {
    fn new(mut spans: Vec<Span>) -> Self {
        if !spans.windows(2).all(|pair| pair[0].start <= pair[1].start) {
            spans.sort_unstable_by_key(|span| span.start);
        }
        let mut end = 0;
        for span in &mut spans {
            end = end.max(span.end);
            span.end = end;
        }
        Self { spans }
    }

    fn covering_end(&self, start: usize) -> Option<usize> {
        self.spans
            .partition_point(|span| span.start <= start)
            .checked_sub(1)
            .map(|index| self.spans[index].end)
    }

    fn contains_offset(&self, offset: usize) -> bool {
        self.covering_end(offset).is_some_and(|end| offset < end)
    }

    fn contains_span(&self, span: Span) -> bool {
        self.covering_end(span.start)
            .is_some_and(|end| span.end <= end)
    }
}

const SYMBOL_BLOCK: usize = 64;

fn symbol_bounds(syntax: &SyntaxTree) -> Vec<Span> {
    let block = |block: &[latech_core::SymbolOccurrence]| {
        block.iter().fold(block[0].span, |bounds, symbol| Span {
            start: bounds.start.min(symbol.span.start),
            end: bounds.end.max(symbol.span.end),
        })
    };
    syntax.symbols.chunks(SYMBOL_BLOCK).map(block).collect()
}

/// Source regions by category, and the extent of each block of symbols.
#[derive(Default)]
struct SyntaxRegions {
    symbol_bounds: Vec<Span>,
    /// Tokens whose commands can affect project dependencies.
    dependency_commands: OnceCell<Vec<usize>>,
    suppressed: SpanIndex,
    macro_bodies: SpanIndex,
    dependency_arguments: SpanIndex,
}

impl SyntaxRegions {
    fn new(syntax: &SyntaxTree) -> Self {
        let mut suppressed = Vec::new();
        let mut macro_bodies = Vec::new();
        let mut dependency_arguments = Vec::new();
        for node in &syntax.nodes {
            match node.kind() {
                NodeKind::Comment | NodeKind::Verbatim => suppressed.push(node.span()),
                NodeKind::MacroBody => {
                    macro_bodies.push(node.span());
                    dependency_arguments.push(node.span());
                }
                NodeKind::Group | NodeKind::OptionalArgument => {
                    dependency_arguments.push(node.span());
                }
                _ => {}
            }
        }
        Self {
            symbol_bounds: symbol_bounds(syntax),
            dependency_commands: OnceCell::new(),
            suppressed: SpanIndex::new(suppressed),
            macro_bodies: SpanIndex::new(macro_bodies),
            dependency_arguments: SpanIndex::new(dependency_arguments),
        }
    }

    /// Follow an edit without reading the moved nodes and symbols again.
    fn relocate(&mut self, syntax: &SyntaxTree, preserved: &PreservedSyntax) {
        if preserved.symbols {
            preserved.relocate(&mut self.symbol_bounds);
        } else {
            self.symbol_bounds = symbol_bounds(syntax);
        }
        for index in [
            &mut self.suppressed,
            &mut self.macro_bodies,
            &mut self.dependency_arguments,
        ] {
            preserved.relocate(&mut index.spans);
        }
    }
}

struct Revision {
    id: u64,
    /// The revision this document was edited from, when the edit kept the
    /// shared syntax snapshot alive.
    previous_id: Option<u64>,
    edit_window: Option<Window>,
    current: Mutex<bool>,
    text: Arc<str>,
    version: i32,
    syntax: SyntaxSnapshot,
    line_starts: Vec<usize>,
    ascii_lines: Vec<bool>,
    semantic_token_identity: Arc<()>,
}

/// Metadata stamp for reusing unchanged closed disk snapshots. A stamp is only
/// trusted once wall time has advanced past coarse filesystem clock granularity.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DiskStamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime_sec: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
}

impl DiskStamp {
    const SETTLE_MARGIN: Duration = Duration::from_millis(50);

    fn new(metadata: &fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Some(Self {
                len: metadata.len(),
                modified: metadata.modified().ok()?,
                dev: metadata.dev(),
                ino: metadata.ino(),
                ctime_sec: metadata.ctime(),
                ctime_nsec: metadata.ctime_nsec(),
            })
        }
        #[cfg(not(unix))]
        {
            Some(Self {
                len: metadata.len(),
                modified: metadata.modified().ok()?,
            })
        }
    }

    fn is_settled(self, now: SystemTime) -> bool {
        if !now
            .duration_since(self.modified)
            .is_ok_and(|elapsed| elapsed >= Self::SETTLE_MARGIN)
        {
            return false;
        }
        #[cfg(unix)]
        {
            let Ok(sec) = u64::try_from(self.ctime_sec) else {
                return false;
            };
            let Ok(nsec) = u32::try_from(self.ctime_nsec) else {
                return false;
            };
            let Some(ctime) = std::time::UNIX_EPOCH.checked_add(Duration::new(sec, nsec)) else {
                return false;
            };
            now.duration_since(ctime)
                .is_ok_and(|elapsed| elapsed >= Self::SETTLE_MARGIN)
        }
        #[cfg(not(unix))]
        {
            true
        }
    }
}

static NEXT_DOCUMENT_ID: AtomicU64 = AtomicU64::new(1);

struct EditedDocument {
    id: u64,
    revision: Revision,
    regions: SyntaxRegions,
    window: Window,
    has_documentclass: bool,
    compiler_candidate: bool,
}

struct Document {
    /// Token-boundary-preserving span map from the previous revision, kept
    /// only while the edit also preserves the document-level analysis flags.
    edit_preserved: Option<PreservedSyntax>,
    revision: Option<Arc<Revision>>,
    regions: SyntaxRegions,
    has_documentclass: bool,
    compiler_candidate: bool,
    bibliography_overlay: Option<OnceCell<Rc<str>>>,
    workspace_declarations: OnceCell<Arc<workspace::Declarations>>,
}

impl Drop for Document {
    fn drop(&mut self) {
        if let Some(revision) = &self.revision {
            *revision.current.lock().expect("document revision") = false;
        }
    }
}

impl std::ops::Deref for Document {
    type Target = Revision;

    fn deref(&self) -> &Revision {
        self.revision.as_deref().expect("document revision")
    }
}

impl Document {
    fn new(text: String, version: i32) -> Self {
        Self::with_language(text, version, false, Arc::new(()))
    }

    fn with_language(
        text: String,
        version: i32,
        bibliography: bool,
        semantic_token_identity: Arc<()>,
    ) -> Self {
        Self::build(text, version, bibliography, semantic_token_identity, None)
    }

    fn build(
        text: String,
        version: i32,
        bibliography: bool,
        semantic_token_identity: Arc<()>,
        edited: Option<EditedDocument>,
    ) -> Self {
        let text: Arc<str> = text.into();
        let bibliography_overlay = bibliography.then(OnceCell::new);
        let edit_window = edited.as_ref().map(|edit| edit.window);
        let source = if bibliography {
            Arc::from("")
        } else {
            Arc::clone(&text)
        };
        let (
            syntax,
            regions,
            (line_starts, ascii_lines),
            previous_id,
            edit_preserved,
            has_documentclass,
            compiler_candidate,
        ) = if let Some(EditedDocument {
            id,
            revision: old,
            mut regions,
            window,
            has_documentclass: old_has_documentclass,
            compiler_candidate: old_compiler_candidate,
        }) = edited
        {
            let mut syntax = old.syntax;
            let preserved = syntax.reparse(source);
            if let Some(preserved) = &preserved {
                regions.relocate(&syntax, preserved);
            } else {
                regions = SyntaxRegions::new(&syntax);
            }
            let mut lines = (old.line_starts, old.ascii_lines);
            window.update_lines(&mut lines.0, &mut lines.1, &text);
            let has_documentclass = text.contains("\\documentclass");
            let flags_preserved = old_has_documentclass == has_documentclass
                && preserved.as_ref().is_some_and(|p| p.symbols);
            let compiler_candidate = if flags_preserved {
                old_compiler_candidate
            } else {
                has_documentclass && project::literal_article_candidate(&text, &syntax)
            };
            let edit_preserved = preserved
                .filter(|p| p.symbols && p.text_only && old_has_documentclass == has_documentclass);
            (
                syntax,
                regions,
                lines,
                Some(id),
                edit_preserved,
                has_documentclass,
                compiler_candidate,
            )
        } else {
            let syntax = SyntaxSnapshot::new(source);
            let regions = SyntaxRegions::new(&syntax);
            let has_documentclass = text.contains("\\documentclass");
            let compiler_candidate =
                has_documentclass && project::literal_article_candidate(&text, &syntax);
            (
                syntax,
                regions,
                line_starts(&text),
                None,
                None,
                has_documentclass,
                compiler_candidate,
            )
        };
        Self {
            edit_preserved,
            revision: Some(Arc::new(Revision {
                id: NEXT_DOCUMENT_ID.fetch_add(1, Ordering::Relaxed),
                previous_id,
                edit_window,
                current: Mutex::new(true),
                text,
                version,
                syntax,
                line_starts,
                ascii_lines,
                semantic_token_identity,
            })),
            regions,
            has_documentclass,
            compiler_candidate,
            bibliography_overlay,
            workspace_declarations: OnceCell::new(),
        }
    }

    fn is_bibliography(&self) -> bool {
        self.bibliography_overlay.is_some()
    }

    fn overlay_text(&self) -> Rc<str> {
        let copy = || Rc::from(self.text.as_ref());
        self.bibliography_overlay
            .as_ref()
            .map_or_else(copy, |overlay| Rc::clone(overlay.get_or_init(copy)))
    }

    fn symbol_at(&self, offset: usize) -> Option<usize> {
        self.regions
            .symbol_bounds
            .iter()
            .enumerate()
            .filter(|(_, span)| span.start <= offset && offset < span.end)
            .flat_map(|(block, _)| {
                let start = block * SYMBOL_BLOCK;
                self.syntax.symbols[start..]
                    .iter()
                    .take(SYMBOL_BLOCK)
                    .enumerate()
                    .map(move |(i, symbol)| (start + i, symbol))
            })
            .filter(|(_, s)| s.span.start <= offset && offset < s.span.end)
            .min_by_key(|(_, s)| (s.span.end - s.span.start, s.kind == SymbolKind::Section))
            .map(|(index, _)| index)
    }

    fn citations(&self) -> &CitationSyntax {
        self.syntax.citations()
    }
}

impl Revision {
    /// Reuse the edit window only for the exact revision the client edited.
    /// Full text replacements and older snapshots need a byte comparison.
    fn unchanged_edges(
        &self,
        id: u64,
        old: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Option<(usize, usize)> {
        if self.previous_id == Some(id)
            && let Some(window) = self.edit_window
            && window.prefix + window.suffix > 0
        {
            let suffix = window.suffix.min(window.old_len - window.prefix);
            return Some((window.prefix, suffix));
        }
        let (old, new) = (old.as_bytes(), self.text.as_bytes());
        let prefix = common_prefix_checked(old, new, cancelled)?;
        let suffix = common_suffix_checked(&old[prefix..], &new[prefix..], cancelled)?;
        Some((prefix, suffix))
    }

    /// Strict UTF-16 position conversion, including CRLF, lone CR and surrogate pairs.
    fn offset(&self, position: Position) -> Option<usize> {
        let line = usize::try_from(position.line).ok()?;
        let start = *self.line_starts.get(line)?;
        if self.ascii_lines.get(line) == Some(&true) {
            let next = self.line_starts.get(line + 1).copied();
            let mut content_len = next.unwrap_or(self.text.len()) - start;
            if next.is_some() {
                let bytes = self.text.as_bytes();
                content_len = content_len.saturating_sub(
                    if content_len >= 2
                        && bytes[start + content_len - 2] == b'\r'
                        && bytes[start + content_len - 1] == b'\n'
                    {
                        2
                    } else {
                        1
                    },
                );
            }
            let character = usize::try_from(position.character).ok()?;
            return (character <= content_len).then_some(start + character);
        }
        utf16_line_offset(&self.text, start, position.character)
    }

    fn range(&self, span: Span) -> Option<Range> {
        Some(Range::new(
            self.position(span.start)?,
            self.position(span.end)?,
        ))
    }

    fn ranges(&self) -> impl FnMut(Span) -> Option<Range> + '_ {
        let mut previous = Position::default();
        let mut cursor = 0;
        let mut position = move |offset: usize| {
            let line = previous.line as usize;
            let next = if offset >= cursor
                && self
                    .line_starts
                    .get(line + 1)
                    .is_none_or(|&end| offset < end)
            {
                if !self.text.is_char_boundary(offset) {
                    return None;
                }
                let length = self.line_utf16_len(line, cursor, offset);
                Position::new(
                    previous.line,
                    previous.character.checked_add(length.try_into().ok()?)?,
                )
            } else {
                self.position(offset)?
            };
            previous = next;
            cursor = offset;
            Some(next)
        };
        move |span| Some(Range::new(position(span.start)?, position(span.end)?))
    }

    fn position(&self, offset: usize) -> Option<Position> {
        source_position_ascii(
            &self.text,
            &self.line_starts,
            Some(&self.ascii_lines),
            offset,
        )
    }

    fn line_utf16_len(&self, line: usize, start: usize, end: usize) -> usize {
        if self.ascii_lines.get(line) == Some(&true) {
            end - start
        } else {
            utf16_len(&self.text[start..end])
        }
    }
}

fn source_range(text: &str, lines: &[usize], span: Span) -> Option<Range> {
    Some(Range::new(
        source_position_ascii(text, lines, None, span.start)?,
        source_position_ascii(text, lines, None, span.end)?,
    ))
}

fn source_position_ascii(
    text: &str,
    lines: &[usize],
    ascii_lines: Option<&[bool]>,
    offset: usize,
) -> Option<Position> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let line = lines.partition_point(|&start| start <= offset) - 1;
    let start = lines[line];
    let character = if ascii_lines.is_some_and(|lines| lines.get(line) == Some(&true)) {
        offset - start
    } else {
        utf16_len(&text[start..offset])
    };
    Some(Position::new(
        u32::try_from(line).ok()?,
        u32::try_from(character).ok()?,
    ))
}

fn utf16_len(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
    }
}

fn utf16_offset(text: &str, position: Position, anchor: (Position, usize)) -> Option<usize> {
    let (origin, offset) = if position >= anchor.0 {
        anchor
    } else {
        (Position::default(), 0)
    };
    if position.line == origin.line {
        return utf16_line_offset(text, offset, position.character - origin.character);
    }
    let bytes = text.as_bytes();
    let (mut line, mut start, mut cursor) = (origin.line, offset, offset);
    while cursor < bytes.len() && line < position.line {
        match bytes[cursor] {
            b'\r' => {
                cursor += 1 + usize::from(bytes.get(cursor + 1) == Some(&b'\n'));
                start = cursor;
                line += 1;
            }
            b'\n' => {
                cursor += 1;
                start = cursor;
                line += 1;
            }
            _ => cursor += 1,
        }
    }
    if line != position.line {
        return None;
    }
    utf16_line_offset(text, start, position.character)
}

fn utf16_line_offset(text: &str, start: usize, character: u32) -> Option<usize> {
    let mut utf16 = 0u32;
    for (relative, ch) in text[start..].char_indices() {
        if matches!(ch, '\r' | '\n') {
            return (utf16 == character).then_some(start + relative);
        }
        if utf16 == character {
            return Some(start + relative);
        }
        utf16 = utf16.checked_add(ch.len_utf16() as u32)?;
        if utf16 > character {
            return None;
        }
    }
    (utf16 == character).then_some(text.len())
}

fn line_starts(text: &str) -> (Vec<usize>, Vec<bool>) {
    let mut starts = vec![0];
    starts.extend(line_breaks(text.as_bytes(), 0..text.len()));
    let ascii_lines = (0..starts.len())
        .map(|line| ascii_line(text, &starts, line))
        .collect();
    (starts, ascii_lines)
}

/// Offsets following the line terminators whose final byte lies in `range`.
fn line_breaks(bytes: &[u8], range: std::ops::Range<usize>) -> LineBreaks<'_> {
    LineBreaks {
        bytes,
        next: range.start,
        end: range.end,
        block_start: range.start,
        breaks: 0,
    }
}

struct LineBreaks<'a> {
    bytes: &'a [u8],
    next: usize,
    end: usize,
    block_start: usize,
    breaks: u16,
}

impl Iterator for LineBreaks<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        const BLOCK: usize = u16::BITS as usize;
        loop {
            while self.breaks != 0 {
                let bit = self.breaks.trailing_zeros() as usize;
                self.breaks &= self.breaks - 1;
                let offset = self.block_start + bit;
                let byte = self.bytes[offset];
                if byte == b'\n' || (byte == b'\r' && self.bytes.get(offset + 1) != Some(&b'\n')) {
                    return Some(offset + 1);
                }
            }
            if self.next >= self.end {
                return None;
            }
            let len = (self.end - self.next).min(BLOCK);
            let mut breaks = 0u16;
            for (bit, &byte) in self.bytes[self.next..self.next + len].iter().enumerate() {
                breaks |= u16::from(matches!(byte, b'\r' | b'\n')) << bit;
            }
            self.block_start = self.next;
            self.next += len;
            self.breaks = breaks;
        }
    }
}

fn ascii_line(text: &str, starts: &[usize], line: usize) -> bool {
    let end = starts.get(line + 1).copied().unwrap_or(text.len());
    text.as_bytes()[starts[line]..end].is_ascii()
}

fn common_prefix_checked<T: Eq>(a: &[T], b: &[T], cancelled: &impl Fn() -> bool) -> Option<usize> {
    let mut matched = 0;
    let mut blocks = 0;
    while a.len() - matched >= 64 && b.len() - matched >= 64 {
        if blocks % 64 == 0 && cancelled() {
            return None;
        }
        blocks += 1;
        if a[matched..matched + 64] == b[matched..matched + 64] {
            matched += 64;
        } else {
            break;
        }
    }
    let tail = a[matched..]
        .iter()
        .zip(&b[matched..])
        .take_while(|(a, b)| a == b)
        .count();
    Some(matched + tail)
}

fn common_suffix_checked<T: Eq>(a: &[T], b: &[T], cancelled: &impl Fn() -> bool) -> Option<usize> {
    let mut matched = 0;
    let mut blocks = 0;
    while a.len() - matched >= 64 && b.len() - matched >= 64 {
        if blocks % 64 == 0 && cancelled() {
            return None;
        }
        blocks += 1;
        let a_start = a.len() - matched - 64;
        let b_start = b.len() - matched - 64;
        if a[a_start..a.len() - matched] == b[b_start..b.len() - matched] {
            matched += 64;
        } else {
            break;
        }
    }
    let tail = a[..a.len() - matched]
        .iter()
        .rev()
        .zip(b[..b.len() - matched].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    Some(matched + tail)
}

/// The leading and trailing bytes that every edit in a batch left in place.
#[derive(Clone, Copy)]
struct Window {
    old_len: usize,
    prefix: usize,
    suffix: usize,
}

impl Window {
    fn unchanged(len: usize) -> Self {
        Self {
            old_len: len,
            prefix: len,
            suffix: len,
        }
    }

    fn replace(&mut self, start: usize, end: usize, len: usize) {
        self.prefix = self.prefix.min(start);
        self.suffix = self.suffix.min(len - end);
    }

    /// A break depends on its own byte and the following one, because a CR can
    /// join an LF. Keep only starts with both bytes on the same unchanged side.
    fn update_lines(self, starts: &mut Vec<usize>, ascii_lines: &mut Vec<bool>, text: &str) {
        let old_end = self.old_len - self.suffix;
        let new_end = text.len() - self.suffix;
        let head = starts.partition_point(|&start| start < self.prefix).max(1);
        let tail = starts.partition_point(|&start| start <= old_end).max(head);
        for start in &mut starts[tail..] {
            *start = *start - old_end + new_end;
        }
        let kept = starts.len() - tail;
        let changed = self.prefix.saturating_sub(1)..new_end;
        starts.splice(head..tail, line_breaks(text.as_bytes(), changed));
        let flags = (head - 1..starts.len() - kept).map(|line| ascii_line(text, starts, line));
        ascii_lines.splice(head - 1..tail, flags);
    }
}

fn is_definition(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::MacroDefinition
            | SymbolKind::LabelDefinition
            | SymbolKind::EnvironmentDefinition
    )
}

fn uri_param(params: &Value) -> Option<&str> {
    params.get("textDocument")?.get("uri")?.as_str()
}

fn position_param(params: &Value) -> Option<Position> {
    let pos = params.get("position")?;
    Some(Position::new(
        u32::try_from(pos.get("line")?.as_u64()?).ok()?,
        u32::try_from(pos.get("character")?.as_u64()?).ok()?,
    ))
}

fn edit_span(
    change: &TextDocumentContentChangeEvent,
    text: &str,
    offset: impl Fn(Position) -> Option<usize>,
) -> Option<std::ops::Range<usize>> {
    let range = change.range?;
    let start = offset(range.start)?;
    let end = if range.start == range.end {
        start
    } else {
        offset(range.end)?
    };
    if start > end
        || change
            .range_length
            .is_some_and(|n| utf16_len(&text[start..end]) != n as usize)
    {
        return None;
    }
    Some(start..end)
}

fn changed_text(
    document: &Document,
    changes: &[TextDocumentContentChangeEvent],
    max_bytes: usize,
) -> Option<(String, Window)> {
    // Descending ranges stay in the untouched prefix. A shared endpoint
    // could shift when an inserted LF joins the preceding CR.
    let descending = changes.windows(2).all(
        |pair| matches!((pair[0].range, pair[1].range), (Some(a), Some(b)) if b.end < a.start),
    );
    // Indenting distinct lines also leaves later positions intact. Empty
    // replacements could bring a lone CR and LF together.
    let separate_lines = |pair: &[TextDocumentContentChangeEvent]| {
        let (Some(a), Some(b)) = (pair[0].range, pair[1].range) else {
            return false;
        };
        a.start.line == a.end.line
            && a.end.line < b.start.line
            && !pair[0].text.is_empty()
            && !pair[0].text.contains(['\r', '\n'])
    };
    if changes.len() > 1 && (descending || changes.windows(2).all(separate_lines)) {
        let old_len = document.text.len();
        let mut len = old_len;
        let mut edits = Vec::with_capacity(changes.len());
        let mut window = Window::unchanged(old_len);
        for change in changes {
            let span = edit_span(change, &document.text, |position| document.offset(position))?;
            len = len - span.len() + change.text.len();
            if len > max_bytes {
                return None;
            }
            window.replace(span.start, span.end, old_len);
            edits.push((span, change.text.as_str()));
        }
        let mut text = String::with_capacity(len);
        let mut cursor = 0;
        if descending {
            edits.reverse();
        }
        for (span, replacement) in edits {
            text.push_str(&document.text[cursor..span.start]);
            text.push_str(replacement);
            cursor = span.end;
        }
        text.push_str(&document.text[cursor..]);
        return Some((text, window));
    }
    let mut candidate = Cow::Borrowed(document.text.as_ref());
    let mut window = Window::unchanged(candidate.len());
    let mut unchanged_until = Position::new(u32::MAX, u32::MAX);
    let mut anchor = (Position::default(), 0);
    for change in changes {
        if let Some(range) = change.range {
            let span = edit_span(change, &candidate, |position| {
                if position < unchanged_until {
                    document.offset(position)
                } else {
                    utf16_offset(&candidate, position, anchor)
                }
            })?;
            if change.text.len() > max_bytes.saturating_sub(candidate.len() - span.len()) {
                return None;
            }
            window.replace(span.start, span.end, candidate.len());
            let start = span.start;
            let end = span.end;
            match candidate {
                Cow::Borrowed(source) => {
                    candidate =
                        Cow::Owned([&source[..start], &change.text, &source[end..]].concat());
                }
                Cow::Owned(mut text) => {
                    text.replace_range(span, &change.text);
                    candidate = Cow::Owned(text);
                }
            }
            unchanged_until = unchanged_until.min(range.start);
            // A new LF can join a preceding lone CR. The line still starts
            // at the same UTF-16 position, one byte later in the new text.
            let joined = candidate[..start].ends_with('\r') && candidate[start..].starts_with('\n');
            anchor = (range.start, start + usize::from(joined));
        } else {
            if change.text.len() > max_bytes {
                return None;
            }
            window.replace(0, candidate.len(), candidate.len());
            candidate = Cow::Borrowed(&change.text);
            unchanged_until = Position::default();
            anchor = (Position::default(), 0);
        }
    }
    Some((candidate.into_owned(), window))
}

fn apply_changes(
    document: &mut Document,
    version: i32,
    changes: &[TextDocumentContentChangeEvent],
    max_bytes: usize,
) -> bool {
    // All changes in a notification are ordered; an invalid range rejects the
    // entire batch so the document cannot be partially updated.
    let Some((candidate, window)) = changed_text(document, changes, max_bytes) else {
        return false;
    };
    let bibliography = document.is_bibliography();
    let semantic_token_identity = Arc::clone(&document.semantic_token_identity);
    let id = document.id;
    let has_documentclass = document.has_documentclass;
    let compiler_candidate = document.compiler_candidate;
    let mut edited = None;
    if let Some(old_revision) = document.revision.take() {
        *old_revision.current.lock().expect("document revision") = false;
        let regions = std::mem::take(&mut document.regions);
        edited = Arc::try_unwrap(old_revision)
            .ok()
            .map(|revision| EditedDocument {
                id,
                revision,
                regions,
                window,
                has_documentclass,
                compiler_candidate,
            });
    }
    *document = Document::build(
        candidate,
        version,
        bibliography,
        semantic_token_identity,
        edited,
    );
    true
}

#[derive(Default)]
struct VersionState {
    source_definitions: Option<Arc<source_profile::Definitions>>,
    latest: HashMap<String, u64>,
    next: u64,
}

type VersionMap = Arc<Mutex<VersionState>>;

struct CompileJob {
    uri: Uri,
    text: Arc<str>,
    version: i32,
    generation: u64,
    raw: Vec<Diagnostic>,
    overlays: Vec<(PathBuf, Arc<str>)>,
    source_profile: Option<Arc<source_profile::Profile>>,
}

fn raw_diagnostics(
    document: &Document,
    uri: &str,
    documents: &HashMap<String, Document>,
    project: &Project,
) -> Vec<Diagnostic> {
    let mut range = document.ranges();
    let mut resolved_labels = None;
    let mut next = 0;
    document
        .syntax
        .diagnostics
        .iter()
        .filter_map(|item| {
            let severity = project.lint.severity(item)?;
            if item.code == LintPolicy::UNDEFINED_LABEL {
                let resolved = resolved_labels
                    .get_or_insert_with(|| project.resolved_label_spans(documents, uri));
                // References normally arrive in source order. A range can
                // put a nested reference between its two arguments.
                if resolved.get(next) != Some(&item.span) {
                    let key = |span: &Span| (span.start, span.end);
                    next = resolved.partition_point(|span| key(span) < key(&item.span));
                }
                if resolved.get(next) == Some(&item.span) {
                    next += 1;
                    return None;
                }
            }
            Some(Diagnostic {
                range: range(item.span)?,
                severity: Some(match severity {
                    Severity::Error => DiagnosticSeverity::ERROR,
                    Severity::Warning => DiagnosticSeverity::WARNING,
                }),
                code: Some(NumberOrString::String(item.code.to_string())),
                source: Some("latech raw syntax".into()),
                message: item.message.to_string(),
                ..Diagnostic::default()
            })
        })
        .chain(project.citation_diagnostics(uri, document))
        .collect()
}

fn publish(output: &Output, params: &PublishDiagnosticsParams) -> Result<(), Box<dyn Error>> {
    params.view(|view| output.notify("textDocument/publishDiagnostics", view))?;
    Ok(())
}

fn publish_document(
    output: &Output,
    uri: Uri,
    document: &Document,
    compiler: &CompileQueue,
    versions: &VersionMap,
    documents: &HashMap<String, Document>,
    project: &Project,
) -> Result<(), Box<dyn Error>> {
    let raw = raw_diagnostics(document, uri.as_str(), documents, project);
    let generation = {
        let mut state = versions.lock().expect("version state lock");
        state.next = state
            .next
            .checked_add(1)
            .expect("revision counter exhausted");
        let generation = state.next;
        state.latest.insert(uri.as_str().to_owned(), generation);
        generation
    };
    compiler.remove(uri.as_str());
    let params = PublishDiagnosticsParams::new(uri.clone(), raw, Some(document.version));
    publish(output, &params)?;
    // The compiler is intentionally separate from raw-source diagnostics. It
    // executes TeX category codes and may do substantially more work than parse.
    let source_profile = compiler.source_profile(uri.as_str());
    if (source_profile.is_some() || document.compiler_candidate)
        && let Err((job, error)) = compiler.submit(CompileJob {
            uri,
            text: Arc::clone(&document.text),
            version: document.version,
            generation,
            raw: params.diagnostics,
            overlays: documents
                .iter()
                .filter_map(|(uri, doc)| Some((file_uri_path(uri).ok()?, Arc::clone(&doc.text))))
                .collect(),
            source_profile,
        })
    {
        compiler::rejected(*job, error, versions, output);
    }
    Ok(())
}

fn indexed_range(index: &LineIndex<'_>, span: Span) -> Option<Range> {
    let start = index.position(span.start)?;
    let end = index.position(span.end)?;
    Some(Range::new(
        Position::new(start.line, start.character),
        Position::new(end.line, end.character),
    ))
}

struct ExecutionLocations<'a> {
    root: &'a Uri,
    map: &'a SourceMap,
    indexes: HashMap<usize, LineIndex<'a>>,
    index_bytes: usize,
}

impl<'a> ExecutionLocations<'a> {
    fn new(root: &'a Uri, map: &'a SourceMap) -> Self {
        Self {
            root,
            map,
            indexes: HashMap::new(),
            index_bytes: 0,
        }
    }

    fn location(&mut self, span: Span) -> Option<Location> {
        const MAX_INDEX_BYTES: usize = 8 * 1024 * 1024;
        let (file, local) = self.map.locate_display(span)?;
        let uri = if self.map.is_main_source(file) {
            self.root.clone()
        } else if file.path.starts_with("latech:") {
            file.path.parse().ok()?
        } else {
            output_uri(Path::new(&file.path)).parse().ok()?
        };
        // A job can read several snapshots of the same generated path.
        let key = file.span.start;
        let range = if let Some(index) = self.indexes.get(&key) {
            indexed_range(index, local)?
        } else {
            let index = LineIndex::new(&file.text);
            let range = indexed_range(&index, local)?;
            if index.storage_bytes() <= MAX_INDEX_BYTES - self.index_bytes {
                self.index_bytes += index.storage_bytes();
                self.indexes.insert(key, index);
            }
            range
        };
        Some(Location::new(uri, range))
    }
}

fn execution_diagnostic(
    locations: &mut ExecutionLocations<'_>,
    error: &CompileError,
    warning: bool,
    anchor_root: bool,
) -> (Uri, Diagnostic) {
    let root = locations.root;
    let map = locations.map;
    let mut related: Vec<_> = error
        .notes
        .iter()
        .filter_map(|note| {
            Some(DiagnosticRelatedInformation {
                location: locations.location(note.span)?,
                message: note.message.clone(),
            })
        })
        .collect();
    let mut primary = error.span;
    if anchor_root {
        if map
            .locate(primary)
            .is_some_and(|(file, _)| !map.is_main_source(file))
            && let Some(location) = locations.location(primary)
            && &location.uri != root
        {
            related.insert(
                0,
                DiagnosticRelatedInformation {
                    location,
                    message: if warning {
                        "warning in included source".into()
                    } else {
                        "error in included source".into()
                    },
                },
            );
        }
        for _ in 0..64 {
            let Some((file, _)) = map.locate(primary) else {
                break;
            };
            if map.is_main_source(file) {
                break;
            }
            let Some(origin) = file.included_from else {
                break;
            };
            primary = map.error(origin, "").span;
        }
    }
    let location = locations
        .location(primary)
        .filter(|location| !anchor_root || &location.uri == root)
        .unwrap_or_else(|| {
            Location::new(
                root.clone(),
                Range::new(Position::new(0, 0), Position::new(0, 0)),
            )
        });
    (
        location.uri,
        Diagnostic {
            range: location.range,
            severity: Some(if warning {
                DiagnosticSeverity::WARNING
            } else {
                DiagnosticSeverity::ERROR
            }),
            code: Some(NumberOrString::String(if warning {
                "C0002".into()
            } else {
                "C0001".into()
            })),
            source: Some("latech compiler".into()),
            message: error.message.clone(),
            related_information: (!related.is_empty()).then_some(related),
        },
    )
}

fn compiler_diagnostics(
    job: &CompileJob,
    font: &Font<'_>,
    stale: &dyn Fn() -> bool,
) -> Vec<Diagnostic> {
    let path = file_uri_path(job.uri.as_str()).ok();
    let name = path.as_ref().map_or_else(
        || job.uri.as_str().to_owned(),
        |p| p.to_string_lossy().into_owned(),
    );
    let mut files = latech_host::LocalFiles::new(
        path.as_ref()
            .and_then(|p| p.parent())
            .unwrap_or(Path::new(".")),
    );
    for (path, text) in &job.overlays {
        let _ = files.overlay(path, text.to_string());
    }
    let result = compile_with_cancellation(&job.text, &name, font, &mut files, Some(stale));
    if stale() {
        return Vec::new();
    }
    let (map, error) = match result {
        Ok(document) => (document.source_map, None),
        Err(failure) => (*failure.source_map, Some(failure.error)),
    };
    let mut locations = ExecutionLocations::new(&job.uri, &map);
    let mut diagnostics = Vec::new();
    for warning in &map.warnings {
        if stale() {
            return Vec::new();
        }
        diagnostics.push(execution_diagnostic(&mut locations, warning, true, true).1);
    }
    if let Some(error) = error
        && !stale()
    {
        diagnostics.push(execution_diagnostic(&mut locations, &error, false, true).1);
    }
    diagnostics
}

fn refresh_roots(
    output: &Output,
    documents: &HashMap<String, Document>,
    compiler: &CompileQueue,
    versions: &VersionMap,
    except: &str,
    project: &Project,
) -> Result<(), Box<dyn Error>> {
    for (uri, document) in documents {
        if uri != except
            && (except.is_empty()
                || project.connected(uri, except)
                || project.citation_related(uri, except)
                || compiler.source_profile(uri).is_some())
        {
            publish_document(
                output,
                uri.parse()?,
                document,
                compiler,
                versions,
                documents,
                project,
            )?;
        }
    }
    Ok(())
}

fn notification(
    output: &Output,
    documents: &mut HashMap<String, Document>,
    message: Notification,
    compiler: &CompileQueue,
    versions: &VersionMap,
    project: &mut Project,
) -> Result<(), Box<dyn Error>> {
    match message.method.as_str() {
        "workspace/didChangeConfiguration" => {
            let mut changed = match compiler.configure_source(&message.params) {
                Ok(true) => {
                    project.set_citation_root(&message.params);
                    true
                }
                Ok(false) => false,
                Err(error) => {
                    output.send(Message::Notification(Notification::new(
                        "window/logMessage".into(),
                        json!({"type": 1, "message": format!("Source diagnostic settings rejected; the previous profile remains active: {error}")}),
                    )))?;
                    false
                }
            };
            match project.configure_bibliography(&message.params) {
                Ok(applied) => changed |= applied,
                Err(error) => output.send(Message::Notification(Notification::new(
                    "window/logMessage".into(),
                    json!({"type": 1, "message": format!("Bibliography settings rejected: {error}")}),
                )))?,
            }
            if changed {
                project.refresh_citations(documents);
            }
            match project.configure_lint(&message.params) {
                Ok(applied) => changed |= applied,
                Err(error) => output.send(Message::Notification(Notification::new(
                    "window/logMessage".into(),
                    json!({"type": 1, "message": format!("Lint settings rejected: {error}")}),
                )))?,
            }
            if changed {
                refresh_roots(output, documents, compiler, versions, "", project)?;
            }
        }
        "textDocument/didOpen" => {
            let params = DidOpenTextDocumentParams::decode(message.params)?;
            let doc = params.text_document;
            let uri = doc.uri;
            let previous = documents.get(uri.as_str()).map_or(0, |doc| doc.text.len());
            let bytes: usize = documents.values().map(|doc| doc.text.len()).sum();
            if (!documents.contains_key(uri.as_str()) && documents.len() >= MAX_OPEN_DOCUMENTS)
                || doc.text.len() > MAX_DOCUMENT_BYTES
                || doc.text.len() > MAX_OPEN_BYTES.saturating_sub(bytes - previous)
            {
                return Err("open document exceeds server source limits".into());
            }
            let bibliography = project::is_bibliography(&uri, &doc.language_id);
            documents.insert(
                uri.as_str().into(),
                Document::with_language(doc.text, doc.version, bibliography, Arc::new(())),
            );
            project.refresh(documents);
            project.refresh_citations(documents);
            if let Some(document) = documents.get(uri.as_str()) {
                publish_document(
                    output,
                    uri.clone(),
                    document,
                    compiler,
                    versions,
                    documents,
                    project,
                )?;
                refresh_roots(output, documents, compiler, versions, uri.as_str(), project)?;
            }
        }
        "textDocument/didChange" => {
            let params = DidChangeTextDocumentParams::decode(message.params)?;
            let uri = params.text_document.uri;
            let bytes: usize = documents.values().map(|doc| doc.text.len()).sum();
            let Some(doc) = documents.get_mut(uri.as_str()) else {
                return Ok(());
            };
            if params.text_document.version <= doc.version {
                return Ok(());
            }
            let max_bytes = MAX_DOCUMENT_BYTES.min(MAX_OPEN_BYTES - (bytes - doc.text.len()));
            if !apply_changes(
                doc,
                params.text_document.version,
                &params.content_changes,
                max_bytes,
            ) {
                eprintln!("latech-lsp: rejected invalid edit batch for {uri:?}");
                return Ok(());
            }
            project.refresh(documents);
            project.refresh_citations(documents);
            if let Some(document) = documents.get(uri.as_str()) {
                publish_document(
                    output,
                    uri.clone(),
                    document,
                    compiler,
                    versions,
                    documents,
                    project,
                )?;
                refresh_roots(output, documents, compiler, versions, uri.as_str(), project)?;
            }
        }
        "textDocument/didClose" => {
            let params = DidCloseTextDocumentParams::decode(message.params)?;
            let uri = params.text_document.uri;
            versions
                .lock()
                .expect("version state lock")
                .latest
                .remove(uri.as_str());
            documents.remove(uri.as_str());
            compiler.remove(uri.as_str());
            project.refresh(documents);
            project.refresh_citations(documents);
            publish(
                output,
                &PublishDiagnosticsParams::new(uri.clone(), Vec::new(), None),
            )?;
            refresh_roots(output, documents, compiler, versions, uri.as_str(), project)?;
        }
        "workspace/didChangeWatchedFiles" => {
            compiler.source_context_changed(&message.params)?;
            project.watch_bibliography(&message.params);
            project.refresh(documents);
            project.refresh_citations(documents);
            refresh_roots(output, documents, compiler, versions, "", project)?;
        }
        _ => {}
    }
    Ok(())
}

fn location(document: &Document, uri: &str, index: usize) -> Option<Value> {
    Some(json!({ "uri": uri, "range": document.range(document.syntax.symbols.get(index)?.span)? }))
}

fn command_docs(name: &str) -> Option<&'static str> {
    BUILTINS.iter().find(|(builtin, _)| *builtin == name).map(|(_, docs)| *docs)
        .or_else(|| latech_core::math_commands().any(|command| command == name)
            .then_some("Native mathematical command. Geometry is shared by PDF and SVG; available glyphs and alphabet variants depend on the font."))
}

fn definition_category(document: &Document, span: Span) -> &'static str {
    binding_category(&document.text, &document.syntax, span)
}

// A direct command's source range includes its escape character. For
// \csname syntax the range covers just the name between the two commands.
fn constructed_control(text: &str, span: Span) -> bool {
    text.as_bytes().get(span.start) != Some(&b'\\')
}

fn binding_command_before<'a>(
    text: &'a str,
    tokens: &[latech_core::Token],
    before: usize,
    span: Span,
) -> Option<&'a str> {
    let mut previous = tokens[..before]
        .iter()
        .rev()
        .filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment));
    let mut token = previous.next()?;
    if &text[token.span.start..token.span.end] == "\\csname" && constructed_control(text, span) {
        token = previous.next()?;
    }
    if token.kind == TokenKind::OpenBrace {
        token = previous.next()?;
    }
    if &text[token.span.start..token.span.end] == "*" {
        token = previous.next()?;
    }
    (token.kind == TokenKind::Command).then(|| &text[token.span.start..token.span.end])
}

fn binding_command<'a>(text: &'a str, syntax: &SyntaxTree, span: Span) -> Option<&'a str> {
    let before = syntax
        .tokens
        .partition_point(|token| token.span.start < span.start);
    binding_command_before(text, &syntax.tokens, before, span)
}

fn binding_category_lower_before(
    text: &str,
    tokens: &[latech_core::Token],
    before: usize,
    span: Span,
) -> &'static str {
    match binding_command_before(text, tokens, before, span) {
        Some("\\let") => "control sequence alias",
        Some("\\def" | "\\gdef" | "\\edef" | "\\xdef") if constructed_control(text, span) => {
            "constructed control sequence"
        }
        Some("\\font") => "font control sequence",
        Some("\\newbox") => "box register",
        Some("\\DeclareMathOperator") => "math operator",
        _ => "control sequence",
    }
}

fn binding_category(text: &str, syntax: &SyntaxTree, span: Span) -> &'static str {
    match binding_command(text, syntax, span) {
        Some("\\let") => "Control sequence alias",
        Some("\\def" | "\\gdef" | "\\edef" | "\\xdef") if constructed_control(text, span) => {
            "Constructed control sequence"
        }
        Some("\\font") => "Font control sequence",
        Some("\\newbox") => "Box register",
        Some("\\DeclareMathOperator") => "Math operator",
        _ => "Control sequence",
    }
}

fn hover(
    document: &Document,
    pos: Position,
    definition: impl FnOnce(usize) -> Option<(&'static str, String)>,
) -> Value {
    let Some(offset) = document.offset(pos) else {
        return Value::Null;
    };
    if let Some(index) = document.symbol_at(offset) {
        let s = &document.syntax.symbols[index];
        let control_name = || {
            let spelling = &document.text[s.span.start..s.span.end];
            if constructed_control(&document.text, s.span) {
                format!("\\csname {spelling}\\endcsname")
            } else {
                spelling.to_owned()
            }
        };
        let site = if matches!(
            s.kind,
            SymbolKind::MacroReference
                | SymbolKind::EnvironmentReference
                | SymbolKind::LabelReference
        ) {
            definition(index)
        } else {
            None
        };
        let mut text = match s.kind {
            SymbolKind::MacroDefinition => {
                format!(
                    "{} `{}` defined here (raw source)",
                    definition_category(document, s.span),
                    control_name()
                )
            }
            SymbolKind::MacroReference => {
                let category = site
                    .as_ref()
                    .map_or("Control sequence", |(category, _)| *category);
                format!("{category} `{}`", control_name())
            }
            SymbolKind::LabelDefinition => format!("Label `{}` defined here", s.name),
            SymbolKind::LabelReference => format!("Reference to label `{}`", s.name),
            SymbolKind::EnvironmentDefinition => format!("Environment `{}` defined here", s.name),
            SymbolKind::EnvironmentReference => format!("Environment `{}`", s.name),
            SymbolKind::Section => format!("Section: {}", s.name),
        };
        if let Some((_, location)) = site {
            text.push_str(&format!("\n\n{location}"));
        } else if s.kind == SymbolKind::MacroReference
            && s.target.is_none()
            && let Some(docs) = command_docs(s.name.trim_start_matches('\\'))
        {
            text.push_str(&format!("\n\n{docs}"));
        }
        let definition = match s.kind {
            SymbolKind::MacroDefinition => Some(s),
            SymbolKind::MacroReference => s.target.map(|id| &document.syntax.symbols[id]),
            _ => None,
        };
        if let Some(definition) = definition
            && let Some(value) = document.syntax.let_source(&document.text, definition.span)
        {
            let source = &document.text[value.start..value.end];
            text.push_str(&format!(
                "\n\nRaw `\\let` declaration. When executed, it copies the meaning of `{source}` at the declaration."
            ));
        }
        return json!({ "contents": {"kind": "markdown", "value": text}, "range": document.range(s.span) });
    }
    let tokens = &document.syntax.tokens;
    let token = tokens
        .get(tokens.partition_point(|token| token.span.end <= offset))
        .filter(|token| token.kind == TokenKind::Command && token.span.start <= offset);
    let Some(token) = token else {
        return Value::Null;
    };
    let name = &document.text[token.span.start + 1..token.span.end];
    let Some(docs) = command_docs(name) else {
        return Value::Null;
    };
    json!({ "contents": {"kind": "markdown", "value": format!("`\\{name}` — {docs}")}, "range": document.range(token.span) })
}

fn scope_at(document: &Document, offset: usize) -> usize {
    document
        .syntax
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (index, node.span()))
        .filter(|(_, span)| span.start <= offset && offset < span.end)
        .min_by_key(|(_, span)| span.end - span.start)
        .map_or(document.syntax.root, |(index, _)| index)
}

fn scope_contains(document: &Document, ancestor: usize, descendant: usize) -> bool {
    (ancestor..document.syntax.nodes[ancestor].after()).contains(&descendant)
}

fn suppressed_completion_region(document: &Document, offset: usize) -> bool {
    document.regions.suppressed.contains_offset(offset)
}

enum CompletionText<'a> {
    Borrowed(&'a str),
    Owned(String),
    Shared(Rc<str>),
}

impl CompletionText<'_> {
    fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(text) => text,
            Self::Owned(text) => text,
            Self::Shared(text) => text,
        }
    }
}

struct CompletionItem<'a> {
    label: CompletionText<'a>,
    kind: u32,
    detail: Option<CompletionText<'a>>,
    documentation: Option<&'static str>,
}

enum CompletionReply<'a> {
    Items {
        range: Range,
        items: Vec<CompletionItem<'a>>,
        incomplete: Option<bool>,
    },
    Empty,
    Null,
}

impl CompletionReply<'_> {
    fn view<R>(&self, prepare: impl FnOnce(View<'_>) -> R) -> R {
        match self {
            Self::Null => prepare(View::Value(&Value::Null)),
            Self::Empty => prepare(View::Array(&[])),
            Self::Items {
                range,
                items,
                incomplete,
            } => {
                let start = [
                    ("character", View::U32(range.start.character)),
                    ("line", View::U32(range.start.line)),
                ];
                let end = [
                    ("character", View::U32(range.end.character)),
                    ("line", View::U32(range.end.line)),
                ];
                let range_fields = [("end", View::Object(&end)), ("start", View::Object(&start))];
                let range_view = View::Object(&range_fields);
                let text_edits: Vec<[(&str, View<'_>); 2]> = items
                    .iter()
                    .map(|item| {
                        [
                            ("newText", View::String(item.label.as_str())),
                            ("range", range_view),
                        ]
                    })
                    .collect();
                let mut fields = Vec::with_capacity(items.len() * 5);
                let mut ends = Vec::with_capacity(items.len());
                for (item, text_edit) in items.iter().zip(&text_edits) {
                    if let Some(detail) = &item.detail {
                        fields.push(("detail", View::String(detail.as_str())));
                    }
                    if let Some(documentation) = item.documentation {
                        fields.push(("documentation", View::String(documentation)));
                    }
                    fields.push(("kind", View::U32(item.kind)));
                    fields.push(("label", View::String(item.label.as_str())));
                    fields.push(("textEdit", View::Object(text_edit)));
                    ends.push(fields.len());
                }
                let mut cursor = 0;
                let objects: Vec<_> = ends
                    .into_iter()
                    .map(|end| View::Object(&fields[std::mem::replace(&mut cursor, end)..end]))
                    .collect();
                if let Some(is_incomplete) = *incomplete {
                    let list = [
                        ("isIncomplete", View::Bool(is_incomplete)),
                        ("items", View::Array(&objects)),
                    ];
                    prepare(View::Object(&list))
                } else {
                    prepare(View::Array(&objects))
                }
            }
        }
    }

    #[cfg(test)]
    fn to_value(&self) -> Value {
        let bytes = self
            .view(|view| view.serialize(latech_json::OutputLimit::default()))
            .expect("serialize test completion reply");
        latech_json::parse(&bytes, latech_json::Limits::default())
            .expect("parse test completion reply")
    }
}

fn completion<'a>(
    document: &'a Document,
    offset: usize,
    add_imports: impl FnOnce(SymbolKind, &str, &mut Vec<CompletionItem<'a>>),
) -> CompletionReply<'a> {
    if suppressed_completion_region(document, offset) {
        return CompletionReply::Empty;
    }
    let scope = LazyCell::new(|| scope_at(document, offset));
    let visible =
        |ancestor| ancestor == document.syntax.root || scope_contains(document, ancestor, *scope);
    let tokens = &document.syntax.tokens;
    let command = tokens
        .get(tokens.partition_point(|token| token.span.end < offset))
        .and_then(|t| {
            (t.kind == TokenKind::Command && t.span.start < offset)
                .then(|| (&document.text[t.span.start + 1..offset], t.span))
        })
        .or_else(|| {
            document.syntax.symbols.iter().find_map(|s| {
                (s.kind == SymbolKind::MacroReference
                    && s.span.start <= offset
                    && offset <= s.span.end
                    && constructed_control(&document.text, s.span))
                .then(|| (&document.text[s.span.start..offset], s.span))
            })
        });
    let mut items = Vec::new();
    let range;
    if let Some((prefix, span)) = command {
        let Some(found_range) = document.range(span) else {
            return CompletionReply::Empty;
        };
        range = found_range;
        let in_csname = constructed_control(&document.text, span);
        // Stable label deduplication keeps the most recent visible definition.
        for s in document.syntax.symbols.iter().rev() {
            if s.kind == SymbolKind::MacroDefinition && s.span.start < offset {
                let name = s.name.strip_prefix('\\').unwrap_or(&s.name);
                // A punctuation-bearing name needs \csname syntax. A direct
                // command edit would terminate at the first non-letter.
                if in_csname != constructed_control(&document.text, s.span)
                    && !name.bytes().all(|byte| byte.is_ascii_alphabetic())
                {
                    continue;
                }
                if name.starts_with(prefix) && visible(s.scope) {
                    let label = if in_csname {
                        CompletionText::Borrowed(name)
                    } else {
                        CompletionText::Borrowed(s.name.as_str())
                    };
                    let detail = match definition_category(document, s.span) {
                        "Control sequence alias" => "Document control sequence alias (raw source)",
                        "Constructed control sequence" => {
                            "Document constructed control sequence (raw source)"
                        }
                        "Font control sequence" => "Document font control sequence (raw source)",
                        "Box register" => "Document box register (raw source)",
                        "Math operator" => "Document math operator (raw source)",
                        _ => "Document control sequence (raw source)",
                    };
                    items.push(CompletionItem {
                        label,
                        kind: 3,
                        detail: Some(CompletionText::Borrowed(detail)),
                        documentation: None,
                    });
                }
            }
        }
        if in_csname {
            return sorted_completions(range, items);
        }
        add_imports(
            SymbolKind::MacroDefinition,
            &document.text[span.start..offset],
            &mut items,
        );
        for &(name, docs) in BUILTINS {
            if name.starts_with(prefix) {
                items.push(CompletionItem {
                    label: CompletionText::Owned(format!("\\{name}")),
                    kind: 3,
                    detail: Some(CompletionText::Borrowed("TeX / LaTeX command")),
                    documentation: Some(docs),
                });
            }
        }
        for name in latech_core::math_commands() {
            if name.starts_with(prefix) && !BUILTINS.iter().any(|(builtin, _)| *builtin == name) {
                items.push(CompletionItem {
                    label: CompletionText::Owned(format!("\\{name}")),
                    kind: 3,
                    detail: Some(CompletionText::Borrowed("Native math command")),
                    documentation: None,
                });
            }
        }
    } else {
        let head = &document.text[..offset];
        let context = ["\\begin{", "\\end{"]
            .iter()
            .filter_map(|marker| head.rfind(marker).map(|at| (at, *marker)))
            .max_by_key(|(at, _)| *at);
        let Some((at, marker)) = context else {
            return CompletionReply::Empty;
        };
        // A matching string in a comment, escaped command, or verbatim
        // body is not an actual environment command token.
        let command_end = at + marker.len() - 1;
        if !tokens
            .get(tokens.partition_point(|token| token.span.start < at))
            .is_some_and(|token| {
                token.kind == TokenKind::Command
                    && token.span.start == at
                    && token.span.end == command_end
            })
        {
            return CompletionReply::Empty;
        }
        let start = at + marker.len();
        let prefix = &document.text[start..offset];
        if prefix.contains('}') || prefix.contains('\r') || prefix.contains('\n') {
            return CompletionReply::Empty;
        }
        let tail = &document.text[offset..];
        let close = tail.find('}');
        let line_end = tail.find(['\r', '\n']);
        let end = match (close, line_end) {
            (Some(close), Some(line_end)) if close < line_end => offset + close,
            (Some(close), None) => offset + close,
            _ => offset,
        };
        let Some(found_range) = document.range(Span { start, end }) else {
            return CompletionReply::Empty;
        };
        range = found_range;
        if "document".starts_with(prefix) {
            items.push(CompletionItem {
                label: CompletionText::Borrowed("document"),
                kind: 7,
                detail: None,
                documentation: None,
            });
        }
        for s in &document.syntax.symbols {
            if s.kind == SymbolKind::EnvironmentDefinition
                && s.name.starts_with(prefix)
                && s.span.start < offset
                && visible(s.scope)
            {
                items.push(CompletionItem {
                    label: CompletionText::Borrowed(s.name.as_str()),
                    kind: 7,
                    detail: Some(CompletionText::Borrowed("Document environment")),
                    documentation: None,
                });
            }
        }
        add_imports(SymbolKind::EnvironmentDefinition, prefix, &mut items);
        if marker == "\\end{" {
            for node in &document.syntax.nodes {
                if let Some(name) = document.syntax.environment(node)
                    && node.span().start < offset
                    && offset <= node.span().end
                    && name.starts_with(prefix)
                {
                    items.push(CompletionItem {
                        label: CompletionText::Borrowed(name),
                        kind: 7,
                        detail: Some(CompletionText::Borrowed("Open environment")),
                        documentation: None,
                    });
                }
            }
        }
    }
    sorted_completions(range, items)
}

fn sorted_completions(range: Range, mut items: Vec<CompletionItem<'_>>) -> CompletionReply<'_> {
    items.sort_by(|a, b| a.label.as_str().cmp(b.label.as_str()));
    items.dedup_by(|a, b| a.label.as_str() == b.label.as_str());
    CompletionReply::Items {
        range,
        items,
        incomplete: None,
    }
}

fn workspace_edit(uri: &str, edits: Value) -> Value {
    let mut changes = Map::new();
    changes
        .insert(uri.to_owned(), edits)
        .expect("workspace edit allocation");
    json!({"changes": changes})
}

fn document_symbols<R>(
    document: &Revision,
    cancelled: &impl Fn() -> bool,
    max_nodes: usize,
    prepare: impl FnOnce(View<'_>) -> R,
) -> R {
    let mut range = document.ranges();
    let symbols = workspace::tex_declarations(&document.text, &document.syntax)
        .take_while(|_| !cancelled())
        .filter_map(|(kind, span)| {
            let range = range(span)?;
            let name = &document.text[span.start..span.end];
            Some(((kind, name), range))
        });
    json::ranged_array(
        symbols,
        max_nodes,
        cancelled,
        |&(kind, name), range| {
            [
                ("kind", View::U32(kind.into())),
                ("name", View::String(name)),
                ("range", range),
                ("selectionRange", range),
            ]
        },
        prepare,
    )
}

fn selection_ranges(
    document: &Revision,
    positions: &[Position],
    cancelled: &impl Fn() -> bool,
) -> Option<Value> {
    const MAX_SELECTION_RANGES: usize = 64;
    let mut selections = Vec::with_capacity(positions.len());
    let nodes = &document.syntax.nodes;
    let root = document.range(nodes[document.syntax.root].span())?;
    for &position in positions {
        if cancelled() {
            return None;
        }
        let offset = document.offset(position)?;
        let mut node = document.syntax.root;
        loop {
            if cancelled() {
                return None;
            }
            let mut children = document.syntax.children(node);
            let Some(next) = children.find(|&child| nodes[child].span().end > offset) else {
                break;
            };
            if nodes[next].span().start > offset {
                break;
            }
            node = next;
        }
        let mut ranges = Vec::new();
        let mut current = Some(node);
        while let Some(index) = current
            && index != document.syntax.root
            && ranges.len() < MAX_SELECTION_RANGES
        {
            if cancelled() {
                return None;
            }
            let node = document.syntax.nodes.get(index)?;
            let range = document.range(node.span())?;
            if ranges.last() != Some(&range) {
                ranges.push(range);
            }
            current = node.parent();
        }
        // Keep the root as the final parent even when the CST is much deeper.
        // Very deep recursive JSON values can exceed the native codec's limits
        // or the stack used when dropping the response.
        if ranges.last() != Some(&root) {
            ranges.push(root);
        }
        let mut parent: Option<Value> = None;
        for range in ranges.into_iter().rev() {
            if cancelled() {
                return None;
            }
            parent = Some(match parent {
                Some(parent) => {
                    Value::object([("range".into(), range.to_json()), ("parent".into(), parent)])
                        .expect("selection range object")
                }
                None => json!({"range": range}),
            });
        }
        selections.push(parent?);
    }
    if cancelled() {
        return None;
    }
    Some(Value::Array(selections))
}

fn folding_ranges<R>(
    document: &Revision,
    cancelled: &impl Fn() -> bool,
    prepare: impl FnOnce(View<'_>) -> R,
) -> R {
    let line_at = |offset| {
        document
            .line_starts
            .partition_point(|&start| start <= offset)
            - 1
    };
    let mut folds = Vec::<(u32, u32, Option<&'static str>)>::new();
    let mut start = 0;
    for node in &document.syntax.nodes {
        if cancelled() {
            return prepare(View::Value(&Value::Null));
        }
        let kind = match node.kind() {
            NodeKind::Group
            | NodeKind::MacroBody
            | NodeKind::OptionalArgument
            | NodeKind::InlineMath
            | NodeKind::DisplayMath => None,
            NodeKind::Environment | NodeKind::Verbatim => Some("region"),
            NodeKind::Comment => Some("comment"),
            _ => continue,
        };
        let lines = &document.line_starts;
        let span = node.span();
        if span.start < lines[start] || lines.get(start + 1).is_some_and(|&next| span.start >= next)
        {
            start = line_at(span.start);
        }
        if lines.get(start + 1).is_some_and(|&next| next < span.end) {
            let last = line_at(span.end - 1);
            folds.push((start as u32, last as u32, kind));
        }
    }
    let sections = document
        .syntax
        .symbols
        .iter()
        .rev()
        .filter(|symbol| symbol.kind == SymbolKind::Section);
    let mut next_heading = Vec::new();
    for section in sections {
        if cancelled() {
            return prepare(View::Value(&Value::Null));
        }
        while next_heading
            .last()
            .is_some_and(|later: &&latech_core::SymbolOccurrence| later.level > section.level)
        {
            next_heading.pop();
        }
        let start = line_at(section.span.start);
        let end = next_heading
            .last()
            .map_or(document.line_starts.len() - 1, |later| {
                line_at(later.span.start)
            })
            .saturating_sub(1);
        if end > start {
            folds.push((start as u32, end as u32, Some("region")));
        }
        next_heading.push(section);
    }
    folds.sort_unstable();
    folds.dedup();
    if cancelled() {
        return prepare(View::Value(&Value::Null));
    }
    let mut fields = Vec::with_capacity(folds.len() * 3);
    let mut ends = Vec::with_capacity(folds.len());
    for (start, end, kind) in folds.into_iter().take_while(|_| !cancelled()) {
        fields.push(("endLine", View::U32(end)));
        if let Some(kind) = kind {
            fields.push(("kind", View::String(kind)));
        }
        fields.push(("startLine", View::U32(start)));
        ends.push(fields.len());
    }
    let mut cursor = 0;
    let mut objects = Vec::with_capacity(ends.len());
    for end in ends {
        if cancelled() {
            return prepare(View::Value(&Value::Null));
        }
        objects.push(View::Object(
            &fields[std::mem::replace(&mut cursor, end)..end],
        ));
    }
    if cancelled() {
        return prepare(View::Value(&Value::Null));
    }
    prepare(View::Array(&objects))
}

fn significant_children(tree: &SyntaxTree, node: usize) -> impl Iterator<Item = usize> {
    tree.children(node).filter(|&child| {
        !matches!(
            tree.nodes[child].kind(),
            NodeKind::Comment | NodeKind::Token(TokenKind::Whitespace)
        )
    })
}

fn package_action(
    document: &Document,
    uri: &str,
    requested: Range,
    lint: LintPolicy,
) -> Option<Value> {
    let tree = &document.syntax;
    let mut misplaced = tree
        .diagnostics
        .iter()
        .filter(|d| d.code == LintPolicy::PACKAGE_POSITION);
    let diagnostic = misplaced.next()?;
    lint.severity(diagnostic)?;
    let command = diagnostic.span;
    let line = document.position(command.start)?.line;
    if line < requested.start.line
        || line > requested.end.line
        || misplaced.next().is_some()
        || tree
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        || !matches!(
            &document.text[command.start..command.end],
            "\\usepackage" | "\\RequirePackage"
        )
    {
        return None;
    }
    let start = document.line_starts[line as usize];
    let end = *document.line_starts.get(line as usize + 1)?;

    let root: Vec<usize> = significant_children(tree, tree.root)
        .filter(|&node| !(start..end).contains(&tree.nodes[node].span().start))
        .collect();
    let (&body_id, root) = root.split_last()?;
    let body = &tree.nodes[body_id];
    if tree.environment(body) != Some("document") {
        return None;
    }

    let simple_options = |node: &Node| {
        node.kind() == NodeKind::OptionalArgument
            && document.text[node.span().start..node.span().end]
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .is_some_and(|s| {
                    s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.=, \t".contains(&b))
                })
    };
    // Only cross the class declaration. Other loads could change package order or options.
    let [class, options @ .., name] = root else {
        return None;
    };
    let class = &tree.nodes[*class];
    if class.kind() != NodeKind::Command
        || &document.text[class.span().start..class.span().end] != "\\documentclass"
        || tree.nodes[*name].kind() != NodeKind::Group
        || !options
            .iter()
            .all(|&node| simple_options(&tree.nodes[node]))
    {
        return None;
    }
    let parent = if command.start < body.span().start {
        tree.root
    } else {
        // Skip the opening command and its environment name, then cross only plain text.
        if significant_children(tree, body_id)
            .map(|node| &tree.nodes[node])
            .skip(2)
            .take_while(|n| n.span().start < command.start)
            .any(|n| n.kind() != NodeKind::Token(TokenKind::Text))
        {
            return None;
        }
        body_id
    };
    let mut declaration = significant_children(tree, parent)
        .map(|node| &tree.nodes[node])
        .skip_while(|n| n.span().start < command.start)
        .peekable();
    if declaration.next()?.span() != command {
        return None;
    }
    declaration.next_if(|node| simple_options(node));
    let argument = declaration.next()?;
    let package = document.text[argument.span().start..argument.span().end]
        .strip_prefix('{')?
        .strip_suffix('}')?;
    if argument.kind() != NodeKind::Group
        || package.is_empty()
        || !package
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        || declaration
            .next()
            .is_some_and(|n| n.kind() == NodeKind::OptionalArgument)
        || !document.text[start..command.start]
            .trim_matches([' ', '\t'])
            .is_empty()
        || !document
            .text
            .get(argument.span().end..end)?
            .trim_ascii()
            .is_empty()
    {
        return None;
    }

    let target = document.position(body.span().start)?.line;
    let insertion = document.line_starts[target as usize];
    if !document.text[insertion..body.span().start]
        .trim_matches([' ', '\t'])
        .is_empty()
    {
        return None;
    }
    let at = Position::new(target, 0);
    let edits = json!([
        {"range": Range::new(at, at), "newText": &document.text[start..end]},
        {"range": document.range(Span { start, end })?, "newText": ""}
    ]);
    Some(json!({
        "title": format!("Move {package} to the preamble"),
        "kind": "quickfix",
        "edit": workspace_edit(uri, edits)
    }))
}

fn code_actions(document: &Document, uri: &str, requested: Range, lint: LintPolicy) -> Value {
    let mut actions = Vec::new();
    if let Some(action) = package_action(document, uri, requested, lint) {
        actions.push(action);
    }
    for diagnostic in &document.syntax.diagnostics {
        if !matches!(
            diagnostic.code,
            "L0001" | "L0002" | "L0004" | "L0005" | "L0006" | "L0014"
        ) {
            continue;
        }
        let Some(range) = document.range(diagnostic.span) else {
            continue;
        };
        if range.end.line < requested.start.line || range.start.line > requested.end.line {
            continue;
        }
        let end = document.text.len();
        let Some(eof) = document.range(Span { start: end, end }) else {
            continue;
        };
        let (title, edit, text) = match diagnostic.code {
            "L0001" => (
                "Remove unmatched closing brace".to_owned(),
                range,
                String::new(),
            ),
            "L0002" => (
                "Add closing brace at end of document".to_owned(),
                eof,
                "}".to_owned(),
            ),
            "L0005" => (
                "Add closing bracket at end of document".to_owned(),
                eof,
                "]".to_owned(),
            ),
            "L0004" | "L0006" => {
                let Some((name, full)) = environment_argument(document, diagnostic.span) else {
                    continue;
                };
                if diagnostic.code == "L0004" {
                    let Some(full_range) = document.range(full) else {
                        continue;
                    };
                    (
                        format!("Remove unmatched \\end{{{name}}}"),
                        full_range,
                        String::new(),
                    )
                } else {
                    (
                        format!("Add \\end{{{name}}} at end of document"),
                        eof,
                        format!("\n\\end{{{name}}}"),
                    )
                }
            }
            "L0014" => {
                let name = document
                    .syntax
                    .nodes
                    .iter()
                    .filter_map(|node| {
                        let (name, span) = (document.syntax.environment(node)?, node.span());
                        (span.start <= diagnostic.span.start && diagnostic.span.end <= span.end)
                            .then_some((span.end - span.start, name))
                    })
                    .min_by_key(|(len, _)| *len)
                    .map(|(_, name)| name);
                let Some(name) = name else {
                    continue;
                };
                (format!("Change to \\end{{{name}}}"), range, name.to_owned())
            }
            _ => continue,
        };
        actions.push(json!({"title": title, "kind": "quickfix", "edit": workspace_edit(uri, json!([{"range": edit, "newText": text}]))}));
    }
    json!(actions)
}

fn environment_argument(document: &Document, command: Span) -> Option<(&str, Span)> {
    let rest = document.text.get(command.end..)?;
    let spaces = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
    let opening = command.end + spaces;
    let tail = document.text.get(opening..)?;
    let content = tail.strip_prefix('{')?;
    let close = content.find('}')?;
    let name = &content[..close];
    if name.is_empty() || name.contains('{') || name.contains('\n') || name.contains('\r') {
        return None;
    }
    Some((
        name,
        Span {
            start: command.start,
            end: opening + close + 2,
        },
    ))
}

fn handle_request(
    documents: &HashMap<String, Document>,
    project: &Project,
    versions: &VersionMap,
    request: Request,
    output: &Output,
) -> std::io::Result<()> {
    let Some(uri) = uri_param(&request.params) else {
        return output.respond(Response::new_err(
            request.id,
            ErrorCode::InvalidParams as i32,
            "missing textDocument.uri".into(),
        ));
    };
    let params = &request.params;
    let canonical = project.key_for(uri);
    let document = project.document_by_key(documents, &canonical);
    if let Some(position) = position_param(params) {
        if request.method == "textDocument/completion"
            && let Some(reply) = project.citation_completion(document, uri, position)
        {
            let frame = reply.view(|view| output.prepare_result(&request.id, view))?;
            return output.send_frame(frame);
        }
        if let Some(result) =
            project.citation_request(document, uri, position, &request.method, params)
        {
            return output.respond(match result {
                Ok(value) => Response::new_ok(request.id, value),
                Err(message) => {
                    Response::new_err(request.id, ErrorCode::RequestFailed as i32, message)
                }
            });
        }
    }
    let Some(document) = document else {
        return output.respond(Response::new_ok(request.id, Value::Null));
    };
    let result = match request.method.as_str() {
        "textDocument/hover" => position_param(params).map(|pos| {
            hover(document, pos, |index| {
                project.hover_definition(documents, &canonical, index)
            })
        }),
        "textDocument/completion" => {
            if let Some(pos) = position_param(params) {
                let trigger = params
                    .get("context")
                    .and_then(|context| context.get("triggerCharacter"))
                    .and_then(Value::as_str);
                let reply = project.completion(documents, &canonical, pos, trigger);
                let frame = reply.view(|view| output.prepare_result(&request.id, view))?;
                return output.send_frame(frame);
            }
            None
        }
        "textDocument/definition" => position_param(params).map(|pos| {
            documents
                .get(uri)
                .and_then(|root| source_profile::definition(versions, root, uri, pos))
                .unwrap_or_else(|| project.definition(documents, &canonical, pos))
        }),
        "textDocument/references" => {
            if let Some(pos) = position_param(params) {
                let include = params
                    .get("context")
                    .and_then(|context| context.get("includeDeclaration"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let frame = project.references(
                    documents,
                    &canonical,
                    pos,
                    include,
                    output.max_nodes(),
                    |view| output.prepare_result(&request.id, view),
                )?;
                return output.send_frame(frame);
            }
            None
        }
        "textDocument/rename" => position_param(params).and_then(|pos| {
            Some(project.rename(documents, &canonical, pos, params.get("newName")?.as_str()?))
        }),
        "textDocument/prepareRename" => {
            position_param(params).map(|pos| project.prepare_rename(documents, &canonical, pos))
        }
        "textDocument/documentLink" => Some(project.document_links(document, uri)),
        "textDocument/codeAction" => params
            .get("range")
            .and_then(Range::decode)
            .map(|range| code_actions(document, uri, range, project.lint)),
        _ => {
            return output.respond(Response::new_err(
                request.id,
                ErrorCode::MethodNotFound as i32,
                format!("method not implemented: {}", request.method),
            ));
        }
    };
    output.respond(match result {
        Some(value) => Response::new_ok(request.id, value),
        None => Response::new_err(
            request.id,
            ErrorCode::InvalidParams as i32,
            "invalid request parameters".into(),
        ),
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    // Larger frames retain the established >16 MiB snapshot rejection/recovery
    // path. Open documents, queued bodies, decoded ASTs and worker snapshots
    // have separate quotas; none of these numbers is an RSS measurement.
    let mut options = TransportOptions::default();
    options.frames.max_body_bytes = MAX_OPEN_BYTES;
    options.decode.json.max_input_bytes = MAX_OPEN_BYTES;
    options.decode.json.max_string_bytes = MAX_OPEN_BYTES;
    options.decode.json.max_allocation_bytes = 4 * MAX_OPEN_BYTES;
    options.decode.allow_null_params = true;
    let (connection, io_threads) = Connection::stdio(options)?;
    let output = Output::new(connection.outgoing.clone());
    let font = Arc::new(Font::parse(BUNDLED_FONT).map_err(std::io::Error::other)?);
    let capabilities = json!({
        "positionEncoding": "utf-16",
        "textDocumentSync": {"openClose": true, "change": 2},
        "hoverProvider": true,
        "completionProvider": {"triggerCharacters": ["\\", "{", ","]},
        "definitionProvider": true, "referencesProvider": true,
        "renameProvider": {"prepareProvider": true},
        "documentLinkProvider": {"resolveProvider": false},
        "documentSymbolProvider": true,
        "workspaceSymbolProvider": true,
        "workspace": {"workspaceFolders": {"supported": true, "changeNotifications": true}},
        "selectionRangeProvider": true,
        "foldingRangeProvider": true,
        "executeCommandProvider": {"commands": ["latech.compile"]},
        "experimental": {"sourceDiagnostics": {"maxProfiles": 1, "completionNotification": "latech/sourceDiagnosticsComplete"}},
        "semanticTokensProvider": {"legend": {"tokenTypes": ["keyword", "comment", "operator", "parameter"], "tokenModifiers": []}, "full": {"delta": true}},
        "codeActionProvider": true,
    });
    let mut documents = HashMap::new();
    let mut project = Project::default();
    let mut workspace = workspace::Worker::new(output.clone());
    let interactive = interactive::Worker::new(output.clone());
    let versions: VersionMap = Arc::new(Mutex::new(VersionState::default()));
    let compiler_queue = CompileQueue::default();
    let compiler_versions = Arc::clone(&versions);
    let compiler_output = output.clone();
    let compiler_font = Arc::clone(&font);
    let worker_queue = compiler_queue.clone();
    let compiler_thread = thread::spawn(move || {
        compiler::run(
            worker_queue,
            compiler_versions,
            compiler_output,
            compiler_font,
        );
    });
    let command_output = output.clone();
    let commands =
        commands::Worker::new(Arc::clone(&font), compiler_queue.clone(), move |response| {
            command_output.respond(response).is_ok()
        });
    // All exits pass through cleanup, including initialization, framing errors,
    // EOF and a writer failure while the peer keeps standard input open.
    let result = (|| -> Result<latech_lsp_wire::NormalExit, Box<dyn Error>> {
        let mut lifecycle = Lifecycle::default();
        loop {
            let message = match connection.incoming.recv()? {
                Some(Inbound::Message(message)) => message,
                Some(Inbound::Invalid(error)) => {
                    if let Some(response) = error.into_response() {
                        output.respond(response)?;
                    }
                    continue;
                }
                Some(Inbound::Framing(error)) => return Err(error.into()),
                Some(Inbound::Eof) | None => {
                    lifecycle.on_eof()?;
                    return Err("client disconnected without shutdown and exit".into());
                }
            };
            match lifecycle.on_message(&message) {
                LifecycleAction::Initialize => {
                    let Message::Request(request) = message else {
                        unreachable!()
                    };
                    workspace.initialize(&request.params);
                    output.respond(Response::new_ok(
                        request.id,
                        json!({"capabilities": capabilities}),
                    ))?;
                    lifecycle.initialize_response_sent()?;
                }
                LifecycleAction::Reply(response) => output.respond(response)?,
                LifecycleAction::Shutdown => {
                    let Message::Request(request) = message else {
                        unreachable!()
                    };
                    let cancelled_commands = commands.cancel_all();
                    let cancelled_searches = workspace.cancel_all();
                    let cancelled_queries = interactive.cancel_all();
                    versions.lock().expect("version state lock").latest.clear();
                    compiler_queue.close();
                    for response in cancelled_commands
                        .into_iter()
                        .chain(cancelled_searches)
                        .chain(cancelled_queries)
                    {
                        output.respond(response)?;
                    }
                    output.respond(Lifecycle::shutdown_result(request.id))?;
                    lifecycle.shutdown_response_sent()?;
                }
                LifecycleAction::Exit {
                    normal: Some(normal),
                    ..
                } => return Ok(normal),
                LifecycleAction::Exit { .. } => return Err("client exited without shutdown".into()),
                LifecycleAction::Ignore => {}
                LifecycleAction::Dispatch => match message {
                    Message::Request(request) => {
                        if request.method == "workspace/executeCommand" {
                            if let Err(response) = commands.submit(&documents, request) {
                                output.respond(response)?;
                            }
                        } else if request.method == "workspace/symbol" {
                            if let Err(response) = workspace.submit(&documents, request) {
                                output.respond(response)?;
                            }
                        } else if let Some(query) = interactive::Query::decode(&request) {
                            if let Err(response) =
                                interactive.submit(&documents, &mut project, request, query)
                            {
                                output.respond(response)?;
                            }
                        } else {
                            let local_code_action = request.method == "textDocument/codeAction"
                                && uri_param(&request.params).is_some_and(|uri| {
                                    documents.get(uri).is_some_and(|doc| !doc.is_bibliography())
                                });
                            if !local_code_action {
                                project.refresh(&documents);
                                if project.citation_request_needs_refresh(
                                    &documents,
                                    &request.method,
                                    &request.params,
                                ) {
                                    project.refresh_citations(&documents);
                                }
                            }
                            handle_request(&documents, &project, &versions, request, &output)?;
                        }
                    }
                    Message::Notification(message) => {
                        if message.method == "$/cancelRequest" {
                            if let Some(response) = commands.cancel(&message.params) {
                                output.respond(response)?;
                            }
                            if let Some(response) = interactive.cancel(&message.params) {
                                output.respond(response)?;
                            }
                            if let Some(response) = workspace.cancel(&message.params) {
                                output.respond(response)?;
                            }
                        } else if message.method == "workspace/didChangeWorkspaceFolders" {
                            workspace.change_folders(&message.params);
                        } else {
                            let may_reload_source = matches!(
                                message.method.as_str(),
                                "workspace/didChangeConfiguration"
                                    | "workspace/didChangeWatchedFiles"
                            );
                            if let Err(error) = notification(
                                &output,
                                &mut documents,
                                message,
                                &compiler_queue,
                                &versions,
                                &mut project,
                            ) {
                                eprintln!("latech-lsp: {error}");
                            }
                            if may_reload_source {
                                commands.refresh_source();
                            }
                        }
                    }
                    Message::Response(_) => {}
                },
            }
        }
    })();
    drop(commands.cancel_all());
    versions.lock().expect("version state lock").latest.clear();
    compiler_queue.close();
    if result.is_err() {
        // Stop queue-space retries before joining application workers. The IO
        // threads are detached on error because blocking peer IO is uncancellable.
        output.abort();
    }
    interactive.stop();
    workspace.stop();
    let command_result = commands.stop();
    let compiler_result = compiler_thread
        .join()
        .map_err(|_| std::io::Error::other("compiler worker panicked"));
    drop(output);
    drop(connection);
    let transport_result = match result {
        Ok(normal) => io_threads.join_after_exit(normal).map_err(Into::into),
        Err(error) => {
            io_threads.detach();
            Err(error)
        }
    };
    command_result?;
    compiler_result?;
    transport_result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(start: (u32, u32), end: (u32, u32), text: &str) -> TextDocumentContentChangeEvent {
        TextDocumentContentChangeEvent {
            range: Some(Range::new(
                Position::new(start.0, start.1),
                Position::new(end.0, end.1),
            )),
            range_length: None,
            text: text.into(),
        }
    }

    #[test]
    fn response_ranges_match_independent_lookups_across_unicode_and_line_breaks() {
        let doc = Document::new("😀abβ\r\nα😀xyz\ra\n😄".into(), 1);
        let mut range = doc.ranges();
        let offsets = 0..=doc.text.len() + 1;
        for start in offsets.clone().chain(offsets.clone().rev()) {
            for end in offsets.clone().skip(start) {
                let span = Span { start, end };
                assert_eq!(range(span), doc.range(span), "{span:?}");
            }
        }
    }

    #[test]
    fn repeated_symbol_responses_observe_utf16_offsets_and_cancellation() {
        let doc = Document::new("😀\\label{a} β😀\\label{b}\r\n😀\\label{c}".into(), 1);
        let body = |cancelled| {
            document_symbols(
                &doc,
                &|| cancelled,
                latech_json::OutputLimit::default().max_nodes,
                |view| view.serialize(Default::default()).unwrap(),
            )
        };
        let first = body(false);
        assert_eq!(body(true), b"[]");
        assert_eq!(body(false), first);
        let symbols = latech_json::parse(&first, Default::default()).unwrap();
        let expected = [("a", 0, 9), ("b", 0, 22), ("c", 1, 9)];
        assert_eq!(symbols.as_array().unwrap().len(), expected.len());
        for (i, (name, line, column)) in expected.into_iter().enumerate() {
            let item = symbols.get_index(i).unwrap();
            let range = Range::new(Position::new(line, column), Position::new(line, column + 1));
            assert_eq!(item.get("name").unwrap().as_str(), Some(name));
            assert_eq!(item.get("range"), Some(&range.to_json()));
            assert_eq!(item.get("selectionRange"), item.get("range"));
        }
    }

    #[test]
    fn preemptive_cancellation_stops_symbol_fold_and_selection_builders() {
        let source = format!(
            "{}\n{}",
            "\\label{a}\\section{s}\n".repeat(80),
            "\\begin{quote}\n".repeat(80)
        );
        let doc = Document::new(source, 1);
        let max_nodes = latech_json::OutputLimit::default().max_nodes;
        let encode = |view: View<'_>| view.serialize(Default::default()).unwrap();
        let cancelled_after = |limit: usize| {
            let calls = std::cell::Cell::new(0usize);
            move || {
                let next = calls.get() + 1;
                calls.set(next);
                next > limit
            }
        };
        let symbols = document_symbols(&doc, &|| false, max_nodes, encode);
        assert!(!symbols.is_empty() && symbols != b"[]");
        for limit in [0, 1, 2, 8] {
            assert_eq!(
                document_symbols(&doc, &cancelled_after(limit), max_nodes, encode),
                b"[]"
            );
        }
        let folds = folding_ranges(&doc, &|| false, encode);
        assert!(!folds.is_empty() && folds != b"null");
        for limit in [0, 1, 2, 8] {
            assert_eq!(
                folding_ranges(&doc, &cancelled_after(limit), encode),
                b"null"
            );
        }
        let positions = (0..40)
            .map(|line| Position::new(line % 80, 1))
            .collect::<Vec<_>>();
        let selections = selection_ranges(&doc, &positions, &|| false).unwrap();
        assert!(selections.as_array().is_some_and(|items| items.len() == 40));
        for limit in [0, 1, 2, 8] {
            assert_eq!(
                selection_ranges(&doc, &positions, &cancelled_after(limit)),
                None
            );
        }
    }

    #[test]
    fn descending_edits_match_individual_notifications() {
        let source = "α😀 beta\r\n0123456789\rfirst😀\nlast";
        let mut batch = Document::new(source.into(), 1);
        let mut single = Document::new(source.into(), 1);
        let mut changes = [
            edit((3, 0), (3, 4), "😀\r\nnext"),
            edit((2, 5), (2, 7), "λ"),
            edit((2, 0), (2, 0), "\n"),
            edit((1, 3), (1, 7), ""),
            edit((0, 3), (1, 1), "\n"),
            edit((0, 0), (0, 1), "β"),
        ];
        changes[1].range_length = Some(2);
        for (i, change) in changes.iter().enumerate() {
            assert!(apply_changes(
                &mut single,
                i as i32 + 2,
                std::slice::from_ref(change),
                128
            ));
        }
        assert!(apply_changes(&mut batch, 2, &changes, 128));
        assert_eq!(&*batch.text, "β😀\n12789\r\nfirstλ\n😀\r\nnext");
        assert_eq!(batch.text, single.text);
        assert_eq!(
            batch.offset(Position::new(3, 2)),
            Some(batch.text.find("😀\r").unwrap() + 4)
        );
    }

    #[test]
    fn descending_edits_enforce_each_intermediate_limit_and_utf16_range() {
        let mut document = Document::new("😀abcd".into(), 1);
        let insert = edit((0, 6), (0, 6), "!");
        let mut remove = edit((0, 0), (0, 2), "");
        remove.range_length = Some(2);
        for (last, limit) in [
            (remove.clone(), 8),
            (edit((0, 1), (0, 2), ""), 9),
            (
                TextDocumentContentChangeEvent {
                    range_length: Some(1),
                    ..remove.clone()
                },
                9,
            ),
        ] {
            assert!(!apply_changes(
                &mut document,
                2,
                &[insert.clone(), last],
                limit
            ));
            assert_eq!(document.version, 1);
            assert_eq!(&*document.text, "😀abcd");
        }
        assert!(apply_changes(&mut document, 2, &[insert, remove], 9));
        assert_eq!(&*document.text, "abcd!");
    }

    #[test]
    fn line_endings_and_utf16_positions_across_block_boundaries() {
        for padding in 0..48 {
            let prefix = "x".repeat(padding);
            let text = format!("{prefix}\r\n😀a\rβ\n\r\n\r");
            let doc = Document::new(text, 1);
            for (line, start) in [
                0,
                padding + 2,
                padding + 8,
                padding + 11,
                padding + 13,
                padding + 14,
            ]
            .into_iter()
            .enumerate()
            {
                let position = Position::new(line as u32, 0);
                assert_eq!(doc.offset(position), Some(start));
                assert_eq!(doc.position(start), Some(position));
            }
            assert_eq!(doc.offset(Position::new(1, 1)), None);
            assert_eq!(doc.offset(Position::new(1, 2)), Some(padding + 6));
            assert_eq!(doc.offset(Position::new(0, padding as u32 + 1)), None);
        }
    }

    #[test]
    fn line_edits_account_for_newly_joined_crlf() {
        let mut doc = Document::new("x\ra\ny\r\nz".into(), 1);
        let edits = [edit((1, 0), (1, 1), ""), edit((2, 0), (2, 1), "😀")];
        assert!(apply_changes(&mut doc, 2, &edits, 16));
        assert_eq!(&*doc.text, "x\r\ny\r\n😀");
        let edits = [
            edit((0, 0), (0, 1), "😀"),
            edit((1, 0), (1, 0), "\t"),
            edit((2, 0), (2, 2), "z"),
        ];
        assert!(apply_changes(&mut doc, 3, &edits, 16));
        assert_eq!(&*doc.text, "😀\r\n\ty\r\nz");
    }

    #[test]
    fn ordered_edits_resolve_utf16_against_the_current_text() {
        let mut document = Document::new("one\r😀a\r\nlast".into(), 1);
        let changes = [
            edit((2, 0), (2, 4), "two\nthree"),
            edit((1, 2), (1, 3), "β"),
            edit((1, 0), (1, 0), "\n"),
            edit((1, 2), (1, 3), "γ"),
            edit((0, 3), (2, 1), "!"),
            edit((1, 5), (1, 5), "?"),
        ];
        assert!(apply_changes(&mut document, 2, &changes, 128));
        assert_eq!(&*document.text, "one!wo\nthree?");
    }

    #[test]
    fn edited_line_indexes_match_a_fresh_scan() {
        let pieces = [
            "", "a", "\r", "\n", "\r\n", "😀", "β\n", "x\r", "\n\r", "text",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        let mut document = Document::new("one\r\ntwo\r😀\n".into(), 1);
        for version in 2..4000 {
            let mut text = document.text.to_string();
            let mut changes = Vec::new();
            for _ in 0..next(4) {
                let insert = (0..next(4)).map(|_| pieces[next(pieces.len())]);
                let insert: String = insert.collect();
                let (lines, _) = line_starts(&text);
                let mut position = || {
                    let offset = text.floor_char_boundary(next(text.len() + 1));
                    let found = source_range(
                        &text,
                        &lines,
                        Span {
                            start: offset,
                            end: offset,
                        },
                    );
                    let found = found.unwrap().start;
                    // A column after CR in CRLF is past the end of its line.
                    utf16_offset(&text, found, (Position::default(), 0)).map(|at| (at, found))
                };
                let (Some(a), Some(b)) = (position(), position()) else {
                    continue;
                };
                let (start, end) = (a.min(b), a.max(b));
                if next(12) == 0 || text.len() > 200 {
                    text = insert.clone();
                    changes.push(TextDocumentContentChangeEvent {
                        range: None,
                        range_length: None,
                        text: insert,
                    });
                } else {
                    text.replace_range(start.0..end.0, &insert);
                    changes.push(TextDocumentContentChangeEvent {
                        range: Some(Range::new(start.1, end.1)),
                        range_length: None,
                        text: insert,
                    });
                }
            }
            assert!(apply_changes(&mut document, version, &changes, 1 << 20));
            assert_eq!(*document.text, text);
            let indexes = (document.line_starts.clone(), document.ascii_lines.clone());
            assert_eq!(indexes, line_starts(&text), "{text:?} after {changes:?}");
        }
    }

    #[test]
    fn full_replacements_reset_offsets_and_invalid_batches_are_atomic() {
        let mut document = Document::new("one!wo\nthree?".into(), 2);
        let replacement = TextDocumentContentChangeEvent {
            range: None,
            range_length: None,
            text: "😀\nnew".into(),
        };
        let invalid = [replacement.clone(), edit((0, 1), (0, 1), "x")];
        assert!(!apply_changes(&mut document, 3, &invalid, 128));
        assert_eq!(document.version, 2);
        assert_eq!(&*document.text, "one!wo\nthree?");
        let valid = [
            replacement,
            edit((0, 2), (1, 1), "s"),
            edit((0, 4), (0, 5), "w!"),
            edit((0, 2), (0, 3), "S"),
        ];
        assert!(apply_changes(&mut document, 3, &valid, 128));
        assert_eq!(&*document.text, "😀Sew!");
    }
}
