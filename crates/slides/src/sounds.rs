//! Sounds for the change to a slide. The ones offered are calculated, so
//! they belong to nobody and add nothing to the size of the program.

use std::f32::consts::TAU;

use ed_model::doc::Media;
use ed_model::slides::{SlideError, TransitionSound};

use crate::SlideEditor;
use ed_text::Shaper;

/// Samples in a second.
const RATE: u32 = 22_050;
/// The most of a file that is taken: such a sound is a few seconds long.
pub const LARGEST: usize = 32 << 20;

/// The sounds offered.
pub const SOUNDS: [&str; 12] = [
    "Applause",
    "Camera",
    "Chime",
    "Click",
    "Coin",
    "Drum Roll",
    "Explosion",
    "Hammer",
    "Laser",
    "Typewriter",
    "Whoosh",
    "Wind",
];

/// Noise that is the same every time.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// Lets only what is below a pitch through.
#[derive(Default)]
struct Low(f32);

impl Low {
    fn pass(&mut self, v: f32, hertz: f32) -> f32 {
        let share = 1.0 - (-TAU * hertz / RATE as f32).exp();
        self.0 += (v - self.0) * share;
        self.0
    }
}

fn samples(seconds: f32, mut at: impl FnMut(f32) -> f32) -> Vec<f32> {
    let count = (seconds * RATE as f32) as usize;
    (0..count).map(|i| at(i as f32 / RATE as f32)).collect()
}

/// Dies away from `start` on, to a third in `time` seconds.
fn fade(t: f32, start: f32, time: f32) -> f32 {
    if t < start {
        return 0.0;
    }
    (-(t - start) / time).exp()
}

/// A struck bell or string: a tone with its overtones.
fn tone(t: f32, start: f32, hertz: f32, time: f32, overtones: &[(f32, f32)]) -> f32 {
    let one = |(times, loud): &(f32, f32)| {
        (TAU * hertz * times * (t - start)).sin() * loud * fade(t, start, time / times)
    };
    overtones.iter().map(one).sum()
}

fn sound(index: usize) -> Option<Vec<f32>> {
    const BELL: [(f32, f32); 4] = [(1.0, 1.0), (2.0, 0.4), (2.76, 0.35), (5.4, 0.15)];
    let mut noise = Noise(0x9E37_79B9);
    let mut low = Low::default();
    let mut high = Low::default();
    Some(match *SOUNDS.get(index)? {
        "Applause" => {
            // Every clap of forty hands at its own time.
            let mut claps: Vec<f32> = (0..420).map(|_| (noise.next() + 1.0) / 2.0 * 2.6).collect();
            claps.sort_by(f32::total_cmp);
            let mut first = 0;
            samples(3.0, |t| {
                while first < claps.len() && claps[first] < t - 0.06 {
                    first += 1;
                }
                let now = claps[first..].iter().take_while(|c| **c <= t);
                let loud: f32 = now.map(|c| fade(t, *c, 0.012)).sum();
                let n = low.pass(noise.next(), 3500.0);
                let n = n - high.pass(n, 700.0);
                n * loud * (t / 0.3).min(1.0) * ((3.0 - t) / 0.9).min(1.0)
            })
        }
        "Camera" => samples(0.35, |t| {
            let n = low.pass(noise.next(), 5000.0);
            n * (fade(t, 0.0, 0.012) + 0.8 * fade(t, 0.14, 0.02))
                + 0.4 * tone(t, 0.14, 180.0, 0.03, &[(1.0, 1.0)])
        }),
        "Chime" => samples(2.2, |t| {
            tone(t, 0.0, 880.0, 0.6, &BELL)
                + tone(t, 0.18, 1108.7, 0.6, &BELL)
                + tone(t, 0.36, 1318.5, 0.7, &BELL)
        }),
        "Click" => samples(0.08, |t| {
            noise.next() * fade(t, 0.0, 0.004) + tone(t, 0.0, 1800.0, 0.008, &[(1.0, 0.8)])
        }),
        "Coin" => samples(0.9, |t| {
            let first = if t < 0.08 { 1.0 } else { 0.0 };
            tone(t, 0.0, 987.8, 0.3, &[(1.0, 1.0), (3.0, 0.3)]) * first
                + tone(t, 0.08, 1318.5, 0.25, &[(1.0, 1.0), (3.0, 0.3)])
        }),
        "Drum Roll" => samples(2.6, |t| {
            // Eighteen strokes a second, louder and louder, and the last one.
            let roll = if t < 2.0 {
                fade(t % (1.0 / 18.0), 0.0, 0.03) * (0.25 + 0.3 * t)
            } else {
                0.0
            };
            let n = low.pass(noise.next(), 4000.0);
            n * (roll + 1.4 * fade(t, 2.0, 0.09))
                + tone(t, 2.0, 170.0, 0.12, &[(1.0, 0.8), (1.6, 0.3)])
        }),
        "Explosion" => samples(2.4, |t| {
            let n = low.pass(noise.next(), 120.0 + 2500.0 * fade(t, 0.0, 0.15));
            let deep = (TAU * 48.0 * t).sin() * fade(t, 0.0, 0.5);
            n * 3.0 * fade(t, 0.0, 0.55) + deep * 0.6
        }),
        "Hammer" => samples(0.5, |t| {
            noise.next() * 0.5 * fade(t, 0.0, 0.006)
                + tone(t, 0.0, 240.0, 0.06, &[(1.0, 1.0), (2.3, 0.5), (4.1, 0.25)])
        }),
        "Laser" => samples(0.45, |t| {
            // From 2400 down to 200 a second; the turns made are the sum.
            let turns = 200.0 * t + 2200.0 * 0.12 * (1.0 - (-t / 0.12).exp());
            (TAU * turns).sin().signum() * 0.5 * fade(t, 0.0, 0.16)
        }),
        "Typewriter" => {
            const KEYS: [f32; 9] = [0.0, 0.13, 0.24, 0.41, 0.52, 0.66, 0.75, 0.93, 1.05];
            samples(1.9, |t| {
                let struck: f32 = KEYS.iter().map(|k| fade(t, *k, 0.007)).sum();
                let n = low.pass(noise.next(), 6000.0);
                n * struck + 0.35 * tone(t, 1.25, 2093.0, 0.35, &BELL)
            })
        }
        "Whoosh" => samples(0.8, |t| {
            let swell = (t / 0.8 * TAU / 2.0).sin().max(0.0);
            let n = low.pass(noise.next(), 300.0 + 3200.0 * swell);
            (n - high.pass(n, 250.0)) * swell * swell
        }),
        _ => samples(3.5, |t| {
            let gust = 0.55 + 0.45 * (TAU * 0.45 * t).sin();
            let n = low.pass(noise.next(), 250.0 + 700.0 * gust);
            let edge = (t / 0.5).min((3.5 - t) / 0.8).clamp(0.0, 1.0);
            (n - high.pass(n, 120.0)) * gust * edge
        }),
    })
}

/// The WAV file of one of [`SOUNDS`]: one channel of 16 bits.
pub fn wave(index: usize) -> Option<Vec<u8>> {
    let mut samples = sound(index)?;
    let most = samples.iter().fold(0.001_f32, |m, v| m.max(v.abs()));
    // The last hundredth of a second goes to nothing, so that it ends
    // without a click.
    let last = RATE as usize / 100;
    let count = samples.len();
    for (i, v) in samples.iter_mut().enumerate() {
        *v *= 0.8 / most * ((count - i) as f32 / last as f32).min(1.0);
    }
    let size = (count * 2) as u32;
    let mut out = Vec::with_capacity(44 + count * 2);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for v in samples {
        out.extend(((v * 32767.0) as i16).to_le_bytes());
    }
    Some(out)
}

fn is_wave(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE")
}

/// "chime.wav" of "Chime".
fn file_name(index: usize) -> String {
    format!("{}.wav", SOUNDS[index].to_lowercase().replace(' ', "_"))
}

/// The place in [`SOUNDS`] of the sound a transition plays.
pub fn offered(sound: &TransitionSound) -> Option<usize> {
    let TransitionSound::Play { name, .. } = sound else {
        return None;
    };
    (0..SOUNDS.len()).find(|i| file_name(*i) == *name)
}

impl<S: Shaper> SlideEditor<S> {
    /// One of [`SOUNDS`] for a transition.
    pub fn offered_sound(&mut self, index: usize) -> Result<TransitionSound, SlideError> {
        let bytes = wave(index).ok_or_else(|| SlideError::NoMedia(index.to_string()))?;
        self.sound(bytes, &file_name(index))
    }

    /// The sound of a WAV file for a transition: no other kind may stand
    /// there in the file format.
    pub fn sound(&mut self, bytes: Vec<u8>, name: &str) -> Result<TransitionSound, SlideError> {
        if !is_wave(&bytes) || bytes.len() > LARGEST {
            return Err(SlideError::NoMedia(name.to_string()));
        }
        let all = &mut self.deck.pres.media;
        // The same sound on many slides is one file.
        let same = all.iter().find(|(_, m)| *m.bytes == *bytes);
        let media = match same.map(|(key, _)| key.clone()) {
            Some(key) => key,
            None => {
                let key = (1..)
                    .map(|n| format!("/ppt/media/audio{n}.wav"))
                    .find(|k| !all.contains_key(k));
                let key = key.unwrap_or_default();
                let new = Media {
                    content_type: "audio/x-wav".into(),
                    bytes: bytes.into(),
                };
                all.insert(key.clone(), new);
                key
            }
        };
        Ok(TransitionSound::Play {
            name: name.to_string(),
            media,
            repeat: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use ed_text::FakeShaper;

    use super::*;

    #[test]
    fn every_sound_is_a_wave_file() {
        for (i, name) in SOUNDS.iter().enumerate() {
            let w = wave(i).unwrap();
            assert!(is_wave(&w), "{name}");
            let size = u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize;
            assert_eq!(size + 8, w.len(), "{name}");
            let values: Vec<i16> = w[44..]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            let most = values.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!((20_000..=26_300).contains(&most), "{name}: {most}");
            assert!(values.last().unwrap().abs() < 400, "{name}");
        }
        assert_eq!(wave(SOUNDS.len()), None);
    }

    #[test]
    fn a_sound_on_two_slides_is_one_file() {
        let mut e = SlideEditor::new(FakeShaper, ed_pptx::blank().unwrap().0);
        let before = e.presentation().media.len();
        let a = e.offered_sound(2).unwrap();
        let b = e.offered_sound(2).unwrap();
        assert_eq!(a, b);
        assert_eq!(offered(&a), Some(2));
        assert_eq!(e.presentation().media.len(), before + 1);
        assert!(e.sound(b"ID3 an mp3".to_vec(), "a.mp3").is_err());
    }
}
