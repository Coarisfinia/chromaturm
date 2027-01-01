//! Small message grammar shared by projection and CI. Substituted values are opaque.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    Arg(String),
    Plural(String, Vec<Part>, Vec<Part>),
}

pub fn parse(template: &str) -> Result<Vec<Part>, String> {
    let mut input = template;
    let parts = sequence(&mut input, 0)?;
    if !input.is_empty() {
        return Err("unexpected closing brace".into());
    }
    Ok(parts)
}

fn consume(input: &mut &str, token: &str) -> Result<(), String> {
    *input = input
        .trim_start()
        .strip_prefix(token)
        .ok_or_else(|| format!("expected {token}"))?;
    Ok(())
}

fn sequence(input: &mut &str, depth: u8) -> Result<Vec<Part>, String> {
    if depth > 8 {
        return Err("plural nesting too deep".into());
    }
    let mut out = vec![];
    while !input.is_empty() && !input.starts_with('}') {
        let n = input.find(['{', '}']).unwrap_or(input.len());
        if n > 0 {
            out.push(Part::Text(input[..n].into()));
            *input = &input[n..];
            continue;
        }
        consume(input, "{")?;
        let n = input.find([',', '}']).ok_or("unclosed argument")?;
        let name = input[..n].trim().to_owned();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err("invalid argument name".into());
        }
        *input = &input[n..];
        if input.starts_with(',') {
            for token in [",", "plural", ",", "one", "{"] {
                consume(input, token)?;
            }
            let one = sequence(input, depth + 1)?;
            for token in ["}", "other", "{"] {
                consume(input, token)?;
            }
            let other = sequence(input, depth + 1)?;
            consume(input, "}")?;
            out.push(Part::Plural(name, one, other));
        } else {
            out.push(Part::Arg(name));
        }
        consume(input, "}")?;
    }
    Ok(out)
}

pub fn variables(parts: &[Part]) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    for part in parts {
        match part {
            Part::Arg(name) => {
                names.insert(name.as_str());
            }
            Part::Plural(name, one, other) => {
                names.insert(name.as_str());
                names.extend(variables(one));
                names.extend(variables(other));
            }
            Part::Text(_) => {}
        }
    }
    names
}

pub fn render(
    parts: &[Part],
    args: &BTreeMap<String, String>,
    count: Option<&str>,
) -> Option<String> {
    let mut out = String::new();
    for part in parts {
        match part {
            Part::Text(s) => {
                if let Some(n) = count {
                    out.push_str(&s.replace('#', n))
                } else {
                    out.push_str(s)
                }
            }
            Part::Arg(name) => out.push_str(args.get(name)?),
            Part::Plural(name, one, other) => {
                let n = args.get(name)?;
                let branch = if n.parse::<i64>().ok()? == 1 {
                    one
                } else {
                    other
                };
                out.push_str(&render(branch, args, Some(n))?);
            }
        }
        if out.len() > 2048 {
            return None;
        }
    }
    Some(out)
}
