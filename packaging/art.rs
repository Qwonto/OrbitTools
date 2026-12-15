//! Procedural, per-app artwork. A tiny orthographic renderer runs only at build time.
use std::f32::consts::TAU;
pub const W: usize = 680;
pub const H: usize = 182;
type Color = [f32; 3];
fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}
fn scale(a: Color, t: f32) -> Color {
    a.map(|c| c * t)
}
fn add(a: Color, b: Color) -> Color {
    std::array::from_fn(|i| a[i] + b[i])
}
fn env(nx: f32, ny: f32, nz: f32, t: Color) -> Color {
    let rx = 2. * nx * nz;
    let ry = 2. * ny * nz;
    let rz = 2. * nz * nz - 1.;
    let horizon = ry + 0.38 * rx + 0.18 * (5. * rx + rz).sin();
    let env = 0.11
        + 0.75 * (-38. * (horizon + 0.42).powi(2)).exp()
        + 0.48 * (-30. * (horizon - 0.65).powi(2)).exp()
        + 0.57 * (-130. * (horizon - 0.19).powi(2)).exp();
    let lamp = (-42. * ((rx + 0.36).powi(2) + (ry + 0.85).powi(2))).exp();
    let ambient = mix(
        [38., 42., 58.],
        t,
        (0.46 * rx + 0.38 * ry + 0.56).clamp(0., 1.),
    );
    let silver = mix(ambient, [248., 253., 255.], 0.49);
    let coat = add(
        scale(silver, env),
        scale(t, 0.07 + 0.24 * (rx + 0.5).clamp(0., 1.)),
    );
    mix(
        add(coat, [176. * lamp; 3]),
        [251., 253., 255.],
        (1. - nz).powi(5) * 0.84,
    )
}

struct Scene {
    w: usize,
    h: usize,
    c: Vec<Color>,
    z: Vec<f32>,
}
impl Scene {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            c: vec![[0.; 3]; w * h],
            z: vec![-500.; w * h],
        }
    }
    fn ball(&mut self, cx: f32, cy: f32, cz: f32, r: f32, t: Color) {
        for y in ((cy - r).max(0.) as usize)..((cy + r + 1.).min(self.h as f32) as usize) {
            for x in ((cx - r).max(0.) as usize)..((cx + r + 1.).min(self.w as f32) as usize) {
                let nx = (x as f32 - cx) / r;
                let ny = (y as f32 - cy) / r;
                let l = nx * nx + ny * ny;
                if l > 1. {
                    continue;
                }
                let nz = (1. - l).sqrt();
                let i = y * self.w + x;
                let z = cz + r * nz;
                if z > self.z[i] {
                    self.z[i] = z;
                    self.c[i] = env(nx, ny, nz, t);
                }
            }
        }
    }
}
pub fn render(
    index: usize,
    color: [u8; 3],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    k: f32,
) -> Vec<u8> {
    let s = 2;
    let mut scene = Scene::new(w * s, h * s);
    let t = color.map(|v| f32::from(v) * 0.89);
    for y in 0..scene.h {
        for x in 0..scene.w {
            let dx = (x as f32 / s as f32 - cx) / k;
            let dy = (y as f32 / s as f32 - cy) / k;
            let r = (dx * dx + dy * dy).sqrt();
            let glow = (-0.000105 * (dx * dx + 1.15 * dy * dy)).exp();
            let contour = (((r + dy * 0.15 + dx * 0.12) * 0.24).sin() * 0.5 + 0.5).powi(40);
            let sheen = (-0.0005 * (dy + 0.34 * dx + 36.).powi(2)).exp();
            let mut c = add(
                [14., 17., 24.],
                scale(t, glow * (0.14 + 0.046 * contour + 0.19 * sheen)),
            );
            let fade = ((h * s - y) as f32 / 50.).clamp(0., 1.);
            c = mix([16., 19., 26.], c, fade);
            scene.c[y * scene.w + x] = c;
        }
    }
    let dk = k * s as f32;
    let mut orb = |x: f32, y: f32, z: f32, r: f32, color: Color| {
        scene.ball(
            cx * s as f32 + dk * x,
            cy * s as f32 + dk * y,
            dk * z,
            r * dk,
            color,
        );
    };
    let silver = [177., 189., 212.];
    // Distinct glyphs, evaluated into a bitmap only while building the installer.
    let count = 830;
    for i in 0..count {
        let f = i as f32 / count as f32;
        let a = f * TAU;
        let (sin, cos) = a.sin_cos();
        let shade = mix(t, silver, 0.44 + 0.34 * (a + 0.37).cos());
        match index % 13 {
            0 => {
                // Two crossed rows.
                let x = 68. * cos;
                let y = 33. * (2. * a).sin();
                orb(
                    0.94 * x + 0.34 * y,
                    0.94 * y - 0.34 * x,
                    37. * sin,
                    13. + 4. * (a + 0.8).cos(),
                    shade,
                );
            }
            1 => {
                // Lens and iris blades.
                orb(67. * cos, 55. * sin, 2. * sin, 7.5, shade);
                if i < 6 {
                    let b = i as f32 * TAU / 6.;
                    orb(39. * b.cos(), 33. * b.sin(), 3., 12., t);
                }
                if i == 0 {
                    orb(0., 0., 0., 21., silver);
                }
            }
            2 => {
                // Interlocking pair of type counters.
                orb(
                    -27. + 39. * cos,
                    -5. + 44. * sin,
                    21. * cos,
                    11. + 2. * sin,
                    shade,
                );
                orb(30. + 39. * cos, 6. + 44. * sin, -21. * sin, 10., t);
            }
            3 => {
                // Stacked files.
                for j in -1..=1 {
                    let x = 65. * cos.signum() * cos.abs().powf(0.62);
                    let y = 21. * sin.signum() * sin.abs().powf(0.62) + j as f32 * 25.;
                    orb(
                        0.985 * x + 0.17 * y,
                        0.985 * y - 0.17 * x,
                        32. * sin - j as f32 * 4.,
                        8.,
                        if j == 0 { silver } else { t },
                    );
                }
            }
            4 => {
                // World clock.
                if i == 0 {
                    orb(0., 0., 0., 51., t);
                }
                orb(80. * cos, 20. * sin - 30. * cos, 80. * sin, 5., silver);
                orb(
                    40. * cos - 20. * sin,
                    46. * sin + 26. * cos,
                    60. * cos,
                    3.8,
                    t,
                );
                if i == count / 5 {
                    orb(62., -24., 64., 8., t);
                }
            }
            5 => {
                // The split: three parts with generous gaps.
                let x = 56. * cos;
                let y = 48. * sin;
                if (f * 3.).fract() < 0.85 {
                    orb(
                        x,
                        y,
                        9. * (3. * a).sin(),
                        14.,
                        if f < 0.333 { silver } else { t },
                    );
                }
                if i == 0 {
                    orb(0., 0., 0., 19., shade);
                }
            }
            6 => {
                // A bent # ruler.
                let along = -58. + 116. * f;
                for u in [-1., 1.] {
                    let x = u * 23. + 6. * cos - 0.24 * along;
                    orb(x, along, 11. * sin, 8., shade);
                    orb(along * 1.12, u * 22. - 0.08 * along, 10. * cos, 8., t);
                }
            }
            7 => {
                // A sinuous sheet.
                for y in [-31., 0., 31.] {
                    let x = 128. * f - 64.;
                    let yy = y - 12. * sin;
                    orb(
                        x + 0.2 * yy,
                        yy - 0.13 * x,
                        22. * cos,
                        9. + 2. * sin,
                        if y == 0. { silver } else { t },
                    );
                }
            }
            8 => {
                // Staggered lines of subtitles.
                for y in [-27., 4., 35.] {
                    let x = 124. * f - 62. - y * 0.57;
                    if f > 0.38 || f < 0.24 || y > 0. {
                        orb(
                            x,
                            y - x * 0.24,
                            10. * sin,
                            9. + 0.7 * cos,
                            if y == 4. { silver } else { t },
                        );
                    }
                }
            }
            10 => {
                // Three corners of a media playhead, circled by chapter points.
                let a = [(-21., -35.), (39., 0.), (-21., 35.)];
                let j = ((f * 3.) as usize).min(2);
                let d = (f * 3.).fract();
                let (x, y) = a[j];
                let (u, v) = a[(j + 1) % 3];
                orb(x + (u - x) * d, y + (v - y) * d, 6. * sin, 8., shade);
                if (f * 6.).fract() < 0.84 {
                    orb(66. * cos, 58. * sin, 8. * cos, 4., t);
                }
            }
            11 => {
                // Separate staggered lengths.
                for row in -1..=1 {
                    let x = 119. * f - 59.;
                    let y = row as f32 * 33.;
                    if (x + 25. * row as f32).abs() > 10. {
                        orb(
                            x + 0.38 * y,
                            y - 0.31 * x,
                            0.,
                            10.,
                            if x + 25. * row as f32 > 0. { t } else { silver },
                        );
                    }
                }
            }
            12 => {
                // Two verification rays.
                for sign in [-1., 1.] {
                    let (x, y) = if f < 0.36 {
                        (-65. + 118. * f, -23. + 110. * f)
                    } else {
                        (-22. + 116. * (f - 0.36), 16. - 84. * (f - 0.36))
                    };
                    orb(
                        x + 6. * sign,
                        y + 18. * sign,
                        16. * sin,
                        10.,
                        if sign < 0. { silver } else { t },
                    );
                }
            }
            _ => {
                // Linked anchor.
                let x = 46. * cos;
                let y = 25. * sin;
                orb(
                    -19. + x + 0.52 * y,
                    12. + y - 0.53 * x,
                    30. * sin,
                    10.,
                    shade,
                );
                orb(25. + x + 0.52 * y, -15. + y - 0.53 * x, 30. * sin, 10., t);
            }
        }
    }
    let mut buf = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut total = [0.; 3];
            for dy in 0..s {
                for dx in 0..s {
                    total = add(total, scene.c[(y * s + dy) * scene.w + x * s + dx]);
                }
            }
            let [r, g, b] =
                scale(total, 1. / (s * s) as f32).map(|v| v.round().clamp(0., 255.) as u8);
            buf.extend_from_slice(&[b, g, r, 255]);
        }
    }
    buf
}
pub fn icon(index: usize, color: [u8; 3]) -> Vec<u8> {
    let size = 64;
    let buf = render(index, color, size, size, 31., 31., 0.35);
    let mask_len = size * size / 8;
    let mut out = vec![0, 0, 1, 0, 1, 0, size as u8, size as u8, 0, 0, 1, 0, 32, 0];
    out.extend_from_slice(&((40 + buf.len() + mask_len) as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    for x in [
        40,
        size as u32,
        2 * size as u32,
        (32 << 16) | 1,
        0,
        buf.len() as u32,
        0,
        0,
        0,
        0,
    ] {
        out.extend_from_slice(&x.to_le_bytes());
    }
    for row in buf.chunks_exact(4 * size).rev() {
        out.extend_from_slice(row);
    }
    out.resize(out.len() + mask_len, 0);
    out
}
