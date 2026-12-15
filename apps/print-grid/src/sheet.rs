use std::fmt::Write;

#[derive(Clone, Copy, Default)]
pub enum Paper {
    #[default]
    A4,
    A3,
    Letter,
    Legal,
}

impl Paper {
    fn size(self) -> (&'static str, f64, f64) {
        match self {
            Self::A4 => ("A4", 210., 297.),
            Self::A3 => ("A3", 297., 420.),
            Self::Letter => ("LETTER", 215.9, 279.4),
            Self::Legal => ("LEGAL", 215.9, 355.6),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub enum Ink {
    #[default]
    Blue,
    Graphite,
    Plum,
}

impl Ink {
    fn colors(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Blue => ("#17436e", "#659ac1", "#bad2e6"),
            Self::Graphite => ("#26313b", "#82909c", "#c1cbd2"),
            Self::Plum => ("#672e62", "#b186af", "#e0c3dc"),
        }
    }
}

pub struct Config {
    pub paper: Paper,
    pub landscape: bool,
    pub grid: f64,
    pub major: u32,
    pub margin: f64,
    pub measured_x: f64,
    pub measured_y: f64,
    pub label: String,
    pub dots: bool,
    pub ink: Ink,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            paper: Paper::A4,
            landscape: false,
            grid: 5.,
            major: 5,
            margin: 12.,
            measured_x: 100.,
            measured_y: 100.,
            label: String::new(),
            dots: false,
            ink: Ink::Blue,
        }
    }
}

struct Axis {
    start: f64,
    step: f64,
    cells: u32,
    reference: f64,
}

impl Axis {
    fn fit(origin: f64, span: f64, nominal: f64, measured: f64) -> Self {
        let factor = 100. / measured;
        let step = nominal * factor;
        let reference = 100. * factor;
        // A small epsilon only compensates for division near exact cell boundaries.
        let cells = (span / step + 1e-9).floor() as u32;
        let occupied = (cells as f64 * step).max(reference);
        Self {
            start: origin + (span - occupied) / 2.,
            step,
            cells,
            reference,
        }
    }
    fn length(&self) -> f64 {
        self.step * self.cells as f64
    }
    fn at(&self, n: u32) -> f64 {
        self.start + self.step * n as f64
    }
}

fn escape_xml(label: &str) -> String {
    label
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn lines(out: &mut String, x: &Axis, y: &Axis, every: u32, major: &str, minor: &str) {
    for (heavy, color, weight) in [(false, minor, 0.12), (true, major, 0.23)] {
        let mut d = String::new();
        for n in 0..=x.cells {
            if (n % every == 0 || n == x.cells) == heavy {
                write!(d, "M{:.5} {:.5}V{:.5}", x.at(n), y.start, y.at(y.cells)).unwrap();
            }
        }
        for n in 0..=y.cells {
            if (n % every == 0 || n == y.cells) == heavy {
                write!(d, "M{:.5} {:.5}H{:.5}", x.start, y.at(n), x.at(x.cells)).unwrap();
            }
        }
        if !d.is_empty() {
            writeln!(
                out,
                r#"<path stroke="{color}" stroke-width="{weight}" fill="none" d="{d}"/>"#
            )
            .unwrap();
        }
    }
}

fn dots(out: &mut String, x: &Axis, y: &Axis, every: u32, dark: &str, major: &str) {
    // Self-contained tiles keep even a 1 mm A3 grid small. Each circle is wholly
    // inside its tile and the fill extends just far enough for the final points.
    for (id, ratio, color, radius) in [
        ("point", 1., major, 0.19),
        ("origin", every as f64, dark, 0.31),
    ] {
        let (sx, sy) = (x.step * ratio, y.step * ratio);
        writeln!(out,r#"<defs><pattern id="{id}" patternUnits="userSpaceOnUse" x="{:.5}" y="{:.5}" width="{sx:.5}" height="{sy:.5}"><circle cx="{:.5}" cy="{:.5}" r="{radius}" fill="{color}"/></pattern></defs>"#,
            x.start-sx/2.,y.start-sy/2.,sx/2.,sy/2.).unwrap();
        writeln!(
            out,
            r#"<rect x="{:.5}" y="{:.5}" width="{:.5}" height="{:.5}" fill="url(#{id})"/>"#,
            x.start - 0.36,
            y.start - 0.36,
            x.length() + 0.72,
            y.length() + 0.72
        )
        .unwrap();
    }
}

fn rulers(out: &mut String, x: &Axis, y: &Axis, color: &str) {
    let (a, b) = (x.start, y.start);
    let mut ticks = String::new();
    for i in 0..=10 {
        let length = match i {
            0 | 10 => 1.65,
            5 => 1.2,
            _ => 0.65,
        };
        let off = i as f64 / 10.;
        write!(
            ticks,
            "M{:.5} {:.5}v{:.5}M{:.5} {:.5}h{:.5}",
            a + x.reference * off,
            b - 3.5 - length,
            2. * length,
            a - 3.5 - length,
            b + y.reference * off,
            2. * length
        )
        .unwrap();
    }
    writeln!(
        out,
        r#"<g stroke="{color}" stroke-width="0.22" fill="none">
<path id="x-100mm" d="M{a:.5} {:.5}h{:.5}"/>
<path id="y-100mm" d="M{:.5} {b:.5}v{:.5}"/>
<path d="{ticks}"/>
</g>
<g text-anchor="middle" font-size="2.8" letter-spacing="0.32">
<text x="{:.5}" y="{:.5}">X · 100 mm</text>
<text transform="translate({:.5} {:.5}) rotate(-90)">Y · 100 mm</text>
</g>"#,
        b - 3.5,
        x.reference,
        a - 3.5,
        y.reference,
        a + x.reference / 2.,
        b - 6.5,
        a - 6.5,
        b + y.reference / 2.
    )
    .unwrap();
}

pub fn svg(c: &Config) -> String {
    let (name, mut w, mut h) = c.paper.size();
    if c.landscape {
        std::mem::swap(&mut w, &mut h);
    }
    let m = c.margin;
    let x = Axis::fit(m + 11., w - 2. * m - 11., c.grid, c.measured_x);
    let y = Axis::fit(m + 24., h - 2. * m - 34., c.grid, c.measured_y);
    let (dark, major, minor) = c.ink.colors();
    let kind = if c.dots { "DOTS" } else { "LINES" };
    let title = if c.label.is_empty() {
        (if c.dots { "Dot grid" } else { "Graph paper" }).into()
    } else {
        escape_xml(&c.label)
    };
    let mut out = String::with_capacity(6400);
    writeln!(out, r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}" lang="en">
<title>{title} / {name} / {} mm</title>
<desc>Grid with independently compensated 100 mm X and Y rulers. Print at actual size.</desc>
<rect width="{w}" height="{h}" fill="#ffffff"/>
<g fill="{dark}" font-family="Arial, Helvetica, sans-serif">
<rect x="{m}" y="{m}" width="5.8" height="2.6" rx="0.55"/>
<text x="{:.5}" y="{:.5}" font-size="2.7" letter-spacing="0.55" font-weight="bold">ORBIT / PRINT GRID</text>
<text x="{m}" y="{:.5}" font-size="4.65" font-weight="bold">{title}</text>
<g text-anchor="end">
<text x="{:.5}" y="{:.5}" font-size="2.7" letter-spacing="0.5">{name} / {kind}</text>
<text x="{:.5}" y="{:.5}" font-size="3.15" font-weight="bold">{} mm  ·  {} × {} cells</text>
</g>
<path d="M{m} {:.5}H{:.5}" stroke="{major}" stroke-width="0.22"/>"##,
        c.grid,m+8.,m+2.35,m+9.4,w-m,m+2.35,w-m,m+9.4,c.grid,x.cells,y.cells,m+12.,w-m).unwrap();
    rulers(&mut out, &x, &y, dark);
    if c.dots {
        dots(&mut out, &x, &y, c.major, dark, major);
    } else {
        lines(&mut out, &x, &y, c.major, major, minor);
    }
    writeln!(
        out,
        r#"<g font-size="2.7">
<text x="{m}" y="{:.5}" font-weight="bold" letter-spacing="0.24">PRINT 100% / NO FIT</text>
<text x="{:.5}" y="{:.5}" text-anchor="end">Every {}  ·  X ×{:.4}  ·  Y ×{:.4}</text>
</g>
</g>
</svg>"#,
        h - m - 0.7,
        w - m,
        h - m - 0.7,
        c.major,
        100. / c.measured_x,
        100. / c.measured_y
    )
    .unwrap();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calibration_never_changes_the_paper_size() {
        let c = Config {
            paper: Paper::Letter,
            landscape: true,
            measured_x: 96.,
            measured_y: 104.,
            ..Config::default()
        };
        let s = svg(&c);
        assert!(s.contains(r#"width="279.4mm" height="215.9mm" viewBox="0 0 279.4 215.9""#));
        assert!(s.contains("h104.16667"));
        assert!(s.contains("v96.15385"));
        assert_eq!(s, svg(&c));
    }

    #[test]
    fn cells_and_rulers_fit_even_with_unequal_distortion() {
        for paper in [Paper::A4, Paper::A3, Paper::Letter, Paper::Legal] {
            let (_, w, h) = paper.size();
            for dimension in [w, h] {
                for margin in [6., 12., 25.] {
                    for size in [1., 2.54, 5., 34.67, 48., 50.] {
                        for actual in [90., 99.2, 100., 102.41, 110.] {
                            let origin = 24. + margin;
                            let end = dimension - margin - 10.;
                            let a = Axis::fit(origin, end - origin, size, actual);
                            assert!(a.cells > 0);
                            assert!(a.start + 1e-7 >= origin);
                            assert!(a.at(a.cells) <= end + 1e-7);
                            assert!(a.start + a.reference <= end + 1e-7);
                            assert!((a.reference * actual / 100. - 100.).abs() < 1e-7);
                            assert!((a.step * actual / 100. - size).abs() < 1e-7);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a3_dense_sheets_stay_small() {
        for dots in [true, false] {
            let c = Config {
                paper: Paper::A3,
                dots,
                grid: 1.,
                margin: 6.,
                ..Config::default()
            };
            assert!(svg(&c).len() < 36_000);
        }
    }
}
