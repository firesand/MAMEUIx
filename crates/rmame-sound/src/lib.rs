mod fm;
pub mod oki6295;
pub mod qsound;
mod state;
pub mod ym2151;
pub mod ym2610;

#[cfg(test)]
mod state_tests;

pub use oki6295::Oki6295;
pub use qsound::QSound;
pub use ym2151::Ym2151;
pub use ym2610::Ym2610;

use std::sync::LazyLock;

/// Precomputed 1024-entry sine wave table in signed `[-1.0, 1.0]` for fast 4-operator FM synthesis.
pub(crate) static SINE_TABLE: LazyLock<[f32; 1024]> = LazyLock::new(|| {
    let mut t = [0.0f32; 1024];
    for (i, slot) in t.iter_mut().enumerate() {
        let angle = (i as f32 / 1024.0) * std::f32::consts::TAU;
        *slot = angle.sin();
    }
    t
});

#[inline]
pub(crate) fn fm_sin(phase_0_to_1: f32, pm_radians_norm: f32) -> f32 {
    let total = (phase_0_to_1 + pm_radians_norm).rem_euclid(1.0);
    let idx = ((total * 1024.0) as usize) & 1023;
    SINE_TABLE[idx]
}

/// Evaluate standard Yamaha 4-operator connection algorithm (`0..=7`).
/// Operators are ordered `[M1 (op0), M2 (op1), C1 (op2), C2 (op3)]` in hardware register layout,
/// here passed logically as `(op1, op2, op3, op4)` phases & envelope levels.
#[inline]
pub(crate) fn eval_4op_algorithm(
    alg: u8,
    [p1, p2, p3, p4]: [f32; 4],
    [e1, e2, e3, e4]: [f32; 4],
    fb_mod: f32,
) -> (f32, f32) {
    let o1 = fm_sin(p1, fb_mod) * e1;
    // Scale modulation index into normalized cycles (~0.65 peak rad/2pi for punchy arcade FM timbre)
    const M: f32 = 0.65;
    let out = match alg & 7 {
        0 => {
            // 1 -> 2 -> 3 -> 4
            let o2 = fm_sin(p2, o1 * M) * e2;
            let o3 = fm_sin(p3, o2 * M) * e3;
            fm_sin(p4, o3 * M) * e4
        }
        1 => {
            // (1 + 2) -> 3 -> 4
            let o2 = fm_sin(p2, 0.0) * e2;
            let o3 = fm_sin(p3, (o1 + o2) * M) * e3;
            fm_sin(p4, o3 * M) * e4
        }
        2 => {
            // (1 + (2 -> 3)) -> 4
            let o2 = fm_sin(p2, 0.0) * e2;
            let o3 = fm_sin(p3, o2 * M) * e3;
            fm_sin(p4, (o1 + o3) * M) * e4
        }
        3 => {
            // ((1 -> 2) + 3) -> 4
            let o2 = fm_sin(p2, o1 * M) * e2;
            let o3 = fm_sin(p3, 0.0) * e3;
            fm_sin(p4, (o2 + o3) * M) * e4
        }
        4 => {
            // (1 -> 2) + (3 -> 4)
            let o2 = fm_sin(p2, o1 * M) * e2;
            let o3 = fm_sin(p3, 0.0) * e3;
            let o4 = fm_sin(p4, o3 * M) * e4;
            (o2 + o4) * 0.5
        }
        5 => {
            // 1 -> (2 + 3 + 4)
            let o2 = fm_sin(p2, o1 * M) * e2;
            let o3 = fm_sin(p3, o1 * M) * e3;
            let o4 = fm_sin(p4, o1 * M) * e4;
            (o2 + o3 + o4) * (1.0 / 3.0)
        }
        6 => {
            // (1 -> 2) + 3 + 4
            let o2 = fm_sin(p2, o1 * M) * e2;
            let o3 = fm_sin(p3, 0.0) * e3;
            let o4 = fm_sin(p4, 0.0) * e4;
            (o2 + o3 + o4) * (1.0 / 3.0)
        }
        _ => {
            // 1 + 2 + 3 + 4 (pure additive)
            let o2 = fm_sin(p2, 0.0) * e2;
            let o3 = fm_sin(p3, 0.0) * e3;
            let o4 = fm_sin(p4, 0.0) * e4;
            (o1 + o2 + o3 + o4) * 0.25
        }
    };
    (out, o1)
}
