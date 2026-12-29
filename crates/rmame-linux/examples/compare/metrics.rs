use super::Target;
use anyhow::{Result, ensure};

#[derive(Default, Clone, Copy)]
pub struct Audio {
    pub power: f64,
    pub peak: f64,
    pub rails: usize,
}

#[derive(PartialEq)]
pub struct Video {
    pub hud: u32,
    pub field: u32,
    pub cells: [u8; 48],
}

impl Video {
    pub fn sample(pixels: &[u8], (w, h): (u32, u32)) -> Self {
        let mut out = Self {
            hud: 0,
            field: 0,
            cells: [0; 48],
        };
        let (w, h) = (w as usize, h as usize);
        for (cell, value) in out.cells.iter_mut().enumerate() {
            let mut hash = 0u32;
            let mut lum = 0;
            for sub in 0..16 {
                let x = ((cell % 8 * 4 + sub % 4) * 2 + 1) * w / 64;
                let y = ((cell / 8 * 4 + sub / 4) * 2 + 1) * h / 48;
                let i = (x + y * w) * 4;
                let (r, g, b) = (pixels[i] as u32, pixels[i + 1] as u32, pixels[i + 2] as u32);
                hash = hash
                    .wrapping_mul(65599)
                    .wrapping_add((r << 16) | (g << 8) | b);
                lum += 77 * r + 150 * g + 29 * b;
            }
            *value = (lum / 4096) as u8;
            let part = if hud(cell) {
                &mut out.hud
            } else {
                &mut out.field
            };
            *part = part.wrapping_mul(65599).wrapping_add(hash);
        }
        out
    }
}

fn hud(cell: usize) -> bool {
    !(8..40).contains(&cell)
}

#[derive(Default)]
pub struct Trace {
    pub period: f64,
    pub video: Vec<Video>,
    pub audio: Vec<Audio>,
}

fn db(power: f64) -> f64 {
    10.0 * power.max(1e-12).log10()
}

fn percent(count: usize, total: usize) -> f64 {
    100.0 * count as f64 / total as f64
}

fn audio_summary(bins: &[Audio]) -> String {
    let power = bins.iter().map(|a| a.power).sum::<f64>() / bins.len() as f64;
    let peak = bins.iter().map(|a| a.peak).fold(0.0, f64::max);
    let rails = bins.iter().map(|a| a.rails).sum::<usize>();
    let active = percent(bins.iter().filter(|a| a.power >= 1e-6).count(), bins.len());
    let onset = bins
        .iter()
        .position(|a| a.power >= 1e-6)
        .map_or(-1, |i| i as i64 * 20);
    format!(
        "{:.2}\t{:.2}\t{rails}\t{active:.2}\t{onset}",
        db(power),
        db(peak * peak)
    )
}

// Bounded envelope alignment; no waveform is retained. The lag sign denotes
// the later engine (positive when RMAME lags MAME).
fn correlation(a: &[Audio], b: &[Audio], lag: isize) -> Option<f64> {
    let left = &a[lag.max(0) as usize..];
    let right = &b[(-lag).max(0) as usize..];
    let n = left.len().min(right.len()) as f64;
    let (mut x, mut y, mut xx, mut yy, mut xy) = (0., 0., 0., 0., 0.);
    for (l, r) in left.iter().zip(right) {
        let u = db(l.power).max(-60.0);
        let v = db(r.power).max(-60.0);
        x += u;
        y += v;
        xx += u * u;
        yy += v * v;
        xy += u * v;
    }
    let vx = n * xx - x * x;
    let vy = n * yy - y * y;
    if vx < 1e-6 || vy < 1e-6 {
        return None;
    }
    Some(((n * xy - x * y) / (vx * vy).sqrt()).clamp(-1.0, 1.0))
}

fn alignment(r: &[Audio], m: &[Audio]) -> String {
    let Some(corr) = correlation(r, m, 0) else {
        return "NA\tNA\tNA".into();
    };
    let mut best = (corr, 0);
    if r.len() >= 50 {
        for lag in -10..=10 {
            if let Some(c) = correlation(r, m, lag)
                && c > best.0
            {
                best = (c, lag * 20);
            }
        }
    }
    format!("{corr:.3}\t{:.3}\t{}", best.0, best.1)
}

fn motion(v: &[Video]) -> f64 {
    percent(
        v.windows(2).filter(|w| w[0].field != w[1].field).count(),
        v.len() - 1,
    )
}

fn visual(r: &[Video], m: &[Video]) -> String {
    let mut error = [0usize; 2];
    let mut matches = [0usize; 2];
    for (a, b) in r.iter().zip(m) {
        matches[0] += usize::from(a.hud == b.hud);
        matches[1] += usize::from(a.field == b.field);
        for (cell, (&x, &y)) in a.cells.iter().zip(&b.cells).enumerate() {
            error[usize::from(!hud(cell))] += x.abs_diff(y) as usize;
        }
    }
    let n = r.len();
    format!(
        "{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}",
        motion(r),
        motion(m),
        percent(matches[0], n),
        percent(matches[1], n),
        error[0] as f64 / (n * 16) as f64,
        error[1] as f64 / (n * 32) as f64
    )
}

fn effect(trace: &Trace, base: &Trace, video: usize, audio: usize) -> String {
    let before = trace.video[..video]
        .iter()
        .zip(&base.video)
        .filter(|(a, b)| a != b)
        .count();
    let after = &trace.video[video..];
    let changed = after
        .iter()
        .zip(&base.video[video..])
        .filter(|(a, b)| a.field != b.field)
        .count();
    let end = trace.audio.len().min(base.audio.len());
    let sound = trace.audio[audio..end]
        .iter()
        .zip(&base.audio[audio..end])
        .filter(|(a, b)| (db(a.power).max(-60.0) - db(b.power).max(-60.0)).abs() >= 1.)
        .count();
    format!(
        "{before}\t{:.2}\t{:.2}",
        percent(changed, after.len()),
        percent(sound, end - audio)
    )
}

pub const HEADER: &str = concat!(
    "set\tphase\tfirst_frame\tlast_frame\tprobes\tbins",
    "\tr_motion\tm_motion\thud_match\tfield_match\thud_mae\tfield_mae",
    "\tr_rms_db\tr_peak_db\tr_rails\tr_active\tr_onset_ms",
    "\tm_rms_db\tm_peak_db\tm_rails\tm_active\tm_onset_ms",
    "\tenv_corr\tbest_corr\tlag_ms",
    "\tr_pre_diff\tr_input_field\tr_input_audio",
    "\tm_pre_diff\tm_input_field\tm_input_audio"
);

pub fn report(
    target: &Target<'_>,
    r: Trace,
    m: Trace,
    base: Option<(Trace, Trace)>,
    windows: bool,
) -> Result<()> {
    let p = target.plan;
    let drift = (r.period - m.period) * p.frames as f64;
    ensure!(
        drift.abs() < 0.020,
        "frame clocks differ: RMAME {:.8}, MAME {:.8}",
        r.period,
        m.period
    );
    if drift.abs() >= 0.001 {
        eprintln!(
            "{}: cumulative RMAME minus MAME clock drift {:+.3} ms",
            target.name,
            drift * 1000.
        );
    }
    let vstart = |n: usize| (n - 1) / p.stride;
    let astart = |n: usize| {
        (((n - 1) as f64 * m.period / 0.020).ceil() as usize)
            .min(m.audio.len())
            .min(r.audio.len())
    };
    let branch = if let Some((rb, mb)) = base.as_ref() {
        let (v, a) = (vstart(p.split), astart(p.split));
        format!("{}\t{}", effect(&r, rb, v, a), effect(&m, mb, v, a))
    } else {
        "NA\tNA\tNA\tNA\tNA\tNA".into()
    };
    let windows_by_board = if p.cv1000 {
        [
            ("boot", 1, 240),
            ("switches", 240, 330),
            ("setup", 330, p.split),
            ("play", p.split, p.frames + 1),
        ]
    } else {
        [
            ("boot", 1, p.coin),
            ("credit", p.coin, p.start),
            ("start", p.start, p.split),
            ("play", p.split, p.frames + 1),
        ]
    };
    for (phase, first, end) in windows_by_board {
        if phase != "play" && !windows {
            continue;
        }
        let (v, a) = (vstart(first)..vstart(end), astart(first)..astart(end));
        if v.len() < 2 || a.len() < 2 {
            continue;
        }
        let screen = visual(&r.video[v.clone()], &m.video[v.clone()]);
        let (ra, ma) = (&r.audio[a.clone()], &m.audio[a.clone()]);
        let control = if phase == "play" {
            &branch
        } else {
            "NA\tNA\tNA\tNA\tNA\tNA"
        };
        println!(
            "{}\t{phase}\t{first}\t{}\t{}\t{}\t{screen}\t{}\t{}\t{}\t{control}",
            target.name,
            end - 1,
            v.len(),
            a.len(),
            audio_summary(ra),
            audio_summary(ma),
            alignment(ra, ma)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_red_raster_and_hud_only_changes() {
        let mut red = [255, 0, 0, 255u8].repeat(320 * 224);
        let first = Video::sample(&red, (320, 224));
        assert_eq!(first.cells, [76; 48]);
        red[..320 * 32 * 4].fill(0);
        let second = Video::sample(&red, (320, 224));
        assert_ne!(first.hud, second.hud);
        assert_eq!(first.field, second.field);
    }

    #[test]
    fn silence_has_no_correlation_or_onset() {
        let quiet = [Audio::default(); 100];
        assert_eq!(alignment(&quiet, &quiet), "NA\tNA\tNA");
        assert_eq!(audio_summary(&quiet), "-120.00\t-120.00\t0\t0.00\t-1");
    }

    #[test]
    fn known_power_lag_and_floor() {
        let mut early = [Audio::default(); 100];
        early[12].power = 0.01;
        early[35].power = 0.25;
        let mut late = [Audio::default(); 100];
        late[4..].copy_from_slice(&early[..96]);
        assert!(alignment(&late, &early).ends_with("\t1.000\t80"));
        assert!(alignment(&early, &late).ends_with("\t1.000\t-80"));
        assert!((db(0.01) + 20.0).abs() < 1e-6);
    }
}
