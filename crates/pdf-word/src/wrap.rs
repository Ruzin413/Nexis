//! Where the lines of a paragraph break in another font than the one of the
//! file, and how close its letters have to stand for as many lines as before.

use ed_model::doc::OBJECT;

use crate::fonts::Rulers;
use crate::text::Bit;

/// No paragraph gets its letters closer or wider by more twips than this.
const MOST: i32 = 8;
const MAX_LETTERS: usize = 6000;

/// A word with the space behind it.
struct Word {
    width: f32,
    space: f32,
    /// How many letters are in it, and how many in the space.
    letters: usize,
    spaces: usize,
}

/// The words of a paragraph in the fonts of the document. `fit` gives the room
/// between the letters of a bit, in twips.
fn words(bits: &[Bit], fit: &impl Fn(&Bit) -> i32, rulers: &mut Rulers) -> Option<Vec<Word>> {
    let mut out: Vec<Word> = Vec::new();
    let mut is_open = false;
    for bit in bits {
        let scale = if bit.extras.rise == 0 { 1.0 } else { 0.65 };
        let apart = fit(bit) as f32 / 20.0;
        for c in bit.text.chars() {
            let width = match bit.extras.inset.filter(|_| c == OBJECT) {
                Some(inset) => inset.width,
                None => rulers.width(&bit.look, c)? * scale + apart,
            };
            if c == ' ' {
                if let Some(word) = out.last_mut() {
                    word.space += width;
                    word.spaces += 1;
                }
                is_open = false;
                continue;
            }
            if !is_open {
                out.push(Word {
                    width: 0.0,
                    space: 0.0,
                    letters: 0,
                    spaces: 0,
                });
            }
            let word = out.last_mut()?;
            word.width += width;
            word.letters += 1;
            // A line may break behind these.
            is_open = !matches!(c, '-' | '–' | '—');
        }
    }
    Some(out)
}

/// How many lines the words fill, with all letters `more` twips further apart.
fn lines(words: &[Word], more: i32, first: f32, rest: f32) -> usize {
    let more = more as f32 / 20.0;
    let mut count = 1;
    let mut room = first;
    let mut space = 0.0;
    for (index, word) in words.iter().enumerate() {
        let width = word.width + word.letters as f32 * more;
        if index > 0 && width + space > room {
            count += 1;
            room = rest;
            space = 0.0;
        }
        room -= width + space;
        space = word.space + word.spaces as f32 * more;
    }
    count
}

/// How many twips further apart the letters of these bits have to stand to fill
/// `count` lines, the first of which has `first` points of room. 0 if they do
/// as they are, or if nothing helps.
pub fn correction(
    bits: &[Bit],
    count: usize,
    (first, rest): (f32, f32),
    fit: impl Fn(&Bit) -> i32,
    rulers: &mut Rulers,
) -> i32 {
    let letters: usize = bits.iter().map(|bit| bit.text.len()).sum();
    if letters > MAX_LETTERS || rest < 20.0 {
        return 0;
    }
    let Some(words) = words(bits, &fit, rulers) else {
        return 0;
    };
    // A hair less room than there is: programs round differently.
    let (first, rest) = (first - 0.3, rest - 0.3);
    let own = lines(&words, 0, first, rest);
    if own == count {
        return 0;
    }
    let step = if own > count { -1 } else { 1 };
    // Closer or wider than this would show.
    let size = bits.iter().map(|bit| bit.look.size).fold(0.0, f32::max);
    let most = ((size * 0.5).round() as i32).clamp(1, MOST);
    let found = (1..=most).find(|n| lines(&words, n * step, first, rest) == count);
    found.map_or(0, |n| n * step)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(width: f32) -> Word {
        Word {
            width,
            space: 5.0,
            letters: 10,
            spaces: 1,
        }
    }

    #[test]
    fn words_fill_lines() {
        let words: Vec<Word> = (0..6).map(|_| word(50.0)).collect();
        // Three words and two spaces take 160 points.
        assert_eq!(lines(&words, 0, 160.0, 160.0), 2);
        assert_eq!(lines(&words, 0, 159.0, 159.0), 3);
        // Closer by a twentieth of a point, a word is half a point less wide.
        assert_eq!(lines(&words, -1, 159.0, 159.0), 2);
        assert_eq!(lines(&words, 0, 100.0, 160.0), 3);
        assert_eq!(lines(&words[..1], 0, 160.0, 160.0), 1);
    }
}
