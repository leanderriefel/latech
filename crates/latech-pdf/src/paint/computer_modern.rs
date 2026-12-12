//! Text for Computer Modern, CM-Super and Latin Modern glyphs missing from the Adobe Glyph List.
//! Match the embedded program, never the filename, TeX control or slot.
//! The math list already assigns one text owner to a multipart delimiter.

pub(super) fn lookup(font: &str, name: &str) -> Option<String> {
    let scalar = match font {
        "CMEX7" | "CMEX8" | "CMEX9" | "CMEX10" | "LMMathExtension10-Regular" => extension(name)?,
        "CMSY5"
        | "CMSY6"
        | "CMSY7"
        | "CMSY8"
        | "CMSY9"
        | "CMSY10"
        | "CMBSY5"
        | "CMBSY6"
        | "CMBSY7"
        | "CMBSY8"
        | "CMBSY9"
        | "CMBSY10"
        | "LMMathSymbols5-Regular"
        | "LMMathSymbols6-Regular"
        | "LMMathSymbols7-Regular"
        | "LMMathSymbols8-Regular"
        | "LMMathSymbols9-Regular"
        | "LMMathSymbols10-Regular"
        | "LMMathSymbols5-Bold"
        | "LMMathSymbols7-Bold"
        | "LMMathSymbols10-Bold" => symbol(name)?,
        "CMMI5"
        | "CMMI6"
        | "CMMI7"
        | "CMMI8"
        | "CMMI9"
        | "CMMI10"
        | "CMMI12"
        | "CMMIB5"
        | "CMMIB6"
        | "CMMIB7"
        | "CMMIB8"
        | "CMMIB9"
        | "CMMIB10"
        | "LMMathItalic5-Regular"
        | "LMMathItalic6-Regular"
        | "LMMathItalic7-Regular"
        | "LMMathItalic8-Regular"
        | "LMMathItalic9-Regular"
        | "LMMathItalic10-Regular"
        | "LMMathItalic12-Regular"
        | "LMMathItalic5-Bold"
        | "LMMathItalic7-Bold"
        | "LMMathItalic10-Bold" => italic(name)?,
        // TeX4ht's tcrm.htf distinguishes the TS1 spacing tie from the combining accent.
        "SFRM0500" | "SFRM0600" | "SFRM0700" | "SFRM0800" | "SFRM0900" | "SFRM1000"
        | "SFRM1095" | "SFRM1200" | "SFRM1440" | "SFRM1728" | "SFRM2074" | "SFRM2488"
        | "SFRM2986" | "SFRM3583" => match name {
            "tieaccentlowercase" | "tieaccentlowercase.new" => '⁀',
            "tieaccentcapital" | "tieaccentcapital.new" => '\u{0361}',
            _ => return None,
        },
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
