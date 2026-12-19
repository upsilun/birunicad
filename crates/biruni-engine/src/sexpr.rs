use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SExpr {
    Atom {
        value: String,
        quoted: bool,
        #[serde(skip)]
        raw: Option<String>,
    },
    List {
        items: Vec<SExpr>,
        #[serde(skip)]
        raw: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "S-expression parse error at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for ParseError {}

impl SExpr {
    pub fn atom(val: impl Into<String>) -> Self {
        SExpr::Atom {
            value: val.into(),
            quoted: false,
            raw: None,
        }
    }

    pub fn quoted(val: impl Into<String>) -> Self {
        SExpr::Atom {
            value: val.into(),
            quoted: true,
            raw: None,
        }
    }

    pub fn num(v: f64) -> Self {
        let rounded = (v * 1_000_000.0).round() / 1_000_000.0;
        let s = if (rounded - rounded.round()).abs() < 1e-9 {
            format!("{}", rounded.round() as i64)
        } else {
            let mut s = format!("{:.6}", rounded);
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
            s
        };
        SExpr::atom(s)
    }

    pub fn list(items: Vec<SExpr>) -> Self {
        SExpr::List { items, raw: None }
    }

    pub fn tagged(tag: &str, mut rest: Vec<SExpr>) -> Self {
        let mut items = Vec::with_capacity(rest.len() + 1);
        items.push(SExpr::atom(tag));
        items.append(&mut rest);
        SExpr::List { items, raw: None }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            SExpr::Atom { value, .. } => Some(value.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        self.as_str()?.parse::<f64>().ok()
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_str()?.parse::<i64>().ok()
    }

    pub fn as_list(&self) -> Option<&[SExpr]> {
        match self {
            SExpr::List { items, .. } => Some(items.as_slice()),
            _ => None,
        }
    }

    pub fn as_list_mut(&mut self) -> Option<&mut Vec<SExpr>> {
        match self {
            SExpr::List { items, raw } => {
                *raw = None;
                Some(items)
            }
            _ => None,
        }
    }

    pub fn mark_dirty(&mut self) {
        match self {
            SExpr::Atom { raw, .. } => *raw = None,
            SExpr::List { raw, .. } => *raw = None,
        }
    }

    pub fn tag(&self) -> Option<&str> {
        self.as_list()?.first()?.as_str()
    }

    pub fn child_named(&self, name: &str) -> Option<&SExpr> {
        self.as_list()?
            .iter()
            .find(|n| n.tag() == Some(name))
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a SExpr> + 'a {
        self.as_list()
            .unwrap_or(&[])
            .iter()
            .filter(move |n| n.tag() == Some(name))
    }

    pub fn has_bare_atom(&self, atom: &str) -> bool {
        self.as_list()
            .unwrap_or(&[])
            .iter()
            .skip(1)
            .any(|n| matches!(n, SExpr::Atom { value, quoted: false, .. } if value == atom))
    }

    pub fn flag_enabled(&self, name: &str) -> bool {
        if self.has_bare_atom(name) {
            return true;
        }
        if let Some(child) = self.child_named(name) {
            match child.str_at(1) {
                Some("yes" | "true" | "1") => true,
                Some("no" | "false" | "0") => false,
                None => true,
                _ => false,
            }
        } else {
            false
        }
    }

    pub fn str_at(&self, idx: usize) -> Option<&str> {
        self.as_list()?.get(idx)?.as_str()
    }

    pub fn f64_at(&self, idx: usize) -> Option<f64> {
        self.as_list()?.get(idx)?.as_f64()
    }

    pub fn i64_at(&self, idx: usize) -> Option<i64> {
        self.as_list()?.get(idx)?.as_i64()
    }

    pub fn child_str(&self, name: &str) -> Option<&str> {
        self.child_named(name)?.str_at(1)
    }

    pub fn child_f64(&self, name: &str) -> Option<f64> {
        self.child_named(name)?.f64_at(1)
    }

    pub fn child_xy(&self, name: &str) -> Option<(f64, f64)> {
        let c = self.child_named(name)?;
        Some((c.f64_at(1)?, c.f64_at(2)?))
    }

    pub fn child_xya(&self, name: &str) -> Option<(f64, f64, f64)> {
        let c = self.child_named(name)?;
        Some((c.f64_at(1)?, c.f64_at(2)?, c.f64_at(3).unwrap_or(0.0)))
    }

    pub fn to_lossless_string(&self) -> String {
        match self {
            SExpr::Atom { raw: Some(r), .. } | SExpr::List { raw: Some(r), .. } => r.clone(),
            _ => {
                let mut out = String::new();
                self.write_pretty(&mut out, 0);
                out.push('\n');
                out
            }
        }
    }

    pub fn to_pretty_string(&self) -> String {
        let mut out = String::new();
        self.write_pretty(&mut out, 0);
        out.push('\n');
        out
    }

    pub fn write_pretty(&self, out: &mut String, indent: usize) {
        if let SExpr::List { raw: Some(r), .. } | SExpr::Atom { raw: Some(r), .. } = self {
            out.push_str(r);
            return;
        }
        match self {
            SExpr::Atom { value, quoted, .. } => {
                if *quoted || needs_quotes(value) {
                    out.push('"');
                    for ch in value.chars() {
                        match ch {
                            '"' => out.push_str("\\\""),
                            '\\' => out.push_str("\\\\"),
                            '\n' => out.push_str("\\n"),
                            '\r' => out.push_str("\\r"),
                            '\t' => out.push_str("\\t"),
                            _ => out.push(ch),
                        }
                    }
                    out.push('"');
                } else {
                    out.push_str(value);
                }
            }
            SExpr::List { items, .. } => {
                if items.is_empty() {
                    out.push_str("()");
                    return;
                }
                let inline = items.len() <= 5
                    && items.iter().all(|it| matches!(it, SExpr::Atom { .. }));
                if inline {
                    out.push('(');
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        item.write_pretty(out, indent);
                    }
                    out.push(')');
                } else {
                    out.push('(');
                    items[0].write_pretty(out, indent);
                    let mut i = 1;
                    while i < items.len() {
                        if matches!(items[i], SExpr::Atom { .. }) {
                            out.push(' ');
                            items[i].write_pretty(out, indent + 1);
                        } else {
                            out.push('\n');
                            for _ in 0..(indent + 1) {
                                out.push('\t');
                            }
                            items[i].write_pretty(out, indent + 1);
                        }
                        i += 1;
                    }
                    out.push('\n');
                    for _ in 0..indent {
                        out.push('\t');
                    }
                    out.push(')');
                }
            }
        }
    }
}

fn needs_quotes(s: &str) -> bool {
    s.is_empty()
        || s.chars()
            .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '"' | ';'))
}

pub fn parse_lossless(src: &str) -> Result<SExpr, ParseError> {
    parse_inner(src, true)
}

pub fn parse(src: &str) -> Result<SExpr, ParseError> {
    parse_inner(src, false)
}

pub fn parse_all(src: &str) -> Result<Vec<SExpr>, ParseError> {
    let bytes = src.as_bytes();
    let mut pos = skip_ws_and_comments(bytes, 0);
    let mut roots = Vec::new();
    while pos < bytes.len() {
        let (node, next) = parse_one(src, pos, false)?;
        roots.push(node);
        pos = skip_ws_and_comments(bytes, next);
    }
    Ok(roots)
}

fn parse_inner(src: &str, keep_raw: bool) -> Result<SExpr, ParseError> {
    let src_clean = src.strip_prefix('\u{feff}').unwrap_or(src);
    let bytes = src_clean.as_bytes();
    let pos = skip_ws_and_comments(bytes, 0);
    if pos >= bytes.len() {
        return Err(ParseError {
            offset: 0,
            message: "empty input".to_string(),
        });
    }
    let (mut root, end) = parse_one(src_clean, pos, keep_raw)?;
    let rest = skip_ws_and_comments(bytes, end);
    if rest != bytes.len() {
        return Err(ParseError {
            offset: rest,
            message: "unexpected trailing content after root S-expression".to_string(),
        });
    }
    if keep_raw {
        if let SExpr::List { raw, .. } = &mut root {
            *raw = Some(src.to_string());
        }
    }
    Ok(root)
}

fn parse_one(src: &str, start_pos: usize, keep_raw: bool) -> Result<(SExpr, usize), ParseError> {
    let bytes = src.as_bytes();
    if bytes.get(start_pos) != Some(&b'(') {
        return Err(ParseError {
            offset: start_pos,
            message: "expected '(' at root of list".to_string(),
        });
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut items: Vec<SExpr> = Vec::new();
    let mut pos = start_pos;

    loop {
        pos = skip_ws_and_comments(bytes, pos);
        let Some(&b) = bytes.get(pos) else {
            return Err(ParseError {
                offset: pos,
                message: "unexpected end of file inside '('".to_string(),
            });
        };
        match b {
            b'(' => {
                if stack.len() >= 1024 {
                    return Err(ParseError {
                        offset: pos,
                        message: "nesting depth exceeds 1024".to_string(),
                    });
                }
                stack.push((pos, items.len()));
                pos += 1;
            }
            b')' => {
                let Some((open_pos, first_idx)) = stack.pop() else {
                    return Err(ParseError {
                        offset: pos,
                        message: "unexpected ')'".to_string(),
                    });
                };
                pos += 1;
                let list_items: Vec<SExpr> = items.drain(first_idx..).collect();
                let raw = if keep_raw {
                    Some(src[open_pos..pos].to_string())
                } else {
                    None
                };
                let node = SExpr::List {
                    items: list_items,
                    raw,
                };
                if stack.is_empty() {
                    return Ok((node, pos));
                }
                items.push(node);
            }
            b'"' => {
                let atom_start = pos;
                pos += 1;
                let mut val = String::new();
                let mut closed = false;
                while pos < bytes.len() {
                    let c = bytes[pos];
                    if c == b'\\' {
                        pos += 1;
                        if pos >= bytes.len() {
                            break;
                        }
                        match bytes[pos] {
                            b'n' => val.push('\n'),
                            b'r' => val.push('\r'),
                            b't' => val.push('\t'),
                            b'"' => val.push('"'),
                            b'\\' => val.push('\\'),
                            other => {
                                val.push('\\');
                                val.push(other as char);
                            }
                        }
                        pos += 1;
                    } else if c == b'"' {
                        pos += 1;
                        closed = true;
                        break;
                    } else {
                        let ch = src[pos..].chars().next().unwrap();
                        val.push(ch);
                        pos += ch.len_utf8();
                    }
                }
                if !closed {
                    return Err(ParseError {
                        offset: atom_start,
                        message: "unterminated string literal".to_string(),
                    });
                }
                items.push(SExpr::Atom {
                    value: val,
                    quoted: true,
                    raw: keep_raw.then(|| src[atom_start..pos].to_string()),
                });
            }
            _ => {
                let atom_start = pos;
                while pos < bytes.len() {
                    let c = bytes[pos];
                    if c.is_ascii_whitespace() || matches!(c, b'(' | b')' | b'"' | b';') {
                        break;
                    }
                    pos += 1;
                }
                let slice = &src[atom_start..pos];
                items.push(SExpr::Atom {
                    value: slice.to_string(),
                    quoted: false,
                    raw: keep_raw.then(|| slice.to_string()),
                });
            }
        }
    }
}

fn skip_ws_and_comments(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() {
        let b = bytes[pos];
        if b.is_ascii_whitespace() {
            pos += 1;
        } else if b == b';' || (b == b'#' && (pos == 0 || bytes[pos - 1] == b'\n')) {
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
        } else {
            break;
        }
    }
    pos
}
