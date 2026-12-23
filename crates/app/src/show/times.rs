//! How long the frames of a change take, for whoever measures them.

use std::io::Write;
use std::time::Instant;

/// Names the file they are written to.
const FILE: &str = "NEXIS_CHANGE_TIMES";

/// When the frames were made; nothing unless somebody wants to know.
pub struct Times(Option<Vec<Instant>>);

impl Default for Times {
    fn default() -> Self {
        Times(std::env::var_os(FILE).map(|_| Vec::new()))
    }
}

impl Times {
    pub fn frame(&mut self) {
        if let Some(all) = &mut self.0 {
            all.push(Instant::now());
        }
    }

    /// Adds a line to the file.
    pub fn tell(&self, name: &str) {
        let (Some(all), Some(file)) = (&self.0, std::env::var_os(FILE)) else {
            return;
        };
        let mut long: Vec<f32> = all
            .windows(2)
            .map(|w| (w[1] - w[0]).as_secs_f32() * 1000.0)
            .collect();
        long.sort_unstable_by(f32::total_cmp);
        let at = |part: usize| long.get(long.len() * part / 100).copied().unwrap_or(0.0);
        let text = format!(
            "{name}: {} frames, middle {:.1} ms, of 100 the 95th {:.1}, the 99th {:.1}\n",
            all.len(),
            at(50),
            at(95),
            at(99)
        );
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file);
        if let Ok(mut file) = file {
            file.write_all(text.as_bytes()).ok();
        }
    }
}
