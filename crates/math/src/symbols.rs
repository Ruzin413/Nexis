//! Names of signs, as typed after a backslash. The names of LaTeX and those
//! of Office are both there.

/// Names and signs; of several names for one sign the first is written out.
#[rustfmt::skip]
const SYMBOLS: &[(&str, char)] = &[
    ("alpha", 'α'), ("beta", 'β'), ("gamma", 'γ'), ("delta", 'δ'), ("varepsilon", 'ε'), ("epsilon", 'ϵ'),
    ("zeta", 'ζ'), ("eta", 'η'), ("theta", 'θ'), ("vartheta", 'ϑ'), ("iota", 'ι'), ("kappa", 'κ'),
    ("varkappa", 'ϰ'), ("lambda", 'λ'), ("mu", 'μ'), ("nu", 'ν'), ("xi", 'ξ'), ("omicron", 'ο'), ("pi", 'π'),
    ("varpi", 'ϖ'), ("rho", 'ρ'), ("varrho", 'ϱ'), ("sigma", 'σ'), ("varsigma", 'ς'), ("tau", 'τ'),
    ("upsilon", 'υ'), ("varphi", 'φ'), ("phi", 'ϕ'), ("chi", 'χ'), ("psi", 'ψ'), ("omega", 'ω'),
    ("Alpha", 'Α'), ("Beta", 'Β'), ("Gamma", 'Γ'), ("Delta", 'Δ'), ("Epsilon", 'Ε'), ("Zeta", 'Ζ'), ("Eta", 'Η'),
    ("Theta", 'Θ'), ("Iota", 'Ι'), ("Kappa", 'Κ'), ("Lambda", 'Λ'), ("Mu", 'Μ'), ("Nu", 'Ν'), ("Xi", 'Ξ'),
    ("Omicron", 'Ο'), ("Pi", 'Π'), ("Rho", 'Ρ'), ("Sigma", 'Σ'), ("Tau", 'Τ'), ("Upsilon", 'Υ'), ("Phi", 'Φ'),
    ("Chi", 'Χ'), ("Psi", 'Ψ'), ("Omega", 'Ω'),
    // Sums and the like.
    ("sum", '∑'), ("prod", '∏'), ("coprod", '∐'), ("amalg", '∐'), ("int", '∫'), ("iint", '∬'), ("iiint", '∭'),
    ("iiiint", '⨌'), ("oint", '∮'), ("oiint", '∯'), ("oiiint", '∰'), ("bigcup", '⋃'), ("bigcap", '⋂'),
    ("bigvee", '⋁'), ("bigwedge", '⋀'), ("bigoplus", '⨁'), ("bigotimes", '⨂'), ("bigodot", '⨀'),
    ("biguplus", '⨄'), ("bigsqcup", '⨆'),
    // Operators.
    ("pm", '±'), ("mp", '∓'), ("times", '×'), ("div", '÷'), ("cdot", '⋅'), ("ast", '∗'), ("star", '⋆'),
    ("circ", '∘'), ("bullet", '∙'), ("cup", '∪'), ("cap", '∩'), ("uplus", '⊎'), ("sqcap", '⊓'), ("sqcup", '⊔'),
    ("vee", '∨'), ("lor", '∨'), ("wedge", '∧'), ("land", '∧'), ("setminus", '∖'), ("wr", '≀'), ("oplus", '⊕'),
    ("ominus", '⊖'), ("otimes", '⊗'), ("oslash", '⊘'), ("odot", '⊙'), ("dagger", '†'), ("ddagger", '‡'),
    ("diamond", '⋄'), ("triangleleft", '◁'), ("triangleright", '▷'), ("ltimes", '⋉'), ("rtimes", '⋊'),
    ("bowtie", '⋈'),
    // Relations.
    ("le", '≤'), ("leq", '≤'), ("ge", '≥'), ("geq", '≥'), ("ne", '≠'), ("neq", '≠'), ("ll", '≪'), ("gg", '≫'),
    ("approx", '≈'), ("sim", '∼'), ("simeq", '≃'), ("cong", '≅'), ("equiv", '≡'), ("propto", '∝'),
    ("asymp", '≍'), ("doteq", '≐'), ("prec", '≺'), ("succ", '≻'), ("preceq", '≼'), ("succeq", '≽'),
    ("subset", '⊂'), ("supset", '⊃'), ("subseteq", '⊆'), ("supseteq", '⊇'), ("nsubseteq", '⊈'),
    ("nsupseteq", '⊉'), ("subsetneq", '⊊'), ("supsetneq", '⊋'), ("sqsubseteq", '⊑'), ("sqsupseteq", '⊒'),
    ("in", '∈'), ("notin", '∉'), ("ni", '∋'), ("contain", '∋'), ("mid", '∣'), ("nmid", '∤'),
    ("parallel", '∥'), ("perp", '⊥'), ("bot", '⊥'), ("top", '⊤'), ("vdash", '⊢'), ("dashv", '⊣'),
    ("models", '⊨'), ("therefore", '∴'), ("because", '∵'), ("ratio", '∶'), ("defeq", '≝'),
    // Arrows.
    ("to", '→'), ("rightarrow", '→'), ("leftarrow", '←'), ("gets", '←'), ("uparrow", '↑'), ("downarrow", '↓'),
    ("leftrightarrow", '↔'), ("updownarrow", '↕'), ("Rightarrow", '⇒'), ("Leftarrow", '⇐'), ("Uparrow", '⇑'),
    ("Downarrow", '⇓'), ("Leftrightarrow", '⇔'), ("iff", '⟺'), ("Longleftrightarrow", '⟺'),
    ("implies", '⟹'), ("Longrightarrow", '⟹'), ("Longleftarrow", '⟸'), ("longrightarrow", '⟶'),
    ("longleftarrow", '⟵'), ("longleftrightarrow", '⟷'), ("mapsto", '↦'), ("nearrow", '↗'), ("searrow", '↘'),
    ("swarrow", '↙'), ("nwarrow", '↖'), ("hookrightarrow", '↪'), ("hookleftarrow", '↩'),
    ("rightharpoonup", '⇀'), ("rightharpoondown", '⇁'), ("leftharpoonup", '↼'), ("leftharpoondown", '↽'),
    ("rightleftharpoons", '⇌'),
    // Others.
    ("infty", '∞'), ("partial", '∂'), ("nabla", '∇'), ("forall", '∀'), ("exists", '∃'), ("nexists", '∄'),
    ("neg", '¬'), ("lnot", '¬'), ("emptyset", '∅'), ("varnothing", '∅'), ("angle", '∠'),
    ("measuredangle", '∡'), ("triangle", '△'), ("square", '□'), ("blacksquare", '∎'), ("qed", '∎'),
    ("degree", '°'), ("prime", '′'), ("pprime", '″'), ("ppprime", '‴'), ("aleph", 'ℵ'), ("beth", 'ℶ'),
    ("hbar", 'ℏ'), ("ell", 'ℓ'), ("wp", '℘'), ("Re", 'ℜ'), ("Im", 'ℑ'), ("imath", 'ı'), ("jmath", 'ȷ'),
    ("ldots", '…'), ("dots", '…'), ("cdots", '⋯'), ("vdots", '⋮'), ("ddots", '⋱'), ("rddots", '⋰'),
    ("degc", '℃'), ("degf", '℉'), ("clubsuit", '♣'), ("diamondsuit", '♢'), ("heartsuit", '♡'),
    ("spadesuit", '♠'), ("flat", '♭'), ("natural", '♮'), ("sharp", '♯'), ("surd", '√'),
    // Brackets.
    ("langle", '⟨'), ("bra", '⟨'), ("rangle", '⟩'), ("ket", '⟩'), ("lfloor", '⌊'), ("rfloor", '⌋'),
    ("lceil", '⌈'), ("rceil", '⌉'), ("lbrace", '{'), ("rbrace", '}'), ("lbrack", '['), ("rbrack", ']'),
    ("vert", '|'), ("Vert", '‖'), ("norm", '‖'),
];

/// Names that stand for a sign which builds something when typed.
#[rustfmt::skip]
const BUILDERS: &[(&str, char)] = &[
    ("sqrt", '√'), ("cbrt", '∛'), ("qdrt", '∜'), ("matrix", '■'), ("pmatrix", '⒨'), ("bmatrix", 'ⓢ'),
    ("vmatrix", '⒱'), ("Vmatrix", '⒩'), ("Bmatrix", 'Ⓢ'), ("cases", 'Ⓒ'), ("eqarray", '█'), ("of", '▒'),
    ("naryand", '▒'), ("over", '/'), ("atop", '¦'), ("choose", '⒞'), ("sdiv", '⁄'), ("sdivide", '⁄'),
    ("ldiv", '∕'), ("ldivide", '∕'), ("above", '┴'), ("below", '┬'), ("overbar", '¯'), ("underbar", '▁'),
    ("overbrace", '⏞'), ("underbrace", '⏟'), ("overparen", '⏜'), ("underparen", '⏝'), ("overbracket", '⎴'),
    ("underbracket", '⎵'), ("rect", '▭'), ("phantom", '⟡'), ("funcapply", '\u{2061}'), ("open", '├'),
    ("left", '├'), ("close", '┤'), ("right", '┤'), ("begin", '〖'), ("end", '〗'),
    ("hat", '\u{302}'), ("check", '\u{30C}'), ("tilde", '\u{303}'), ("acute", '\u{301}'), ("grave", '\u{300}'),
    ("dot", '\u{307}'), ("ddot", '\u{308}'), ("dddot", '\u{20DB}'), ("breve", '\u{306}'), ("bar", '\u{305}'),
    ("Bar", '\u{33F}'), ("vec", '\u{20D7}'), ("hvec", '\u{20D1}'), ("lvec", '\u{20D6}'), ("tvec", '\u{20E1}'),
    ("quad", '\u{2003}'), ("thinsp", '\u{2009}'), ("medsp", '\u{205F}'), ("thicksp", '\u{2005}'),
    ("ensp", '\u{2002}'), ("emsp", '\u{2003}'), ("nbsp", '\u{A0}'), ("zwsp", '\u{200B}'),
];

/// Functions whose name stands upright.
#[rustfmt::skip]
const FUNCTIONS: &[&str] = &[
    "arccos", "arcsin", "arctan", "arccot", "arcsec", "arccsc", "arg", "cos", "cosh", "cot", "coth", "csc", "csch",
    "deg", "det", "dim", "exp", "gcd", "hom", "inf", "ker", "lg", "lim", "liminf", "limsup", "ln", "log", "max",
    "min", "mod", "Pr", "sec", "sech", "sin", "sinh", "sup", "tan", "tanh",
];

/// Signs made of several keys.
#[rustfmt::skip]
const KEYS: &[(&str, char)] = &[
    ("<->", '↔'), ("<=>", '⇔'), ("...", '…'), ("->", '→'), ("<-", '←'), ("=>", '⇒'), ("<=", '≤'), (">=", '≥'),
    ("!=", '≠'), ("/=", '≠'), ("+-", '±'), ("-+", '∓'), ("~=", '≅'), ("~~", '≈'), ("<<", '≪'), (">>", '≫'),
    (":=", '≔'),
];

/// The sign of this name.
pub fn symbol(name: &str) -> Option<char> {
    SYMBOLS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

/// The sign of this name in the linear form, also those that build.
pub fn linear_symbol(name: &str) -> Option<char> {
    let found = BUILDERS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    // Office types these two the other way round.
    match name {
        "phi" => Some('ϕ'),
        "bullet" => Some('∙'),
        _ => found.or_else(|| symbol(name)),
    }
}

/// The name of a sign, without the backslash.
pub fn name_of(c: char) -> Option<&'static str> {
    SYMBOLS.iter().find(|(_, s)| *s == c).map(|(n, _)| *n)
}

/// All signs that have a name, by name, for a list to choose from.
pub fn symbols() -> impl Iterator<Item = (&'static str, char)> {
    SYMBOLS.iter().copied()
}

pub fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}

/// Functions with what they run over below them, not at their foot.
pub fn has_limits(name: &str) -> bool {
    matches!(
        name,
        "det" | "gcd" | "inf" | "lim" | "liminf" | "limsup" | "max" | "min" | "Pr" | "sup"
    )
}

/// The sign that the first keys of `text` make, and how many bytes they are.
pub fn keys(text: &str) -> Option<(char, usize)> {
    let found = KEYS.iter().find(|(k, _)| text.starts_with(k))?;
    Some((found.1, found.0.len()))
}

/// Signs of sums, products, integrals.
pub fn is_nary(c: char) -> bool {
    matches!(c, '∑' | '∏' | '∐' | '⋀'..='⋃' | '⨀'..='⨆' | '⨉') || crate::omml::is_integral(c)
}

/// The bracket that belongs to an opening one.
pub fn closing(open: char) -> Option<char> {
    Some(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '⟨' => '⟩',
        '⌊' => '⌋',
        '⌈' => '⌉',
        '〖' => '〗',
        '⟦' => '⟧',
        '⎰' => '⎱',
        _ => return None,
    })
}

pub fn is_closing(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '⟩' | '⌋' | '⌉' | '〗' | '⟧' | '⎱')
}

/// Combining signs that stand over a letter.
pub fn is_accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{315}' | '\u{33F}' | '\u{20D0}'..='\u{20DC}' | '\u{20E1}')
}

/// Signs between two parts of an equation: they end what is above a line.
pub fn is_operator(c: char) -> bool {
    matches!(
        c,
        '+' | '−'
            | '-'
            | '='
            | '<'
            | '>'
            | '±'
            | '∓'
            | '×'
            | '÷'
            | '⋅'
            | '∗'
            | '*'
            | ','
            | ';'
            | ':'
            | '!'
            | '|'
            | '‖'
            | '¬'
    ) || matches!(c, '←'..='⇿' | '⟰'..='⟿' | '∈'..='∍' | '∣'..='∪' | '∴'..='⊿' | '⋄'..='⋭' | '⊎'..='⊗')
        && !matches!(c, '∅' | '∇' | '∆')
}
