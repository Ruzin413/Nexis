//! Colour spaces, turned into sRGB.

use std::rc::Rc;

use crate::document::Document;
use crate::function::Function;
use crate::object::Object;
use crate::resources::Resources;

const MAX_DEPTH: usize = 6;
const MAX_COMPONENTS: usize = 32;

#[derive(Clone, Debug)]
pub enum ColorSpace {
    Gray,
    Rgb,
    Cmyk,
    /// Values are relative to the white point, which is white on the screen.
    Lab {
        range: [f64; 4],
    },
    /// The colour of each index.
    Indexed(Rc<Vec<[f64; 3]>>),
    /// Separation and DeviceN: a function gives the colour in `alternate`.
    Tint {
        count: usize,
        alternate: Rc<ColorSpace>,
        function: Rc<Function>,
        /// The colourant `None` leaves no mark.
        invisible: bool,
    },
    /// The space, if any, gives the colour of patterns without their own.
    Pattern(Option<Rc<ColorSpace>>),
}

impl ColorSpace {
    /// Reads a colour space: a name, also one of the resources, or an array.
    pub fn load(document: &Document, resources: &Resources, object: &Object) -> Option<Self> {
        Self::load_at(document, resources, object, 0)
    }

    fn load_at(
        document: &Document,
        resources: &Resources,
        object: &Object,
        depth: usize,
    ) -> Option<Self> {
        if depth > MAX_DEPTH {
            return None;
        }
        let object = document.resolve(object).ok()?;
        let load = |object: &Object| Self::load_at(document, resources, object, depth + 1);
        if let Object::Name(name) = &object {
            return match name.as_slice() {
                b"DeviceGray" | b"G" | b"CalGray" => Some(Self::Gray),
                b"DeviceRGB" | b"RGB" | b"CalRGB" => Some(Self::Rgb),
                b"DeviceCMYK" | b"CMYK" => Some(Self::Cmyk),
                b"Pattern" => Some(Self::Pattern(None)),
                _ => load(&resources.find(document, "ColorSpace", name)?),
            };
        }
        let parts = object.as_array()?;
        let part = |index: usize| -> Option<Object> { document.resolve(parts.get(index)?).ok() };
        match part(0)?.as_name()? {
            b"ICCBased" => {
                let profile = part(1)?;
                let dict = profile.as_dict()?;
                match document.lookup(dict, "N").ok()?.as_int() {
                    Some(1) => Some(Self::Gray),
                    Some(3) => Some(Self::Rgb),
                    Some(4) => Some(Self::Cmyk),
                    _ => load(dict.get("Alternate")?),
                }
            }
            b"Lab" => {
                let dict = part(1)?;
                let range = document.lookup(dict.as_dict()?, "Range").ok()?;
                let range = document
                    .numbers_of(&range, 4)
                    .and_then(|v| v.try_into().ok());
                Some(Self::Lab {
                    range: range.unwrap_or([-100.0, 100.0, -100.0, 100.0]),
                })
            }
            b"Indexed" | b"I" => {
                let base = load(parts.get(1)?)?;
                if matches!(base, Self::Indexed(_) | Self::Pattern(_)) {
                    return None;
                }
                let highest = part(2)?.as_int()?.clamp(0, 255) as usize;
                let table = match part(3)? {
                    Object::String(bytes) => bytes,
                    Object::Stream(stream) => document.decode_data(&stream, 1 << 20, 0).ok()?,
                    _ => return None,
                };
                let decode = base.default_decode(8);
                let colors = (0..=highest).map(|index| {
                    let count = base.components();
                    let values: Vec<f64> = (0..count)
                        .map(|c| {
                            let byte = table.get(index * count + c).copied().unwrap_or(0);
                            decode[c][0] + f64::from(byte) / 255.0 * (decode[c][1] - decode[c][0])
                        })
                        .collect();
                    base.rgb(&values)
                });
                Some(Self::Indexed(Rc::new(colors.collect())))
            }
            b"Separation" | b"DeviceN" => {
                let names = part(1)?;
                let count = names.as_array().map_or(1, <[Object]>::len);
                let none = |name: &Object| name.is_name("None");
                let invisible = names
                    .as_array()
                    .map_or_else(|| none(&names), |names| names.iter().all(none));
                let alternate = load(parts.get(2)?)?;
                if matches!(alternate, Self::Pattern(_)) || !(1..=MAX_COMPONENTS).contains(&count) {
                    return None;
                }
                Some(Self::Tint {
                    count,
                    alternate: Rc::new(alternate),
                    function: Rc::new(Function::load(document, parts.get(3)?)?),
                    invisible,
                })
            }
            b"Pattern" => {
                let base = parts.get(1).and_then(load);
                let base = base.filter(|base| !matches!(base, Self::Pattern(_)));
                Some(Self::Pattern(base.map(Rc::new)))
            }
            name => load(&Object::Name(name.to_vec())),
        }
    }

    pub fn components(&self) -> usize {
        match self {
            Self::Gray | Self::Indexed(_) => 1,
            Self::Rgb | Self::Lab { .. } => 3,
            Self::Cmyk => 4,
            Self::Tint { count, .. } => *count,
            Self::Pattern(_) => 0,
        }
    }

    pub fn initial(&self) -> Vec<f64> {
        match self {
            Self::Cmyk => vec![0.0, 0.0, 0.0, 1.0],
            Self::Tint { count, .. } => vec![1.0; *count],
            _ => vec![0.0; self.components()],
        }
    }

    /// What the lowest and highest sample of an image stand for.
    pub fn default_decode(&self, bits: u32) -> Vec<[f64; 2]> {
        match self {
            Self::Indexed(_) => vec![[0.0, ((1u64 << bits) - 1) as f64]],
            Self::Lab { range: r } => vec![[0.0, 100.0], [r[0], r[1]], [r[2], r[3]]],
            _ => vec![[0.0, 1.0]; self.components()],
        }
    }

    pub fn is_invisible(&self) -> bool {
        matches!(
            self,
            Self::Pattern(_)
                | Self::Tint {
                    invisible: true,
                    ..
                }
        )
    }

    /// The colour as red, green and blue from 0 to 1. Missing values are 0.
    pub fn rgb(&self, values: &[f64]) -> [f64; 3] {
        let value = |index: usize| values.get(index).copied().unwrap_or(0.0);
        let unit = |index: usize| value(index).clamp(0.0, 1.0);
        match self {
            Self::Gray => [unit(0); 3],
            Self::Rgb => [unit(0), unit(1), unit(2)],
            Self::Cmyk => cmyk([unit(0), unit(1), unit(2), unit(3)]),
            Self::Lab { range } => {
                let a = value(1).clamp(range[0], range[1].max(range[0]));
                let b = value(2).clamp(range[2], range[3].max(range[2]));
                lab([value(0).clamp(0.0, 100.0), a, b])
            }
            Self::Indexed(colors) => {
                let index = (value(0).max(0.0) as usize).min(colors.len().saturating_sub(1));
                colors.get(index).copied().unwrap_or_default()
            }
            Self::Tint {
                alternate,
                function,
                ..
            } => alternate.rgb(&function.eval(values)),
            Self::Pattern(_) => [0.0; 3],
        }
    }
}

/// How much of each ink the colours in [`INKS`] have.
const STEPS: [f64; 4] = [0.0, 0.35, 0.7, 1.0];

/// The colours of printed inks, as Windows shows them. Black varies fastest,
/// then yellow, magenta and cyan.
#[rustfmt::skip]
const INKS: [u32; 256] = [
    0xffffff, 0xb3b3b3, 0x757674, 0x151415, 0xfdf7ae, 0xb2ae7b, 0x747257, 0x000000,
    0xfff173, 0xb2a952, 0x736f3b, 0x040202, 0xffee16, 0xb2a728, 0x736f24, 0x020000,
    0xf8b2cd, 0xab7f92, 0x705460, 0x010f08, 0xf7ac91, 0xac7d6b, 0x6e5548, 0x000000,
    0xf6a861, 0xa97949, 0x6a5035, 0x010202, 0xf7a62e, 0xa77628, 0x684c24, 0x020102,
    0xed74a2, 0xa45575, 0x6b374c, 0x050f0a, 0xec7176, 0xa35458, 0x683a3a, 0x000402,
    0xeb6f52, 0x9f503d, 0x66372c, 0x020001, 0xea6d2d, 0x9e4f26, 0x65341f, 0x000101,
    0xe62782, 0x9e2a61, 0x671f3f, 0x0c0e0e, 0xe52f63, 0x9c2a49, 0x631f30, 0x000f06,
    0xe33147, 0x992a35, 0x631e23, 0x040d0a, 0xe3322b, 0x972a23, 0x601d1a, 0x120d0b,
    0xb8d8ee, 0x7f99a7, 0x50636d, 0x1a130e, 0xb6d3a8, 0x7d967a, 0x52644f, 0x06020e,
    0xb2cd71, 0x7b9253, 0x50603c, 0x000000, 0xb2ca38, 0x7b8f2f, 0x4e5c26, 0x010202,
    0xaa9bc2, 0x7d748d, 0x534d5c, 0x1c1f12, 0xa9978e, 0x7c7168, 0x514a42, 0x0a1a0f,
    0xaa9461, 0x796c49, 0x51462e, 0x04160f, 0xaa9135, 0x77692c, 0x4f451e, 0x021610,
    0xab669b, 0x7a4e71, 0x4f3549, 0x0a160e, 0xaa6574, 0x784d55, 0x4f3337, 0x00160b,
    0xa86352, 0x764a3d, 0x4b3127, 0x07150d, 0xa76230, 0x744827, 0x4a2f1b, 0x0b140e,
    0xa72b7e, 0x76275b, 0x4c1c3c, 0x000805, 0xa63261, 0x732b47, 0x4b1e2d, 0x00120a,
    0xa43444, 0x702a33, 0x491e22, 0x050d09, 0xa3342c, 0x702923, 0x461c19, 0x0f0a0a,
    0x2cb5de, 0x34839e, 0x305566, 0x16120b, 0x3eb1a1, 0x428074, 0x30544c, 0x160c04,
    0x51ad70, 0x427c53, 0x2f5236, 0x050208, 0x55aa3e, 0x447931, 0x2c5026, 0x050101,
    0x7385b8, 0x576385, 0x384155, 0x19180b, 0x758388, 0x546162, 0x353e3f, 0x17140b,
    0x73805f, 0x525d45, 0x333c2d, 0x16170e, 0x717e37, 0x505b2d, 0x333b1e, 0x121711,
    0x705893, 0x51436a, 0x352d45, 0x11120b, 0x6e596f, 0x514450, 0x342c33, 0x11110d,
    0x6d574e, 0x4e4139, 0x332a26, 0x0f0e0a, 0x6d5730, 0x4e4026, 0x31291b, 0x0e0e09,
    0x732a78, 0x512356, 0x351939, 0x020a0a, 0x72315b, 0x512743, 0x351c2b, 0x09110d,
    0x703341, 0x502730, 0x321b20, 0x090909, 0x6e342a, 0x4d2721, 0x321b16, 0x070504,
    0x009ed4, 0x007397, 0x004a63, 0x14130d, 0x009a9d, 0x007070, 0x044848, 0x180d00,
    0x00986e, 0x006d4f, 0x014633, 0x130f07, 0x009541, 0x006b33, 0x004522, 0x0f0f0c,
    0x0075b0, 0x00557e, 0x143752, 0x180f03, 0x007484, 0x0c555e, 0x19363c, 0x191009,
    0x00725d, 0x0f5243, 0x17352b, 0x150f0c, 0x0a6f37, 0x0f502c, 0x15331f, 0x130f0f,
    0x324e8d, 0x2b3b65, 0x1c2641, 0x130d09, 0x38516b, 0x2d3c4d, 0x1f2731, 0x150f0d,
    0x3a4f4c, 0x2d3936, 0x1c2624, 0x100b0a, 0x3a4f2e, 0x2c3925, 0x1b2519, 0x0b0707,
    0x422873, 0x312054, 0x201737, 0x0c0b0e, 0x412e57, 0x30253f, 0x211a2a, 0x140e0f,
    0x41313e, 0x2f262e, 0x201a1e, 0x0a0708, 0x413228, 0x2e251f, 0x201915, 0x020000,
];

fn cmyk(inks: [f64; 4]) -> [f64; 3] {
    // The step before each amount, and how far it is to the next.
    let places = inks.map(|ink| {
        let step = STEPS[1..3].iter().filter(|step| ink >= **step).count();
        (step, (ink - STEPS[step]) / (STEPS[step + 1] - STEPS[step]))
    });
    let mut out = [0.0; 3];
    for corner in 0..16 {
        let (mut index, mut weight) = (0, 1.0);
        for (ink, (step, part)) in places.iter().enumerate() {
            let next = corner >> ink & 1;
            index = index * 4 + step + next;
            weight *= if next == 1 { *part } else { 1.0 - part };
        }
        if weight > 0.0 {
            let [_, rgb @ ..] = INKS[index].to_be_bytes();
            for (out, value) in out.iter_mut().zip(rgb) {
                *out += weight * f64::from(value) / 255.0;
            }
        }
    }
    out
}

fn lab([l, a, b]: [f64; 3]) -> [f64; 3] {
    let m = (l + 16.0) / 116.0;
    let part = |v: f64| {
        if v >= 6.0 / 29.0 {
            v * v * v
        } else {
            108.0 / 841.0 * (v - 4.0 / 29.0)
        }
    };
    let x = part(m + a / 500.0) * 0.9505;
    let y = part(m);
    let z = part(m - b / 200.0) * 1.089;
    let linear = [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ];
    linear.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) {
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01),
            "{a:?} is not {b:?}"
        );
    }

    #[test]
    fn known_colors() {
        close(cmyk([0.0, 0.0, 0.0, 0.0]), [1.0, 1.0, 1.0]);
        // What Windows shows for these.
        let shown = |inks, rgb: [u8; 3]| {
            let same = cmyk(inks).into_iter().zip(rgb);
            let same = same.map(|(a, b)| (a * 255.0 - f64::from(b)).abs());
            assert!(same.fold(0.0, f64::max) < 8.0, "{inks:?}: {:?}", cmyk(inks));
        };
        shown([0.0, 1.0, 1.0, 0.0], [228, 50, 43]);
        shown([1.0, 0.0, 0.0, 0.0], [0, 158, 213]);
        shown([0.0, 0.0, 0.0, 1.0], [24, 23, 23]);
        shown([0.0, 0.0, 0.0, 0.5], [153, 154, 154]);
        shown([0.7, 0.3, 0.1, 0.4], [73, 99, 120]);
        // sRGB red and mid grey in CIE Lab (D65).
        close(lab([53.24, 80.09, 67.2]), [1.0, 0.0, 0.0]);
        close(lab([53.585, 0.0, 0.0]), [0.5, 0.5, 0.5]);
        close(lab([100.0, 0.0, 0.0]), [1.0, 1.0, 1.0]);
    }
}
