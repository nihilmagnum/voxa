/// Моно PCM, float32 little-endian.
pub struct Audio(Vec<u8>);

impl Audio {
    pub const RATE: usize = 16_000;

    pub fn from_pcm(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub(crate) fn sample_count(&self) -> usize {
        self.0.len() / size_of::<f32>()
    }

    #[cfg(feature = "vulkan")]
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub(super) fn audible_bytes(&self) -> &[u8] {
        let (frames, _) = self.0.as_chunks::<4>();
        // Цифровая тишина на краях сдвигает окна Whisper и может скрыть смену языка.
        let audible = |frame: &[u8; 4]| f32::from_le_bytes(*frame) != 0.0;
        let Some(first) = frames.iter().position(audible) else {
            return &[];
        };
        let last = frames.iter().rposition(audible).unwrap();
        frames[first..=last].as_flattened()
    }

    pub(crate) fn samples(&self) -> Vec<f32> {
        super::pcm::samples(self.audible_bytes())
    }
}

#[test]
fn only_digital_silence_at_the_edges_is_removed() {
    let pcm = [0.0, -0.0, 0.00001, 0.0, -0.01, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    assert_eq!(Audio::from_pcm(pcm).samples(), [0.00001, 0.0, -0.01]);
}
