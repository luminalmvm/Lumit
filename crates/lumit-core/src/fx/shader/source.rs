use super::*;

pub(super) struct Decl {
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) body: std::ops::Range<usize>,
}

pub(super) fn blank_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let two = bytes.get(i..i + 2);
        if two == Some(b"//") {
            while i < bytes.len() && bytes.get(i) != Some(&b'\n') {
                out.push(' ');
                i += 1;
            }
        } else if two == Some(b"/*") {
            let mut depth = 1usize;
            out.push_str("  ");
            i += 2;
            while i < bytes.len() && depth > 0 {
                match bytes.get(i..i + 2) {
                    Some(b"/*") => {
                        depth += 1;
                        out.push_str("  ");
                        i += 2;
                    }
                    Some(b"*/") => {
                        depth -= 1;
                        out.push_str("  ");
                        i += 2;
                    }
                    _ => {
                        let c = bytes.get(i).copied().unwrap_or(b' ');
                        out.push(if c == b'\n' { '\n' } else { ' ' });
                        i += 1;
                    }
                }
            }
        } else {
            let ch = source
                .get(i..)
                .and_then(|s| s.chars().next())
                .unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub(super) fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(super) fn module_scope_decls(code: &str) -> Vec<Decl> {
    const KEYWORDS: &[&str] = &["fn", "var", "let", "const", "struct", "alias", "override"];
    let chars: Vec<(usize, char)> = code.char_indices().collect();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < chars.len() {
        let (at, c) = chars[i];
        match c {
            '{' => {
                depth += 1;
                i += 1;
                continue;
            }
            '}' => {
                depth -= 1;
                i += 1;
                continue;
            }
            _ => {}
        }
        if depth != 0 || !is_ident(c) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && is_ident(chars[i].1) {
            i += 1;
        }
        let word: String = chars[start..i].iter().map(|(_, c)| *c).collect();
        if !KEYWORDS.contains(&word.as_str()) {
            continue;
        }

        let mut j = i;
        let mut angle = 0i32;
        let mut name = String::new();
        while j < chars.len() {
            let ch = chars[j].1;
            if ch == '<' {
                angle += 1;
            } else if ch == '>' {
                angle -= 1;
            } else if angle == 0 && is_ident(ch) {
                let from = j;
                while j < chars.len() && is_ident(chars[j].1) {
                    j += 1;
                }
                name = chars[from..j].iter().map(|(_, c)| *c).collect();
                break;
            } else if angle == 0 && !ch.is_whitespace() {
                break;
            }
            j += 1;
        }
        if name.is_empty() {
            continue;
        }
        let mut body = 0usize..0usize;
        let mut end = j;
        if word == "struct" {
            let mut k = j;
            while k < chars.len() && chars[k].1 != '{' {
                k += 1;
            }
            if k < chars.len() {
                let open = chars[k].0 + 1;
                let mut d = 1i32;
                k += 1;
                while k < chars.len() && d > 0 {
                    match chars[k].1 {
                        '{' => d += 1,
                        '}' => d -= 1,
                        _ => {}
                    }
                    k += 1;
                }
                let close = chars.get(k - 1).map_or(code.len(), |(o, _)| *o);
                body = open..close.max(open);

                let mut e = k;
                while e < chars.len() && chars[e].1.is_whitespace() {
                    e += 1;
                }
                if chars.get(e).map(|(_, c)| *c) == Some(';') {
                    e += 1;
                }
                end = chars.get(e).map_or(code.len(), |(o, _)| *o);
                i = k;
            }
        }
        out.push(Decl {
            kind: word,
            name,
            start: at,
            end,
            body,
        });
    }
    out
}

pub(super) struct Ann {
    pub(super) name: String,
    pub(super) args: Vec<String>,
}

fn annotations(doc: &str) -> (Vec<Ann>, String) {
    let chars: Vec<char> = doc.chars().collect();
    let mut anns = Vec::new();
    let mut label = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] != '@' {
            label.push(chars[i]);
            i += 1;
            continue;
        }
        let from = i + 1;
        let mut j = from;
        while j < chars.len() && is_ident(chars[j]) {
            j += 1;
        }
        if j == from {
            label.push('@');
            i += 1;
            continue;
        }
        let name: String = chars[from..j].iter().collect();
        let mut args = Vec::new();
        let mut k = j;
        while k < chars.len() && chars[k] == ' ' {
            k += 1;
        }
        if chars.get(k) == Some(&'(') {
            let mut depth = 1i32;
            let mut quoted = false;
            let mut arg = String::new();
            k += 1;
            while k < chars.len() && depth > 0 {
                let c = chars[k];
                quoted ^= c == '"';
                match c {
                    _ if quoted => arg.push(c),
                    '(' => {
                        depth += 1;
                        arg.push(c);
                    }
                    ')' => {
                        depth -= 1;
                        if depth > 0 {
                            arg.push(c);
                        }
                    }
                    ',' if depth == 1 => {
                        args.push(arg.trim().trim_matches('"').to_owned());
                        arg = String::new();
                    }
                    _ => arg.push(c),
                }
                k += 1;
            }
            if !arg.trim().is_empty() {
                args.push(arg.trim().trim_matches('"').to_owned());
            }
            j = k;
        }
        anns.push(Ann { name, args });
        i = j;
    }
    (anns, label.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub(crate) fn humanise(name: &str) -> String {
    let spaced = name.replace('_', " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(super) fn num(args: &[String], i: usize) -> Option<f64> {
    args.get(i)?.trim().parse::<f64>().ok()
}

#[allow(clippy::type_complexity)]
fn split_fields(code: &str) -> Vec<&str> {
    let mut depth = 0i32;
    code.split(|c| {
        depth += i32::from(c == '<') - i32::from(c == '>');
        c == ',' && depth == 0
    })
    .map(str::trim)
    .collect()
}

#[allow(clippy::type_complexity)]
pub(super) fn read_fields(body: &str) -> Result<(Vec<ShaderField>, Vec<String>), ShaderRefusal> {
    let mut fields = Vec::new();
    let mut notes = Vec::new();
    let mut doc = String::new();
    let blanked = blank_comments(body);
    let lines = body.lines().zip(blanked.lines()).flat_map(|(line, code)| {
        let doc = line.trim().strip_prefix("///");
        let fields = split_fields(if doc.is_some() { "" } else { code });
        std::iter::once((doc, "")).chain(fields.into_iter().map(|f| (None, f)))
    });
    for (note, t) in lines {
        if let Some(rest) = note {
            doc.push(' ');
            doc.push_str(rest);
            continue;
        }
        if t.is_empty() {
            continue;
        }
        let Some((name, ty_text)) = t.split_once(':') else {
            doc.clear();
            continue;
        };
        let name = name.trim();
        if name.is_empty() || !name.chars().all(is_ident) {
            doc.clear();
            continue;
        }
        let ty_text = ty_text.trim().trim_end_matches(',').trim();
        if ty_text.replace(char::is_whitespace, "") == "vec3<f32>" {
            return Err(ShaderRefusal::Vec3Field(name.to_owned()));
        }
        let Some(ty) = WgslTy::parse(ty_text) else {
            return Err(ShaderRefusal::UnknownType {
                field: name.to_owned(),
                ty: ty_text.to_owned(),
            });
        };
        let (anns, label) = annotations(&doc);
        doc.clear();
        let label = if label.is_empty() {
            humanise(name)
        } else {
            label
        };
        let mut rules: Vec<&'static [RowTerm]> = Vec::new();
        for ann in anns.iter().filter(|a| a.name == "enabled_if") {
            match ann
                .args
                .iter()
                .map(|a| RowTerm::parse(a))
                .collect::<Option<Vec<_>>>()
            {
                Some(terms) if !terms.is_empty() => rules.push(Box::leak(terms.into_boxed_slice())),
                _ => notes.push(format!(
                    "`{name}`: `@enabled_if` takes input, !input, field=N or field!=N"
                )),
            }
        }
        let enabled_if: &'static [&'static [RowTerm]] = if rules.is_empty() {
            &[]
        } else {
            Box::leak(rules.into_boxed_slice())
        };
        let reads_input = anns
            .iter()
            .find(|a| a.name == "reads_input")
            .map(|a| num(&a.args, 0).unwrap_or(0.0) as u32);
        match derive_rows(name, ty, &anns, &label) {
            Ok((params, default)) => fields.push(ShaderField {
                name: leak(name),
                ty,
                offset: 0,
                params: Box::leak(params.into_boxed_slice()),
                default,
                reads_input,
                enabled_if,
            }),
            Err(why) => {
                notes.push(format!("`{name}` was skipped: {why}"));
                fields.push(ShaderField {
                    name: leak(name),
                    ty,
                    offset: 0,
                    params: &[],
                    default: [0.0; 4],
                    reads_input,
                    enabled_if,
                });
            }
        }
    }
    Ok((fields, notes))
}
