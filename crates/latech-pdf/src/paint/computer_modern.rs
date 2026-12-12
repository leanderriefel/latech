//! Text for Computer Modern math glyphs missing from the Adobe Glyph List.
//! Match the embedded program, never the filename, TeX control or slot.
//! The math list already assigns one text owner to a multipart delimiter.

pub(super) fn lookup(font: &str, name: &str) -> Option<String> {
    let scalar = match font {
        "CMEX7" | "CMEX8" | "CMEX9" | "CMEX10" => extension(name)?,
        "CMSY5" | "CMSY6" | "CMSY7" | "CMSY8" | "CMSY9" | "CMSY10" | "CMBSY5" | "CMBSY6"
        | "CMBSY7" | "CMBSY8" | "CMBSY9" | "CMBSY10" => symbol(name)?,
        "CMMI5" | "CMMI6" | "CMMI7" | "CMMI8" | "CMMI9" | "CMMI10" | "CMMI12" | "CMMIB5"
        | "CMMIB6" | "CMMIB7" | "CMMIB8" | "CMMIB9" | "CMMIB10" => italic(name)?,
        _ => return None,
    };
    Some(scalar.to_string())
}

fn extension(name: &str) -> Option<char> {
    if let Some(base) = name
        .strip_suffix("text")
        .or_else(|| name.strip_suffix("display"))
    {
        return Some(match base {
            "summation" => '∑',
            "product" => '∏',
            "coproduct" => '∐',
            "integral" => '∫',
            "contintegral" => '∮',
            "logicaland" => '⋀',
            "logicalor" => '⋁',
            "intersection" => '⋂',
            "union" => '⋃',
            "unionmulti" => '⨄',
            "unionsq" => '⨆',
            "circledot" => '⨀',
            "circleplus" => '⨁',
            "circlemultiply" => '⨂',
            _ => return None,
        });
    }
    for size in ["big", "Big", "bigg", "Bigg"] {
        if let Some(base) = name.strip_suffix(size) {
            return Some(match base {
                "parenleft" => '(',
                "parenright" => ')',
                "bracketleft" => '[',
                "bracketright" => ']',
                "braceleft" => '{',
                "braceright" => '}',
                "angbracketleft" => '⟨',
                "angbracketright" => '⟩',
                "floorleft" => '⌊',
                "floorright" => '⌋',
                "ceilingleft" => '⌈',
                "ceilingright" => '⌉',
                "slash" => '/',
                "backslash" => '\\',
                "radical" => '√',
                _ => return None,
            });
        }
    }
    Some(match name {
        "hatwide" | "hatwider" | "hatwidest" => '\u{0302}',
        "tildewide" | "tildewider" | "tildewidest" => '\u{0303}',
        "vextendsingle" => '|',
        "vextenddouble" => '‖',
        "radicalbt" => '⎷',
        "radicaltp" => '⌜',
        "radicalvertex" => '\u{20D3}',
        "arrowvertexdbl" => '\u{20E6}',
        "arrowtp" => '↑',
        "arrowbt" => '↓',
        "arrowdbltp" => '⇑',
        "arrowdblbt" => '⇓',
        "bracehtipdownleft" | "bracehtipdownright" => '⏟',
        "bracehtipupleft" | "bracehtipupright" => '⏞',
        _ => return None,
    })
}

fn italic(name: &str) -> Option<char> {
    Some(match name {
        "epsilon1" => 'ϵ',
        "pi1" => 'ϖ',
        "rho1" => 'ϱ',
        "arrowlefttophalf" => '↼',
        "arrowleftbothalf" => '↽',
        "arrowrighttophalf" => '⇀',
        "arrowrightbothalf" => '⇁',
        "arrowhookleft" => '↪',
        "arrowhookright" => '↩',
        "triangleright" => '▷',
        "triangleleft" => '◁',
        "star" => '⋆',
        "flat" => '♭',
        "natural" => '♮',
        "sharp" => '♯',
        "slurbelow" => '⌣',
        "slurabove" => '⌢',
        "lscript" => 'ℓ',
        "vector" => '\u{20D7}',
        "tie" => '⁀',
        _ => return None,
    })
}

fn symbol(name: &str) -> Option<char> {
    Some(match name {
        "diamondmath" => '⋄',
        "circleminus" => '⊖',
        "circledivide" => '⊘',
        "circledot" => '⊙',
        "circlecopyrt" => '\u{20DD}',
        "equivasymptotic" => '≍',
        "precedesequal" => '⪯',
        "followsequal" => '⪰',
        "lessmuch" => '≪',
        "greatermuch" => '≫',
        "follows" => '≻',
        "arrownortheast" => '↗',
        "arrowsoutheast" => '↘',
        "arrownorthwest" => '↖',
        "arrowsouthwest" => '↙',
        "similarequal" => '≃',
        "prime" => '′',
        "owner" => '∋',
        "triangle" => '△',
        "triangleinv" => '▽',
        "negationslash" => '\u{0338}',
        "mapsto" => '↦',
        "Rfractur" => 'ℜ',
        "Ifractur" => 'ℑ',
        "latticetop" => '⊤',
        "unionmulti" => '⊎',
        "turnstileleft" => '⊢',
        "turnstileright" => '⊣',
        "floorleft" => '⌊',
        "floorright" => '⌋',
        "ceilingleft" => '⌈',
        "ceilingright" => '⌉',
        "angbracketleft" => '⟨',
        "angbracketright" => '⟩',
        "bardbl" => '∥',
        "arrowbothv" => '↕',
        "arrowdblbothv" => '⇕',
        "wreathproduct" => '≀',
        "coproduct" => '⨿',
        "unionsq" => '⊔',
        "intersectionsq" => '⊓',
        "subsetsqequal" => '⊑',
        "supersetsqequal" => '⊒',
        _ => return None,
    })
}
