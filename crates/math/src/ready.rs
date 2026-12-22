//! What the galleries offer: whole equations, and structures to fill in.

use crate::linear::from_linear;
use crate::tree::Row;

/// Something ready to be put in. In a structure the parts to fill in are
/// empty rows, which the layout shows as boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready {
    pub label: &'static str,
    /// In the linear form.
    pub linear: &'static str,
}

impl Ready {
    pub fn row(&self) -> Row {
        from_linear(self.linear)
    }
}

/// One button of the tab for equations, with what its menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub label: &'static str,
    /// What the button shows.
    pub sample: &'static str,
    pub items: &'static [Ready],
}

const fn ready(label: &'static str, linear: &'static str) -> Ready {
    Ready { label, linear }
}

/// Well-known equations.
pub const EQUATIONS: &[Ready] = &[
    ready("Area of a circle", "A=πr^2"),
    ready(
        "Binomial theorem",
        "(x+a)^n=∑_(k=0)^n▒〖(n¦k) x^k a^(n-k)〗",
    ),
    ready("Expansion of a power", "(1+x)^n=1+nx/1!+(n(n-1) x^2)/2!+⋯"),
    ready(
        "Fourier series",
        "f(x)=a_0+∑_(n=1)^∞▒(a_n cos⁡〖nπx/L〗+b_n sin⁡〖nπx/L〗)",
    ),
    ready("Pythagorean theorem", "a^2+b^2=c^2"),
    ready("Quadratic formula", "x=(-b±√(b^2-4ac))/2a"),
    ready("Taylor series", "e^x=1+x/1!+x^2/2!+x^3/3!+⋯,  -∞<x<∞"),
    ready(
        "Sum of two sines",
        "sin⁡α±sin⁡β=2 sin⁡〖1/2 (α±β)〗 cos⁡〖1/2 (α∓β)〗",
    ),
    ready(
        "Sum of two cosines",
        "cos⁡α+cos⁡β=2 cos⁡〖1/2 (α+β)〗 cos⁡〖1/2 (α-β)〗",
    ),
    ready(
        "Definition of the derivative",
        "f′(x)=lim┬(h→0)⁡〖(f(x+h)-f(x))/h〗",
    ),
    ready("Euler's identity", "e^(iπ)+1=0"),
    ready("Normal distribution", "f(x)=1/(σ√2π) e^(-(x-μ)^2/(2σ^2))"),
    ready("Standard deviation", "σ=√(1/N ∑_(i=1)^N▒(x_i-μ)^2)"),
    ready("Compound interest", "A=P(1+r/n)^nt"),
];

/// The structures, in the order of the ribbon.
pub const STRUCTURES: &[Group] = &[
    Group {
        label: "Fraction",
        sample: "x/y",
        items: &[
            ready("Fraction", "()/()"),
            ready("Slanted fraction", "()⁄()"),
            ready("Fraction on one line", "()∕()"),
            ready("One above the other", "()¦()"),
            ready("Derivative", "dy/dx"),
            ready("Difference", "Δy/Δx"),
            ready("Partial derivative", "∂y/∂x"),
            ready("Half of pi", "π/2"),
        ],
    },
    Group {
        label: "Script",
        sample: "e^x",
        items: &[
            ready("Superscript", "〖〗^()"),
            ready("Subscript", "〖〗_()"),
            ready("Subscript and superscript", "〖〗_()^()"),
            ready("Scripts on the left", "_()^() 〖〗"),
            ready("Square", "x^2"),
            ready("Letter with a number", "x_1"),
            ready("Exponential function", "e^(-iωt)"),
        ],
    },
    Group {
        label: "Root",
        sample: "√(n&x)",
        items: &[
            ready("Square root", "√()"),
            ready("Root with degree", "√(&)"),
            ready("Cube root", "√(3&)"),
            ready("Length", "√(a^2+b^2)"),
        ],
    },
    Group {
        label: "Integral",
        sample: "∫_(-x)^x▒",
        items: &[
            ready("Integral", "∫▒〖〗"),
            ready("Integral with limits", "∫_()^()▒〖〗"),
            ready("Limits below and above", "∫┬()┴()▒〖〗"),
            ready("Double integral", "∬▒〖〗"),
            ready("Double integral over", "∬_()▒〖〗"),
            ready("Triple integral", "∭▒〖〗"),
            ready("Triple integral over", "∭_()▒〖〗"),
            ready("Contour integral", "∮▒〖〗"),
            ready("Contour integral over", "∮_()▒〖〗"),
        ],
    },
    Group {
        label: "Sum",
        sample: "∑_(i=0)^n▒",
        items: &[
            ready("Sum", "∑▒〖〗"),
            ready("Sum with limits", "∑_()^()▒〖〗"),
            ready("Sum over", "∑_()▒〖〗"),
            ready("Product", "∏▒〖〗"),
            ready("Product with limits", "∏_()^()▒〖〗"),
            ready("Coproduct with limits", "∐_()^()▒〖〗"),
            ready("Union", "⋃_()^()▒〖〗"),
            ready("Intersection", "⋂_()^()▒〖〗"),
            ready("Logical or", "⋁_()^()▒〖〗"),
            ready("Logical and", "⋀_()^()▒〖〗"),
        ],
    },
    Group {
        label: "Bracket",
        sample: "(x)",
        items: &[
            ready("Round brackets", "()"),
            ready("Square brackets", "[]"),
            ready("Braces", "{}"),
            ready("Angle brackets", "⟨⟩"),
            ready("Rounded down", "⌊⌋"),
            ready("Rounded up", "⌈⌉"),
            ready("Absolute value", "├|┤|"),
            ready("Norm", "├‖┤‖"),
            ready("Two parts", "(∣)"),
            ready("Cases", "{█(&@&)┤ "),
            ready("Binomial", "(()¦())"),
        ],
    },
    Group {
        label: "Function",
        sample: "sin⁡θ",
        items: &[
            ready("Sine", "sin⁡〖〗"),
            ready("Cosine", "cos⁡〖〗"),
            ready("Tangent", "tan⁡〖〗"),
            ready("Cotangent", "cot⁡〖〗"),
            ready("Inverse sine", "sin^(-1)⁡〖〗"),
            ready("Inverse cosine", "cos^(-1)⁡〖〗"),
            ready("Inverse tangent", "tan^(-1)⁡〖〗"),
            ready("Hyperbolic sine", "sinh⁡〖〗"),
            ready("Hyperbolic cosine", "cosh⁡〖〗"),
            ready("Hyperbolic tangent", "tanh⁡〖〗"),
        ],
    },
    Group {
        label: "Accent",
        sample: "a\u{308}",
        items: &[
            ready("Dot", "()\u{307}"),
            ready("Two dots", "()\u{308}"),
            ready("Hat", "()\u{302}"),
            ready("Tilde", "()\u{303}"),
            ready("Bar", "()\u{305}"),
            ready("Arrow", "()\u{20D7}"),
            ready("Line above", "¯()"),
            ready("Line below", "▁()"),
            ready("Brace above", "⏞()"),
            ready("Brace below", "⏟()"),
            ready("Brace above with text", "⏞()^()"),
            ready("Brace below with text", "⏟()_()"),
            ready("Box", "▭()"),
        ],
    },
    Group {
        label: "Limit and logarithm",
        sample: "lim┬(n→∞)⁡〖〗",
        items: &[
            ready("Limit", "lim┬()⁡〖〗"),
            ready("Limit to infinity", "lim┬(n→∞)⁡〖(1+1/n)^n〗"),
            ready("Smallest", "min┬()⁡〖〗"),
            ready("Largest", "max┬()⁡〖〗"),
            ready("Logarithm", "log⁡〖〗"),
            ready("Logarithm to a base", "log_()⁡〖〗"),
            ready("Natural logarithm", "ln⁡〖〗"),
        ],
    },
    Group {
        label: "Matrix",
        sample: "[■(1&0@0&1)]",
        items: &[
            ready("1 by 2", "■(&)"),
            ready("2 by 1", "■(@)"),
            ready("2 by 2", "■(&@&)"),
            ready("3 by 3", "■(&&@&&@&&)"),
            ready("2 by 2 in round brackets", "(■(&@&))"),
            ready("2 by 2 in square brackets", "[■(&@&)]"),
            ready("Determinant", "├|■(&@&)┤|"),
            ready("Identity of 2", "[■(1&0@0&1)]"),
            ready("Identity of 3", "[■(1&0&0@0&1&0@0&0&1)]"),
        ],
    },
];
