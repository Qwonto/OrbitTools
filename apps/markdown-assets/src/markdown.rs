//! Deliberately small, single-line Markdown image grammar. Not a renderer.
use std::collections::BTreeMap;

const MAX_LINKS: usize = 10_000;
const MAX_LINE: usize = 16_384;
const MAX_EXPANDED: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct Image {
    pub line: usize,
    pub target: Result<String, &'static str>,
}

#[derive(Debug)]
enum Link {
    Path(String),
    Ref(String),
    Unsupported(&'static str),
}

// Finds a matching delimiter, allowing nested pairs and simple escapes.
// Offsets are measured in bytes relative to the string after the opener.
fn matching(s: &str, left: char, right: char) -> Option<usize> {
    let mut depth = 0u32;
    let mut iter = s.char_indices();
    while let Some((i, c)) = iter.next() {
        if c == '\\' {
            iter.next();
            continue;
        }
        if c == right {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        } else if c == left {
            depth += 1;
        }
    }
    None
}

fn markdown_destination(s: &str, inline: bool) -> Option<(String, usize)> {
    let mut rest = s.trim_start();
    let mut value = String::new();
    if let Some(after) = rest.strip_prefix('<') {
        let j = after.find('>')?;
        value.push_str(&after[..j]);
        rest = &after[j + 1..];
    } else {
        let mut depth = 0u32;
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            if c.is_whitespace() || c == ')' && depth == 0 {
                break;
            }
            if c == '(' {
                depth += 1;
            }
            if c == ')' {
                depth -= 1;
            }
            if c == '\\' {
                let next = chars.next()?;
                if !matches!(next, '(' | ')' | '[' | ']' | '!' | '<' | '>') {
                    return None;
                }
                value.push(next);
            } else {
                if c == '<' || c == '>' {
                    return None;
                }
                value.push(c);
            }
            rest = chars.as_str();
        }
        if depth != 0 {
            return None;
        }
    }
    if value.is_empty() {
        return None;
    }
    let had_space = rest.starts_with(char::is_whitespace);
    rest = rest.trim_start();
    if had_space && rest.starts_with(['"', '\'', '(']) {
        let opening = rest.chars().next()?;
        let closing = if opening == '(' { ')' } else { opening };
        let j = matching(&rest[1..], opening, closing)?;
        rest = rest[2 + j..].trim_start();
    }
    if inline {
        rest = rest.strip_prefix(')')?;
    } else if !rest.is_empty() {
        return None;
    }
    Some((value, s.len() - rest.len()))
}

fn normalized(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn definition(line: &str) -> Option<(String, Option<String>)> {
    let body = line.trim_start().strip_prefix('[')?;
    let end = matching(body, '[', ']')?;
    let rest = body[end + 1..].strip_prefix(':')?;
    let label = normalized(&body[..end]);
    if label.is_empty() {
        return None;
    }
    Some((label, markdown_destination(rest, false).map(|p| p.0)))
}

fn image(s: &str) -> Option<(Link, usize)> {
    let body = s.strip_prefix("![")?;
    let end = matching(body, '[', ']')?;
    let alt = &body[..end];
    let after = &body[end + 1..];
    if let Some(dest) = after.strip_prefix('(') {
        let (value, n) = markdown_destination(dest, true)?;
        return Some((Link::Path(value), s.len() - dest.len() + n));
    }
    if let Some(label) = after.strip_prefix('[') {
        let finish = matching(label, '[', ']')?;
        let key = if finish == 0 { alt } else { &label[..finish] };
        return Some((
            Link::Ref(normalized(key)),
            s.len() - label.len() + finish + 1,
        ));
    }
    Some((Link::Ref(normalized(alt)), s.len() - after.len()))
}

fn html_src(s: &str) -> Option<(Link, usize)> {
    // At this point the caller has matched <img and whitespace, case-insensitively.
    let mut rest = &s[4..];
    let mut src = None;
    loop {
        rest = rest.trim_start();
        if let Some(tail) = rest.strip_prefix("/>").or_else(|| rest.strip_prefix('>')) {
            return Some((
                src.map(Link::Path)
                    .unwrap_or(Link::Unsupported("HTML image has no quoted src")),
                s.len() - tail.len(),
            ));
        }
        let name_stop =
            rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')))?;
        if name_stop == 0 {
            return None;
        }
        let name = &rest[..name_stop];
        rest = rest[name_stop..].trim_start();
        if !rest.starts_with('=') {
            continue;
        } // e.g. boolean attributes
        rest = rest[1..].trim_start();
        let quote = rest.chars().next()?;
        if !matches!(quote, '"' | '\'') {
            return None;
        }
        let close = rest[1..].find(quote)? + 1;
        if name.eq_ignore_ascii_case("src") {
            if src.is_some() {
                return None;
            }
            src = Some(rest[1..close].to_string());
        }
        rest = &rest[close + 1..];
    }
}
fn run_len(s: &str, byte: u8) -> usize {
    s.bytes().take_while(|c| *c == byte).count()
}

fn scan_line(line: &str, index: usize, links: &mut Vec<(usize, Link)>) -> Result<(), String> {
    let mut rest = line;
    while !rest.is_empty() {
        if links.len() >= MAX_LINKS {
            return Err("More than 10000 image candidates.".into());
        }
        if rest.starts_with('\\') {
            let mut chars = rest[1..].chars();
            chars.next();
            rest = chars.as_str();
            continue;
        }
        if rest.starts_with('`') {
            let count = run_len(rest, b'`');
            rest = &rest[count..];
            loop {
                let Some(i) = rest.find('`') else {
                    if rest.contains("![") || rest.to_ascii_lowercase().contains("<img") {
                        links.push((
                            index,
                            Link::Unsupported("unclosed inline code span; review this line"),
                        ));
                    }
                    return Ok(());
                };
                let close = run_len(&rest[i..], b'`');
                rest = &rest[i + close..];
                if close == count {
                    break;
                }
            }
            continue;
        }
        let is_html = rest
            .get(..4)
            .is_some_and(|p| p.eq_ignore_ascii_case("<img"))
            && rest[4..].starts_with(char::is_whitespace);
        if rest.starts_with("![") || is_html {
            let item = if is_html { html_src(rest) } else { image(rest) };
            match item {
                Some((link, n)) => {
                    links.push((index, link));
                    rest = &rest[n..];
                }
                None => {
                    links.push((
                        index,
                        Link::Unsupported("unsupported or malformed image; review this line"),
                    ));
                    break;
                }
            }
        } else {
            // Advance only to characters with special meaning, avoiding quadratic scans.
            let mut chars = rest.chars();
            chars.next();
            let after = chars.as_str();
            rest = &after[after.find(['!', '<', '\\', '`']).unwrap_or(after.len())..];
        }
    }
    Ok(())
}

pub fn parse(input: &str) -> Result<Vec<Image>, String> {
    if input.contains('\0') {
        return Err("NUL in Markdown; input must be UTF-8.".into());
    }
    let mut defs = BTreeMap::new();
    let mut links = Vec::new();
    let mut fence: Option<(u8, usize, usize)> = None;
    for (n, line) in input.lines().enumerate() {
        if line.len() > MAX_LINE {
            return Err(format!("Line {} exceeds 16384 bytes.", n + 1));
        }
        let clean = line.trim_start_matches(' ');
        let indent = line.len() - clean.len();
        if let Some((ch, min, _)) = fence {
            let len = run_len(clean, ch);
            if indent <= 3 && len >= min && clean[len..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if indent <= 3 && clean.starts_with(['`', '~']) {
            let byte = clean.as_bytes()[0];
            let length = run_len(clean, byte);
            if length >= 3 {
                fence = Some((byte, length, n + 1));
                continue;
            }
        }
        if let Some((key, value)) = definition(line) {
            if defs.len() >= MAX_LINKS {
                return Err("Too many reference definitions.".into());
            }
            // Duplicate labels are ambiguous for this intentionally limited grammar.
            defs.entry(key).and_modify(|v| *v = None).or_insert(value);
            continue;
        }
        scan_line(line, n + 1, &mut links)?;
    }
    if let Some((_, _, n)) = fence {
        return Err(format!("Unclosed code fence at line {n}."));
    }
    let mut budget = MAX_EXPANDED;
    let mut parsed = Vec::with_capacity(links.len());
    for (line, link) in links {
        let target = match link {
            Link::Path(text) => Ok(text),
            Link::Ref(label) => match defs.get(&label) {
                Some(Some(value)) => Ok(value.clone()),
                Some(None) => Err("ambiguous or unsupported reference definition"),
                None => Err("missing image reference definition"),
            },
            Link::Unsupported(warning) => Err(warning),
        };
        if let Ok(value) = &target {
            budget = budget
                .checked_sub(value.len())
                .ok_or("Expanded targets exceed 8 MiB.")?;
        }
        parsed.push(Image { line, target });
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_and_refs() {
        let s = r#"![nested [alt]](a(b).png "title (x)") ![other](<img/a b.png> 't')
![short][] ![name][A   b] ![short]
[short]: a.png
[a b]: <img/ref.png> "title""#;
        let parsed = parse(s).unwrap();
        let targets: Vec<_> = parsed
            .iter()
            .map(|x| x.target.as_deref().unwrap())
            .collect();
        assert_eq!(
            targets,
            ["a(b).png", "img/a b.png", "a.png", "img/ref.png", "a.png"]
        );
        assert_eq!(parsed[4].line, 2);
    }
    #[test]
    fn no_code_or_escaped_markup() {
        let s =
            "~~~md\n![skip](x)\n~~~\n`![a](x)` \\![b](b.png) ![yes](c.png)\n```\n![skip](x)\n```";
        let result = parse(s).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].target.as_deref().unwrap(), "c.png");
    }
    #[test]
    fn handles_html_and_reports_malformed() {
        let s = r#"<IMG width="30" alt="> test" SRC='assets/shot.png' />
<img src="x.jpg"><img src="y.jpg">
![bad](broken
![ghost][missing]
<img src=unquoted.jpg>"#;
        let result = parse(s).unwrap();
        assert_eq!(result.len(), 6);
        assert_eq!(result[0].target.as_deref().unwrap(), "assets/shot.png");
        assert!(result[3..].iter().all(|i| i.target.is_err()));
    }
    #[test]
    fn malformed_fence_definition_and_line_limit() {
        assert!(parse("```\nmissing").is_err());
        assert!(parse(&"!".repeat(MAX_LINE + 1)).is_err());
        assert!(parse("![x]\n[x]: a.png\n[x]: b.png").unwrap()[0]
            .target
            .is_err());
    }
    #[test]
    fn unicode_slices_never_cut_characters() {
        let doc = "😀![](雪.png) ![📁](movie\\(1\\).gif)\n<img alt='🎐' src='ざ.svg'>";
        let p = parse(doc).unwrap();
        assert_eq!(p.len(), 3);
        assert_eq!(p[1].target.as_deref().unwrap(), "movie(1).gif");
    }
}
