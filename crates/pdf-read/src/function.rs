//! PDF functions (PDF 32000-1, 7.10), used for tints and shadings.

use crate::document::Document;
use crate::object::Object;
use crate::parse::{Parser, Token};

const MAX_DEPTH: usize = 8;
/// Most functions one function may consist of.
const MAX_PARTS: usize = 4096;
const MAX_VALUES: usize = 32;
/// Bytes one function may decode to, for samples or a program.
const MAX_DATA: usize = 16 << 20;
const MAX_STACK: usize = 200;

#[derive(Debug)]
pub struct Function {
    domain: Vec<[f64; 2]>,
    range: Vec<[f64; 2]>,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Sampled {
        size: Vec<usize>,
        bits: usize,
        encode: Vec<[f64; 2]>,
        decode: Vec<[f64; 2]>,
        data: Vec<u8>,
    },
    Exponential {
        c0: Vec<f64>,
        c1: Vec<f64>,
        n: f64,
    },
    Stitched {
        parts: Vec<Function>,
        bounds: Vec<f64>,
        encode: Vec<[f64; 2]>,
    },
    Program(Vec<Step>),
    /// Several functions, each with one result.
    Joined(Vec<Function>),
}

#[derive(Debug)]
enum Step {
    Push(f64),
    Run(Operator),
    If(Vec<Step>),
    IfElse(Vec<Step>, Vec<Step>),
}

macro_rules! operators {
    ($($name:ident $word:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        enum Operator { $($name),* }

        impl Operator {
            fn named(word: &[u8]) -> Option<Self> {
                $(if word == $word { return Some(Self::$name); })*
                None
            }
        }
    };
}

operators! {
    Abs b"abs", Add b"add", And b"and", Atan b"atan", Bitshift b"bitshift", Ceiling b"ceiling",
    Copy b"copy", Cos b"cos", Cvi b"cvi", Cvr b"cvr", Div b"div", Dup b"dup", Eq b"eq",
    Exch b"exch", Exp b"exp", False b"false", Floor b"floor", Ge b"ge", Gt b"gt", Idiv b"idiv",
    Index b"index", Le b"le", Ln b"ln", Log b"log", Lt b"lt", Mod b"mod", Mul b"mul", Ne b"ne",
    Neg b"neg", Not b"not", Or b"or", Pop b"pop", Roll b"roll", Round b"round", Sin b"sin",
    Sqrt b"sqrt", Sub b"sub", True b"true", Truncate b"truncate", Xor b"xor",
}

fn pairs(numbers: Vec<f64>) -> Vec<[f64; 2]> {
    numbers.as_chunks().0.to_vec()
}

fn clamp(value: f64, [low, high]: [f64; 2]) -> f64 {
    if value.is_nan() {
        return low;
    }
    value.min(high).max(low)
}

fn between(value: f64, [a, b]: [f64; 2], [c, d]: [f64; 2]) -> f64 {
    if b == a {
        c
    } else {
        c + (value - a) * (d - c) / (b - a)
    }
}

impl Function {
    /// Reads a function, or an array of functions with one result each.
    pub fn load(document: &Document, object: &Object) -> Option<Self> {
        Self::load_at(document, object, 0, &mut { MAX_PARTS })
    }

    fn load_at(
        document: &Document,
        object: &Object,
        depth: usize,
        left: &mut usize,
    ) -> Option<Self> {
        if depth > MAX_DEPTH {
            return None;
        }
        *left = left.checked_sub(1)?;
        let object = document.resolve(object).ok()?;
        if let Object::Array(parts) = &object {
            let parts = parts.iter().take(MAX_VALUES);
            let parts: Option<Vec<_>> = parts
                .map(|part| Self::load_at(document, part, depth + 1, left))
                .collect();
            return Some(Self {
                domain: Vec::new(),
                range: Vec::new(),
                kind: Kind::Joined(parts?),
            });
        }
        let dict = object.as_dict()?;
        let get = |key: &str| document.lookup(dict, key).unwrap_or(Object::Null);
        let numbers = |key: &str| -> Option<Vec<f64>> {
            let value = get(key);
            document.numbers_of(&value, value.as_array()?.len().min(MAX_PARTS))
        };
        let domain = pairs(numbers("Domain")?);
        if domain.is_empty() || domain.len() > MAX_VALUES {
            return None;
        }
        let range = pairs(numbers("Range").unwrap_or_default());
        let kind = match get("FunctionType").as_int()? {
            0 => {
                let size: Vec<usize> = numbers("Size")?.iter().map(|v| *v as usize).collect();
                let bits = get("BitsPerSample").as_int()? as usize;
                if size.len() != domain.len()
                    || size.len() > 8
                    || size.contains(&0)
                    || range.is_empty()
                    || range.len() > MAX_VALUES
                    || !matches!(bits, 1 | 2 | 4 | 8 | 12 | 16 | 24 | 32)
                {
                    return None;
                }
                let whole = size.iter().map(|&size| [0.0, size as f64 - 1.0]).collect();
                let encode = numbers("Encode").map(pairs);
                let decode = numbers("Decode").map(pairs);
                Kind::Sampled {
                    encode: encode.filter(|e| e.len() >= size.len()).unwrap_or(whole),
                    decode: decode
                        .filter(|d| d.len() >= range.len())
                        .unwrap_or(range.clone()),
                    size,
                    bits,
                    data: document
                        .decode_data(object.as_stream()?, MAX_DATA, 0)
                        .ok()?,
                }
            }
            2 => Kind::Exponential {
                c0: numbers("C0").unwrap_or(vec![0.0]),
                c1: numbers("C1").unwrap_or(vec![1.0]),
                n: get("N").as_number().unwrap_or(1.0),
            },
            3 => {
                let parts = get("Functions");
                let parts = parts.as_array()?.iter();
                let parts: Option<Vec<_>> = parts
                    .map(|part| Self::load_at(document, part, depth + 1, left))
                    .collect();
                let (parts, bounds) = (parts?, numbers("Bounds")?);
                let encode = pairs(numbers("Encode")?);
                if parts.is_empty() || bounds.len() + 1 != parts.len() || encode.len() < parts.len()
                {
                    return None;
                }
                Kind::Stitched {
                    parts,
                    bounds,
                    encode,
                }
            }
            4 => {
                let data = document
                    .decode_data(object.as_stream()?, MAX_DATA, 0)
                    .ok()?;
                let mut parser = Parser::new(&data, 0);
                if parser.token() != Token::Keyword(b"{") {
                    return None;
                }
                Kind::Program(program(&mut parser, 0)?)
            }
            _ => return None,
        };
        Some(Self {
            domain,
            range,
            kind,
        })
    }

    /// Inputs at which the result may jump.
    pub fn breaks(&self) -> Vec<f64> {
        match &self.kind {
            Kind::Stitched { bounds, .. } => bounds.clone(),
            Kind::Joined(parts) => parts.iter().flat_map(Self::breaks).collect(),
            _ => Vec::new(),
        }
    }

    pub fn eval(&self, input: &[f64]) -> Vec<f64> {
        let mut input: Vec<f64> = input.to_vec();
        if !self.domain.is_empty() {
            input.resize(self.domain.len(), 0.0);
        }
        for (value, domain) in input.iter_mut().zip(&self.domain) {
            *value = clamp(*value, *domain);
        }
        let x = input.first().copied().unwrap_or(0.0);
        let mut out = match &self.kind {
            Kind::Joined(parts) => parts
                .iter()
                .map(|part| part.eval(&input).first().copied().unwrap_or(0.0))
                .collect(),
            Kind::Exponential { c0, c1, n } => {
                let power = if *n == 1.0 { x } else { x.powf(*n) };
                let ends = c0.iter().zip(c1);
                ends.map(|(a, b)| a + power * (b - a)).collect()
            }
            Kind::Stitched {
                parts,
                bounds,
                encode,
            } => {
                let index = bounds.partition_point(|bound| *bound <= x);
                let low = index
                    .checked_sub(1)
                    .map_or(self.domain[0][0], |i| bounds[i]);
                let high = bounds.get(index).copied().unwrap_or(self.domain[0][1]);
                parts[index].eval(&[between(x, [low, high], encode[index])])
            }
            Kind::Sampled {
                size,
                bits,
                encode,
                decode,
                data,
            } => {
                let count = self.range.len();
                let mut at = Vec::with_capacity(size.len());
                for (index, value) in input.iter().enumerate() {
                    let position = between(*value, self.domain[index], encode[index]);
                    at.push(clamp(position, [0.0, size[index] as f64 - 1.0]));
                }
                let mut out = vec![0.0; count];
                // Every corner of the cell the input lies in.
                for corner in 0..1usize << size.len() {
                    let (mut weight, mut index, mut stride) = (1.0, 0usize, 1usize);
                    for (axis, position) in at.iter().enumerate() {
                        let part = position.fract();
                        let upper = corner >> axis & 1;
                        weight *= if upper == 1 { part } else { 1.0 - part };
                        let cell = (*position as usize + upper).min(size[axis] - 1);
                        index = index.saturating_add(cell.saturating_mul(stride));
                        stride = stride.saturating_mul(size[axis]);
                    }
                    if weight > 0.0 {
                        for (part, out) in out.iter_mut().enumerate() {
                            let index = index.saturating_mul(count).saturating_add(part);
                            *out += weight * sample(data, index, *bits);
                        }
                    }
                }
                let highest = (2f64).powi(*bits as i32) - 1.0;
                for (value, decode) in out.iter_mut().zip(decode) {
                    *value = between(*value, [0.0, highest], *decode);
                }
                out
            }
            Kind::Program(steps) => {
                let mut stack = input;
                run(steps, &mut stack);
                let extra = stack.len().saturating_sub(self.range.len());
                stack.split_off(extra)
            }
        };
        for (value, range) in out.iter_mut().zip(&self.range) {
            *value = clamp(*value, *range);
        }
        out
    }
}

fn sample(data: &[u8], index: usize, bits: usize) -> f64 {
    let start = index.saturating_mul(bits);
    let byte = |at: usize| u64::from(data.get(at).copied().unwrap_or(0));
    if bits < 8 {
        let shift = 8 - bits - start % 8;
        return (byte(start / 8) >> shift & ((1 << bits) - 1)) as f64;
    }
    let window = (0..5).fold(0, |n, i| n << 8 | byte((start / 8).saturating_add(i)));
    (window >> (40 - start % 8 - bits) & ((1 << bits) - 1)) as f64
}

fn program(parser: &mut Parser, depth: usize) -> Option<Vec<Step>> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut steps = Vec::new();
    let mut blocks: Vec<Vec<Step>> = Vec::new();
    loop {
        match parser.token() {
            Token::Int(value) => steps.push(Step::Push(value as f64)),
            Token::Real(value) => steps.push(Step::Push(value)),
            Token::Keyword(b"{") => blocks.push(program(parser, depth + 1)?),
            Token::Keyword(b"}") => return Some(steps),
            Token::Keyword(b"if") => steps.push(Step::If(blocks.pop()?)),
            Token::Keyword(b"ifelse") => {
                let other = blocks.pop()?;
                steps.push(Step::IfElse(blocks.pop()?, other));
            }
            Token::Keyword(word) => steps.push(Step::Run(Operator::named(word)?)),
            _ => return None,
        }
    }
}

/// Runs a program. There are no loops, so it ends. True is 1 and false 0,
/// which gives the same results as separate types.
fn run(steps: &[Step], stack: &mut Vec<f64>) {
    for step in steps {
        match step {
            Step::Push(value) if stack.len() < MAX_STACK => stack.push(*value),
            Step::Push(_) => {}
            Step::Run(operator) => operator.run(stack),
            Step::If(block) => {
                if stack.pop().is_some_and(|v| v != 0.0) {
                    run(block, stack);
                }
            }
            Step::IfElse(block, other) => {
                let test = stack.pop().is_some_and(|v| v != 0.0);
                run(if test { block } else { other }, stack);
            }
        }
    }
}

impl Operator {
    fn run(self, stack: &mut Vec<f64>) {
        use Operator as Op;
        let truth = |v: bool| f64::from(u8::from(v));
        let mut pop = || stack.pop().unwrap_or(0.0);
        let result = match self {
            Op::True => 1.0,
            Op::False => 0.0,
            Op::Abs => pop().abs(),
            Op::Ceiling => pop().ceil(),
            Op::Cos => pop().to_radians().cos(),
            Op::Cvi | Op::Truncate => pop().trunc(),
            Op::Cvr => pop(),
            Op::Floor => pop().floor(),
            Op::Ln => pop().ln(),
            Op::Log => pop().log10(),
            Op::Neg => -pop(),
            Op::Round => (pop() + 0.5).floor(),
            Op::Sin => pop().to_radians().sin(),
            Op::Sqrt => pop().sqrt(),
            // Only truth values can be told from numbers by their use.
            Op::Not => match pop() {
                0.0 => 1.0,
                1.0 => 0.0,
                value => !(value as i64) as f64,
            },
            Op::Pop => {
                pop();
                return;
            }
            Op::Dup | Op::Copy => {
                let count = if matches!(self, Op::Dup) { 1.0 } else { pop() };
                let start = stack.len().checked_sub(count.max(0.0) as usize);
                if let Some(start) = start
                    && stack.len() * 2 - start <= MAX_STACK
                {
                    stack.extend_from_within(start..);
                }
                return;
            }
            Op::Index => {
                let at = pop().max(0.0) as usize;
                let at = stack.len().checked_sub(at.saturating_add(1));
                at.map_or(0.0, |at| stack[at])
            }
            Op::Roll => {
                let (by, count) = (pop() as i64, pop().max(0.0) as usize);
                if let Some(start) = stack.len().checked_sub(count).filter(|_| count > 0) {
                    stack[start..].rotate_right(by.rem_euclid(count as i64) as usize);
                }
                return;
            }
            _ => {
                let (b, a) = (pop(), pop());
                match self {
                    Op::Exch => {
                        stack.push(b);
                        a
                    }
                    Op::Add => a + b,
                    Op::Sub => a - b,
                    Op::Mul => a * b,
                    Op::Div => a / b,
                    Op::Idiv => (a / b).trunc(),
                    Op::Mod => a % b,
                    Op::Exp => a.powf(b),
                    Op::Atan => a.atan2(b).to_degrees().rem_euclid(360.0),
                    Op::Eq => truth(a == b),
                    Op::Ne => truth(a != b),
                    Op::Gt => truth(a > b),
                    Op::Ge => truth(a >= b),
                    Op::Lt => truth(a < b),
                    Op::Le => truth(a <= b),
                    Op::And => (a as i64 & b as i64) as f64,
                    Op::Or => (a as i64 | b as i64) as f64,
                    Op::Xor => (a as i64 ^ b as i64) as f64,
                    _ => {
                        let (value, by) = (a as i32, b as i32);
                        let by_size = by.unsigned_abs();
                        let moved = if by >= 0 {
                            value.checked_shl(by_size)
                        } else {
                            value.checked_shr(by_size)
                        };
                        f64::from(moved.unwrap_or(0))
                    }
                }
            }
        };
        if stack.len() < MAX_STACK {
            stack.push(if result.is_finite() { result } else { 0.0 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calculate(text: &str, input: &[f64]) -> Vec<f64> {
        let mut parser = Parser::new(text.as_bytes(), 0);
        assert_eq!(parser.token(), Token::Keyword(b"{"));
        let mut stack = input.to_vec();
        run(&program(&mut parser, 0).unwrap(), &mut stack);
        stack
    }

    #[test]
    fn programs() {
        assert_eq!(calculate("{ 2 mul 1 exch sub }", &[0.25]), [0.5]);
        assert_eq!(calculate("{ 3 1 roll }", &[1.0, 2.0, 3.0]), [3.0, 1.0, 2.0]);
        assert_eq!(
            calculate("{ 3 -1 roll }", &[1.0, 2.0, 3.0]),
            [2.0, 3.0, 1.0]
        );
        assert_eq!(calculate("{ 1 index }", &[4.0, 5.0]), [4.0, 5.0, 4.0]);
        assert_eq!(calculate("{ 2 copy }", &[4.0, 5.0]), [4.0, 5.0, 4.0, 5.0]);
        assert_eq!(
            calculate("{ dup 0.5 gt {pop 1} {pop 0} ifelse }", &[0.7]),
            [1.0]
        );
        assert_eq!(
            calculate("{ 7 2 idiv 7 2 mod 9 sqrt }", &[]),
            [3.0, 1.0, 3.0]
        );
        assert_eq!(calculate("{ 1 0 atan 90 sin }", &[]), [90.0, 1.0]);
        assert_eq!(calculate("{ 1 3 bitshift true not }", &[]), [8.0, 0.0]);
        assert_eq!(calculate("{ 1 0 div }", &[]), [0.0]);
    }

    #[test]
    fn samples() {
        assert_eq!(sample(&[0b1011_0001], 1, 2), 3.0);
        assert_eq!(sample(&[0x12, 0x34, 0x56], 1, 12), f64::from(0x456));
        assert_eq!(sample(&[1, 2, 3, 4], 0, 32), f64::from(0x0102_0304));
        assert_eq!(sample(&[1], 9, 8), 0.0);
        let function = Function {
            domain: vec![[0.0, 1.0], [0.0, 1.0]],
            range: vec![[0.0, 1.0]],
            kind: Kind::Sampled {
                size: vec![2, 2],
                bits: 8,
                encode: vec![[0.0, 1.0]; 2],
                decode: vec![[0.0, 1.0]],
                data: vec![0, 255, 0, 255],
            },
        };
        // The first input varies fastest.
        assert_eq!(function.eval(&[0.25, 0.7]), [0.25]);
        assert_eq!(function.eval(&[2.0, 0.0]), [1.0]);
    }

    proptest::proptest! {
        #[test]
        fn random_programs_do_not_panic(
            words in proptest::collection::vec(proptest::sample::select(vec![
                "{", "}", "if", "ifelse", "dup", "copy", "roll", "index", "bitshift", "idiv",
                "mod", "exch", "pop", "atan", "9", "-3", "1e300", "0", "cvi", "exp", "not",
            ]), 0..60),
        ) {
            let text = words.join(" ");
            if let Some(steps) = program(&mut Parser::new(text.as_bytes(), 0), 0) {
                let mut stack = vec![0.5, 2.0];
                run(&steps, &mut stack);
                proptest::prop_assert!(stack.len() <= MAX_STACK);
            }
        }
    }
}
