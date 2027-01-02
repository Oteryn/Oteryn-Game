//! Offline score shared by the standalone launcher and the game’s title screen.
use rodio::{Decoder, Source, buffer::SamplesBuffer};
use std::io::Cursor;

const SCORE: &[u8] = include_bytes!("assets/most-na-szlaku.ogg");

pub(crate) fn loop_buffer() -> Result<SamplesBuffer, rodio::decoder::DecoderError> {
    let source = Decoder::builder()
        .with_data(Cursor::new(SCORE))
        .with_byte_len(SCORE.len() as u64)
        .with_hint("ogg")
        .with_gapless(true)
        .build()?;
    let channels = source.channels();
    let rate = source.sample_rate();
    let mut samples: Vec<_> = source.collect();
    // Carry the opening slope over the boundary. Spread the small codec offset
    // over the last 5 ms, leaving the timing and all 24 bars intact.
    let stride = usize::from(channels);
    let frames = samples.len() / stride;
    let ramp = (rate as usize / 200).min(frames.saturating_sub(2));
    if ramp >= 2 {
        for channel in 0..stride {
            let last = (frames - 1) * stride + channel;
            let correction = 2. * samples[channel] - samples[stride + channel] - samples[last];
            for i in 0..ramp {
                let t = i as f32 / (ramp - 1) as f32;
                samples[(frames - ramp + i) * stride + channel] +=
                    correction * (0.5 - 0.5 * (std::f32::consts::PI * t).cos());
            }
        }
    }
    Ok(SamplesBuffer::new(channels, rate, samples))
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    #[test]
    fn score_repeats_at_its_original_tempo_without_a_boundary_click()
    -> Result<(), Box<dyn std::error::Error>> {
        let buffer = loop_buffer()?;
        assert_eq!(buffer.channels(), 2);
        let duration = buffer
            .total_duration()
            .ok_or("missing duration")?
            .as_secs_f32();
        assert!((duration - 43.2).abs() < 0.03);
        let samples: Vec<_> = buffer.collect();
        for ch in 0..2 {
            let continuation = 2. * samples[ch] - samples[2 + ch];
            assert!((samples[samples.len() - 2 + ch] - continuation).abs() < 1e-6);
        }
        Ok(())
    }
}
