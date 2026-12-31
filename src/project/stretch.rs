//! stand-in
pub const STEP: usize = 256;
pub fn follow(_: &[f32], _: &[f64], count: usize) -> Vec<f32> {
    vec![0.0; count * 2]
}
pub fn keep(_: &[f32], _: &[f64], count: usize) -> Vec<f32> {
    vec![0.0; count * 2]
}
