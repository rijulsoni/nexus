//! Takes steady noise, such as a fan or hiss, out of what a microphone hears. It learns the noise
//! from the quietest moments and turns down the pitches where nothing louder is heard. Sudden
//! noises, such as typing, stay. It adds about 21 milliseconds.
use std::{collections::VecDeque, f32::consts::PI};

const SIZE: usize = 1024;
const STEP: usize = SIZE / 2;
const PITCHES: usize = STEP + 1;
/// The quietest moment of the last one to two of these counts as noise, about 1.5 seconds each.
/// It must be longer than someone holds a sound without a break.
const MEMORY: usize = 140;
/// The quietest moments of noise are quieter than the noise mostly is.
const ABOVE: f32 = 2.5;
/// What is left of the noise, a tenth. Taking out all of it sounds unnatural.
const LEFT: f32 = 0.1;

pub struct Quiet {
    window: Vec<f32>,
    turns: Vec<(f32, f32)>,
    heard: VecDeque<f32>,
    /// The second half of the last piece, to be added to the next one.
    rest: Vec<f32>,
    level: Vec<f32>,
    low: Vec<f32>,
    low_before: Vec<f32>,
    /// How much of each pitch was let through, times how loud it was against the noise.
    clear: Vec<f32>,
    count: usize,
}

impl Default for Quiet {
    fn default() -> Self {
        let turn = |i: usize| (2. * PI * i as f32 / SIZE as f32).sin_cos();
        Self {
            window: (0..SIZE)
                .map(|i| (PI * i as f32 / SIZE as f32).sin())
                .collect(),
            turns: (0..STEP).map(turn).map(|(sin, cos)| (cos, -sin)).collect(),
            heard: VecDeque::from(vec![0.; STEP]),
            rest: vec![0.; STEP],
            level: Vec::new(),
            low: vec![f32::MAX; PITCHES],
            low_before: vec![f32::MAX; PITCHES],
            clear: vec![0.; PITCHES],
            count: 0,
        }
    }
}

impl Quiet {
    /// Takes the next sound, one value of two bytes after another with the low byte first, and
    /// returns what is ready. The size may differ.
    pub fn add(&mut self, bytes: &[u8]) -> Vec<u8> {
        let (values, _) = bytes.as_chunks();
        self.heard
            .extend(values.iter().map(|two| f32::from(i16::from_le_bytes(*two))));
        let mut ready = Vec::with_capacity(bytes.len() + SIZE);
        while self.heard.len() >= SIZE {
            for value in self.piece() {
                ready.extend((value.clamp(-32768., 32767.) as i16).to_le_bytes());
            }
            self.heard.drain(..STEP);
        }
        ready
    }

    fn piece(&mut self) -> Vec<f32> {
        let mut all: Vec<(f32, f32)> = self
            .heard
            .iter()
            .zip(&self.window)
            .map(|(value, share)| (value * share, 0.))
            .collect();
        self.transform(&mut all);
        self.learn(&all);
        for pitch in 0..PITCHES {
            let noise = self.low[pitch].min(self.low_before[pitch]) * ABOVE + 1.;
            let (re, im) = all[pitch];
            let loud = (re * re + im * im) / noise;
            // Following the last piece keeps single pitches from chirping.
            let clear = 0.96 * self.clear[pitch] + 0.04 * (loud - 1.).max(0.);
            let share = (clear / (1. + clear)).max(LEFT);
            self.clear[pitch] = share * share * loud;
            all[pitch] = (re * share, im * share);
            if pitch > 0 && pitch < STEP {
                all[SIZE - pitch] = (re * share, -im * share);
            }
        }
        // Backwards is the same with the imaginary part turned around.
        all.iter_mut().for_each(|value| value.1 = -value.1);
        self.transform(&mut all);
        let part = |i: usize| all[i].0 / SIZE as f32 * self.window[i];
        let ready = (0..STEP).map(|i| self.rest[i] + part(i)).collect();
        self.rest = (STEP..SIZE).map(part).collect();
        ready
    }

    fn learn(&mut self, all: &[(f32, f32)]) {
        let loud = all[..PITCHES].iter().map(|(re, im)| re * re + im * im);
        if self.level.is_empty() {
            self.level = loud.collect();
        } else {
            let mix = |(level, loud): (&mut f32, f32)| *level = 0.85 * *level + 0.15 * loud;
            self.level.iter_mut().zip(loud).for_each(mix);
        }
        self.count += 1;
        if self.count > MEMORY {
            self.count = 0;
            self.low_before = std::mem::replace(&mut self.low, self.level.clone());
        }
        for (low, level) in self.low.iter_mut().zip(&self.level) {
            *low = low.min(*level);
        }
    }

    /// The pitches in a piece of sound.
    fn transform(&self, all: &mut [(f32, f32)]) {
        let bits = SIZE.trailing_zeros();
        for i in 0..SIZE {
            let j = i.reverse_bits() >> (usize::BITS - bits);
            if i < j {
                all.swap(i, j);
            }
        }
        let mut half = 1;
        while half < SIZE {
            for group in all.chunks_exact_mut(half * 2) {
                let (low, high) = group.split_at_mut(half);
                for (i, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let (cos, sin) = self.turns[i * (STEP / half)];
                    let (re, im) = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                    *b = (a.0 - re, a.1 - im);
                    *a = (a.0 + re, a.1 + im);
                }
            }
            half *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: usize = 48_000;

    /// Noise that is the same in every run.
    fn noise(loud: f32) -> impl FnMut() -> f32 {
        let mut state = 1u32;
        move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state as f32 / u32::MAX as f32 * 2. - 1.) * loud
        }
    }
    /// Half a second of a voice-like sound, then half a second without.
    fn voice(i: usize) -> f32 {
        if i / (RATE / 2) % 2 == 1 {
            return 0.;
        }
        let tone = |n: f32| (2. * PI * 180. * n * i as f32 / RATE as f32).sin() / n;
        (1..12).map(|n| tone(n as f32)).sum::<f32>() * 4000.
    }
    fn through(values: &[f32], piece: usize) -> Vec<f32> {
        let mut quiet = Quiet::default();
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|v| (*v as i16).to_le_bytes())
            .collect();
        let out: Vec<u8> = bytes.chunks(piece * 2).flat_map(|p| quiet.add(p)).collect();
        let (out, _) = out.as_chunks();
        // What it adds comes first.
        out.iter()
            .skip(STEP)
            .map(|two| f32::from(i16::from_le_bytes(*two)))
            .collect()
    }
    fn power(values: &[f32]) -> f32 {
        values.iter().map(|v| v * v).sum::<f32>() / values.len() as f32
    }
    fn decibels(a: f32, b: f32) -> f32 {
        10. * (a / b).log10()
    }

    #[test]
    fn steady_noise_goes_and_a_voice_stays() {
        let mut hiss = noise(600.);
        let clean: Vec<f32> = (0..RATE * 8).map(voice).collect();
        let mixed: Vec<f32> = clean.iter().map(|v| v + hiss()).collect();
        let out = through(&mixed, 480);
        // The sixth second: first the voice, then only the noise.
        let (talk, pause) = (
            RATE * 6 + 4800..RATE * 6 + 19200,
            RATE * 6 + 33600..RATE * 7 - 4800,
        );
        let gone = decibels(power(&mixed[pause.clone()]), power(&out[pause]));
        let kept = decibels(power(&out[talk.clone()]), power(&clean[talk.clone()]));
        let wrong: Vec<f32> = talk.clone().map(|i| out[i] - clean[i]).collect();
        let before: Vec<f32> = talk.map(|i| mixed[i] - clean[i]).collect();
        let better = decibels(power(&before), power(&wrong));
        println!("noise -{gone:.1} dB, voice {kept:.2} dB, during speech {better:.1} dB better");
        assert!(gone > 12., "{gone}");
        assert!(kept.abs() < 1., "{kept}");
        assert!(better > 3., "{better}");
    }

    #[test]
    fn without_noise_nothing_changes_whatever_the_pieces() {
        let clean: Vec<f32> = (0..RATE * 3).map(voice).collect();
        let out = through(&clean, 480);
        assert_eq!(out, through(&clean, 333));
        assert!(clean.len() - out.len() <= SIZE);
        let wrong: Vec<f32> = out
            .iter()
            .zip(&clean)
            .skip(RATE)
            .map(|(a, b)| a - b)
            .collect();
        assert!(decibels(power(&clean), power(&wrong)) > 25.);
        assert!(through(&[0.; RATE], 480).iter().all(|value| *value == 0.));
    }
}
