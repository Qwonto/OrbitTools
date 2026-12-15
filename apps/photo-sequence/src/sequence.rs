//! Filename-only analysis. Disk and CLI code live in main.rs.
use std::collections::BTreeMap;

pub const MAX_ENTRIES: usize = 200_000;
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_GROUPS: usize = 4096;
const MAX_NAME: usize = 1024;
const MAX_DIGITS: usize = 15;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Jpeg,
    Raw,
}

fn kind(ext: &str) -> Option<Kind> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some(Kind::Jpeg),
        "cr2" | "cr3" | "crw" | "nef" | "nrw" | "arw" | "raf" | "orf" | "rw2" | "pef" | "dng"
        | "srw" | "rwl" | "3fr" | "iiq" | "mos" => Some(Kind::Raw),
        _ => None,
    }
}

#[derive(Default, Debug)]
struct Frame {
    raw: u32,
    jpeg: u32,
}

#[derive(Debug, Ord, PartialOrd, PartialEq, Eq)]
pub struct Series {
    pub prefix: String,
    pub digits: usize,
}

#[derive(Default)]
pub struct Catalog {
    series: BTreeMap<Series, BTreeMap<u64, Frame>>,
    pub listed: usize,
    bytes: usize,
    pub images: usize,
    pub ignored: usize,
    pub unnumbered: usize,
    pub skipped: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub first: u64,
    pub last: u64,
}

fn number(text: &str) -> Option<u64> {
    if text.is_empty() || text.len() > MAX_DIGITS || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

impl Range {
    pub fn parse(arg: &str) -> Result<Self, String> {
        let invalid = "Ожидается включительный диапазон FIRST..LAST из 1–15 цифр, FIRST ≤ LAST.";
        let (a, b) = arg.split_once("..").ok_or(invalid)?;
        let first = number(a).ok_or(invalid)?;
        let last = number(b).ok_or(invalid)?;
        if first > last {
            return Err(invalid.into());
        }
        Ok(Self { first, last })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finding {
    Gap(u64, u64),
    NeedJpeg(u64),
    NeedRaw(u64),
    SeveralRaw(u64, u32),
    SeveralJpegs(u64, u32),
    Outside(u64),
}

#[derive(Default)]
pub struct Results {
    pub missing: u64,
    pub unpaired: usize,
    pub collisions: usize,
    pub outside: usize,
    pub findings: Vec<Finding>,
}

impl Results {
    fn gap(&mut self, a: u64, b: u64) {
        self.missing += b - a + 1;
        self.findings.push(Finding::Gap(a, b));
    }
}

pub struct Row {
    pub series: Series,
    pub range: Range,
    pub distinct: usize,
    pub results: Results,
}

pub struct Report {
    pub listed: usize,
    pub images: usize,
    pub ignored: usize,
    pub unnumbered: usize,
    pub skipped: usize,
    pub pairs: bool,
    pub groups: Vec<Row>,
}

impl Report {
    pub fn clean(&self) -> bool {
        self.unnumbered == 0
            && self.skipped == 0
            && self.groups.iter().all(|s| s.results.findings.is_empty())
    }
}

impl Catalog {
    fn count_entry(&mut self, bytes: usize) -> Result<(), String> {
        if self.listed >= MAX_ENTRIES {
            return Err(format!("Обнаружено больше {MAX_ENTRIES} элементов."));
        }
        if bytes > MAX_NAME {
            return Err(format!("Имя длиннее {MAX_NAME} байт."));
        }
        self.listed += 1;
        self.bytes += bytes;
        if self.bytes > MAX_BYTES {
            return Err("Имена занимают больше 16 МиБ.".into());
        }
        Ok(())
    }

    pub fn skip(&mut self) -> Result<(), String> {
        self.count_entry(0)?;
        self.skipped += 1;
        Ok(())
    }
    pub fn subfolder(&mut self) -> Result<(), String> {
        self.count_entry(0)?;
        self.ignored += 1;
        Ok(())
    }

    pub fn add(&mut self, name: &str) -> Result<(), String> {
        self.count_entry(name.len())?;
        if name.contains(['/', '\\', '\0', '\n', '\r']) || name.is_empty() {
            return Err(format!(
                "Элемент {}: укажите одно имя без папки или переноса строки.",
                self.listed
            ));
        }
        let Some((stem, ext)) = name.rsplit_once('.') else {
            self.ignored += 1;
            return Ok(());
        };
        let Some(kind) = kind(ext) else {
            self.ignored += 1;
            return Ok(());
        };
        let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &stem[base.len()..];
        let Some(frame) = number(digits) else {
            self.unnumbered += 1;
            return Ok(());
        };

        // Preserve the width of zero-padded file numbers. Prefix comparison
        // folds ASCII case only; Unicode normalization is not inferred.
        let series = Series {
            prefix: base.to_ascii_uppercase(),
            digits: digits.len(),
        };
        if self.series.len() >= MAX_GROUPS && !self.series.contains_key(&series) {
            return Err(format!(
                "Больше {MAX_GROUPS} серий: проверьте одну папку за раз."
            ));
        }
        let slot = self
            .series
            .entry(series)
            .or_default()
            .entry(frame)
            .or_default();
        match kind {
            Kind::Raw => slot.raw += 1,
            Kind::Jpeg => slot.jpeg += 1,
        }
        self.images += 1;
        Ok(())
    }

    pub fn analyze(self, pairs: bool, range: Option<Range>) -> Result<Report, String> {
        if self.series.is_empty() {
            return Err("Нет распознанных RAW или JPEG с номером перед расширением.".into());
        }
        if self.series.len() > 1 && range.is_some() {
            return Err("--range применим к одной серии: один префикс и одна длина номера.".into());
        }
        let mut groups = Vec::new();
        for (series, frames) in self.series {
            // Each map is created only when its first frame is inserted.
            let expected = range.unwrap_or_else(|| Range {
                first: *frames.first_key_value().unwrap().0,
                last: *frames.last_key_value().unwrap().0,
            });
            if expected.last >= 10u64.pow(series.digits as u32) {
                return Err("Числа из --range не помещаются в разрядность данной серии.".into());
            }
            let mut r = Results::default();
            let mut next = expected.first;
            // Do not iterate over the gap itself. Even a gap of nearly 10^15
            // numbers is processed in constant time and space.
            for (&n, f) in &frames {
                if n < expected.first || n > expected.last {
                    r.outside += 1;
                    r.findings.push(Finding::Outside(n));
                } else {
                    if n > next {
                        r.gap(next, n - 1);
                    }
                    next = n + 1;
                }
                if pairs && f.jpeg == 0 {
                    r.unpaired += 1;
                    r.findings.push(Finding::NeedJpeg(n));
                }
                if pairs && f.raw == 0 {
                    r.unpaired += 1;
                    r.findings.push(Finding::NeedRaw(n));
                }
                if f.raw > 1 {
                    r.collisions += 1;
                    r.findings.push(Finding::SeveralRaw(n, f.raw));
                }
                if f.jpeg > 1 {
                    r.collisions += 1;
                    r.findings.push(Finding::SeveralJpegs(n, f.jpeg));
                }
            }
            if next <= expected.last {
                r.gap(next, expected.last);
            }
            groups.push(Row {
                series,
                range: expected,
                distinct: frames.len(),
                results: r,
            });
        }
        Ok(Report {
            listed: self.listed,
            images: self.images,
            ignored: self.ignored,
            unnumbered: self.unnumbered,
            skipped: self.skipped,
            pairs,
            groups,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn catalog(names: &[&str]) -> Catalog {
        let mut c = Catalog::default();
        for name in names {
            c.add(name).unwrap();
        }
        c
    }
    #[test]
    fn unsorted_and_case_insensitive() {
        let r = catalog(&[
            "Img_004.JPG",
            "IMG_001.jpg",
            "img_001.ARW",
            "Img_004.cr3",
            "IMG_002.NEF",
        ])
        .analyze(true, None)
        .unwrap();
        assert_eq!(r.groups.len(), 1);
        assert_eq!(
            r.groups[0].results.findings,
            [Finding::NeedJpeg(2), Finding::Gap(3, 3)]
        );
    }
    #[test]
    fn no_cross_camera_or_width_merges() {
        let r = catalog(&["Кадр1.NEF", "Кадр001.JPG", "DSC_001.jpeg", "DSC_001.CR2"])
            .analyze(true, None)
            .unwrap();
        assert_eq!(r.groups.len(), 3);
        assert_eq!(
            r.groups.iter().map(|g| g.results.unpaired).sum::<usize>(),
            2
        );
    }
    #[test]
    fn leading_and_trailing_missing_with_number_outside() {
        let r = catalog(&["02.jpg", "04.jpg", "09.jpg"])
            .analyze(false, Some(Range::parse("01..07").unwrap()))
            .unwrap();
        let res = &r.groups[0].results;
        assert_eq!(res.missing, 5);
        assert_eq!(res.outside, 1);
        assert_eq!(
            res.findings,
            [
                Finding::Gap(1, 1),
                Finding::Gap(3, 3),
                Finding::Outside(9),
                Finding::Gap(5, 7)
            ]
        );
    }
    #[test]
    fn never_expands_huge_gaps() {
        let r = catalog(&["000000000000000.jpg", "999999999999999.NEF"])
            .analyze(false, None)
            .unwrap();
        assert_eq!(r.groups[0].results.missing, 999_999_999_999_998);
        assert_eq!(r.groups[0].results.findings.len(), 1);
    }
    #[test]
    fn supports_zero_without_underflow() {
        let r = catalog(&["0.NEF", "0.JPG"])
            .analyze(true, Some(Range::parse("0..0").unwrap()))
            .unwrap();
        assert!(r.clean());
    }
    #[test]
    fn full_range_outside_and_collision() {
        let r = catalog(&["001.arw", "001.dng", "001.jpeg", "001.jpg"])
            .analyze(true, Some(Range::parse("02..05").unwrap()))
            .unwrap();
        let res = &r.groups[0].results;
        assert_eq!(
            (res.collisions, res.outside, res.missing, res.unpaired),
            (2, 1, 4, 0)
        );
    }
    #[test]
    fn no_images_is_not_success() {
        assert!(catalog(&["thumbs.db", "preview.jpeg", "item1.xmp"])
            .analyze(false, None)
            .is_err());
    }
    #[test]
    fn invalid_ranges() {
        for s in ["1", "1..", "-2..3", "5..1", "1..0000000000000000"] {
            assert!(Range::parse(s).is_err());
        }
        assert!(catalog(&["A1.jpg", "B4.jpg"])
            .analyze(true, Some(Range::parse("0..9").unwrap()))
            .is_err());
        assert!(catalog(&["1.jpg"])
            .analyze(false, Some(Range::parse("0..10").unwrap()))
            .is_err());
    }
    #[test]
    fn unnumbered_is_visible_and_sidecars_ignored() {
        let r = catalog(&["preview.jpg", "x1.jpg", "x1.xmp"])
            .analyze(false, None)
            .unwrap();
        assert_eq!((r.unnumbered, r.ignored, r.images), (1, 1, 1));
        assert!(!r.clean());
    }
    #[test]
    fn rejects_relative_paths_in_lists() {
        for s in ["x/y.jpg", r"C:\a\1.dng", "x\0x.jpg"] {
            assert!(Catalog::default().add(s).is_err());
        }
    }
}
