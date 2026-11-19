//! Waveform bars of a voice message: one value per bucket, normalized so that the loudest
//! bucket is 1. Silence gives zeros.

/// Splits `samples` into `len` buckets (fewer when there are fewer samples) and returns the RMS
/// of each bucket, divided by the loudest bucket and clamped to `0..=1`.
/// Empty input or `len == 0` gives an empty vector.
///
/// Used for received voice clips that carry no waveform: decode the file, then call
/// `waveform(&pcm.samples, WAVEFORM_LEN)`.
pub fn waveform(samples: &[f32], len: usize) -> Vec<f32> {
    let buckets = len.min(samples.len());
    let values = (0..buckets)
        .map(|index| {
            let (start, end) = bounds(samples.len(), buckets, index);
            rms(&samples[start..end])
        })
        .collect();
    normalize(values)
}

/// `len` bars from the per-frame RMS levels of a recording: each bar is the maximum of its
/// frames, and a frame is repeated when there are fewer frames than bars. Normalized like
/// `waveform`.
pub(crate) fn bars_from_levels(levels: &[f32], len: usize) -> Vec<f32> {
    if levels.is_empty() {
        return Vec::new();
    }
    let values = (0..len)
        .map(|index| {
            let (start, end) = bounds(levels.len(), len, index);
            levels[start..end].iter().copied().fold(0.0_f32, f32::max)
        })
        .collect();
    normalize(values)
}

/// Root mean square of `samples`; non-finite samples count as silence. Empty input gives 0.
pub(crate) fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples
        .iter()
        .map(|&sample| {
            let sample = f64::from(sample);
            if sample.is_finite() {
                sample * sample
            } else {
                0.0
            }
        })
        .sum();
    (sum / samples.len() as f64).sqrt() as f32
}

/// Range `start..end` of the `index`-th of `buckets` buckets over `count` items. Every bucket
/// holds at least one item when `buckets <= count`, and the item of a bucket repeats when
/// `buckets > count`.
fn bounds(count: usize, buckets: usize, index: usize) -> (usize, usize) {
    let start = index * count / buckets;
    let end = ((index + 1) * count / buckets).max(start + 1).min(count);
    (start, end)
}

/// Divides by the largest value and clamps to `0..=1`. All zeros stay zeros.
fn normalize(mut values: Vec<f32>) -> Vec<f32> {
    let max = values.iter().copied().fold(0.0_f32, f32::max);
    for value in &mut values {
        *value = if max > 0.0 {
            (*value / max).clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_normalizes_and_buckets() {
        let mut samples = vec![0.5_f32; 4];
        samples.extend(vec![0.25_f32; 4]);
        let bars = waveform(&samples, 2);
        assert_eq!(bars.len(), 2);
        assert!((bars[0] - 1.0).abs() < 1e-6);
        assert!((bars[1] - 0.5).abs() < 1e-6);

        // Fewer samples than buckets: one bucket per sample.
        let short = waveform(&[0.2, -0.2], 10);
        assert_eq!(short, vec![1.0, 1.0]);

        // Long input: exactly `len` bars, all within 0..=1, the loudest at 1.
        let long: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.01).sin()).collect();
        let bars = waveform(&long, 100);
        assert_eq!(bars.len(), 100);
        assert!(bars.iter().all(|v| (0.0..=1.0).contains(v)));
        let max = bars.iter().copied().fold(0.0_f32, f32::max);
        assert!((max - 1.0).abs() < 1e-6);

        assert!(waveform(&[], 100).is_empty());
        assert!(waveform(&[0.5], 0).is_empty());
    }

    #[test]
    fn waveform_silence_is_zero() {
        assert_eq!(waveform(&[0.0; 500], 50), vec![0.0; 50]);
        assert_eq!(bars_from_levels(&[0.0; 3], 100), vec![0.0; 100]);
    }
}
