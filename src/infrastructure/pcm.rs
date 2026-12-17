pub fn samples(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|frame| f32::from_le_bytes(*frame))
        .collect()
}
