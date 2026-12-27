use std::borrow::Cow;

const SLASH: [char; 2] = ['/', '\\'];

pub(super) enum Address<'a> {
    Local,
    Blocked,
    Share {
        name: &'a str,
        port: &'a str,
        rest: &'a str,
        share: &'a str,
    },
}

pub(super) fn link(path: &str) -> bool {
    path.get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
}

fn decode(s: &str) -> Option<Cow<'_, str>> {
    if !s.contains('%') {
        return Some(Cow::Borrowed(s));
    }
    let mut bytes = Vec::with_capacity(s.len());
    let mut input = s.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let hi = char::from(input.next()?).to_digit(16)?;
            let lo = char::from(input.next()?).to_digit(16)?;
            bytes.push((hi * 16 + lo) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok().map(Cow::Owned)
}

pub(super) fn text(path: &str) -> Option<Cow<'_, str>> {
    if !link(path) {
        return Some(Cow::Borrowed(path));
    }
    let raw = &path[5..];
    if let Some(authority) = raw.strip_prefix(SLASH).and_then(|s| s.strip_prefix(SLASH)) {
        let host = authority.split(SLASH).next()?;
        if !host.is_empty() {
            let host = decode(host)?;
            if host.contains(SLASH) {
                return None;
            }
            let name = host.rsplit('@').next()?;
            if !valid_name(name) {
                return None;
            }
            let (_, tail) = authority.split_once(SLASH)?;
            return Some(Cow::Owned(format!("//{name}/{}", decode(tail)?)));
        }
    }
    let mut path = decode(raw)?;
    let leading = path.len() - path.trim_start_matches(SLASH).len();
    if leading == 3 && raw.starts_with("///") {
        path.to_mut().drain(..2);
    }
    if path.starts_with(SLASH) && path.get(1..3).is_some_and(drive) {
        path.to_mut().remove(0);
    }
    (!link(&path)).then_some(path)
}

fn drive(s: &str) -> bool {
    matches!(s.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':'])
}

fn volume(s: &str) -> bool {
    s.len() == 44
        && s.get(..7)
            .is_some_and(|v| v.eq_ignore_ascii_case("Volume{"))
        && s.ends_with('}')
        && uuid::Uuid::try_parse(&s[7..43]).is_ok()
}

fn visible(s: &str) -> bool {
    !s.is_empty()
        && !s.ends_with([' ', '.'])
        && !s.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}'
            | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{fffd}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
        })
}

pub(super) fn valid_name(s: &str) -> bool {
    s.len() <= 253
        && visible(s)
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '$'))
        && !s.split('.').any(str::is_empty)
        && !["GLOBALROOT", "Global", "pipe"]
            .iter()
            .any(|n| s.eq_ignore_ascii_case(n))
}

pub(super) fn plain(share: &str) -> bool {
    share.len() <= 24
        && share
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'$'))
}

pub(super) fn ascii(name: &str) -> String {
    let labels = name.split('.').map(|label| match label.is_ascii() {
        true => label.to_owned(),
        false => format!("xn--{}", punycode(label)),
    });
    labels.collect::<Vec<_>>().join(".")
}

fn punycode(label: &str) -> String {
    let digit = |d: u32| char::from(b"abcdefghijklmnopqrstuvwxyz0123456789"[d as usize]);
    let input: Vec<u32> = label.chars().map(u32::from).collect();
    let mut out: String = label.chars().filter(char::is_ascii).collect();
    let basic = out.len() as u32;
    if basic > 0 {
        out.push('-');
    }
    let (mut done, mut n, mut delta, mut bias) = (basic, 128, 0, 72);
    while let Some(next) = input.iter().copied().filter(|c| *c >= n).min() {
        delta += (next - n) * (done + 1);
        n = next;
        for &c in &input {
            if c < n {
                delta += 1;
            }
            if c != n {
                continue;
            }
            let (mut q, mut k) = (delta, 36_u32);
            loop {
                let t = k.saturating_sub(bias).clamp(1, 26);
                if q < t {
                    break;
                }
                out.push(digit(t + (q - t) % (36 - t)));
                q = (q - t) / (36 - t);
                k += 36;
            }
            out.push(digit(q));
            delta /= if done == basic { 700 } else { 2 };
            done += 1;
            delta += delta / done;
            k = 0;
            while delta > 455 {
                delta /= 35;
                k += 36;
            }
            bias = k + 36 * delta / (delta + 38);
            delta = 0;
        }
        delta += 1;
        n += 1;
    }
    out
}

fn server(s: &str) -> Option<(&str, &str)> {
    let (name, suffix) = s.split_once('@').unwrap_or((s, ""));
    let port = |s: &str| {
        !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u16>().is_ok_and(|p| p != 0)
    };
    if s != name
        && !suffix.eq_ignore_ascii_case("SSL")
        && !port(suffix)
        && !suffix
            .split_once('@')
            .is_some_and(|(ssl, p)| ssl.eq_ignore_ascii_case("ssl") && port(p))
    {
        return None;
    }
    let port = suffix.rsplit('@').next().filter(|p| port(p)).unwrap_or("");
    valid_name(name).then_some((name, port))
}

fn take(s: &str) -> (&str, &str) {
    let s = s.trim_start_matches(SLASH);
    s.split_once(SLASH).unwrap_or((s, ""))
}

pub(super) fn device(path: &str) -> bool {
    let Some(tail) = path.strip_prefix(SLASH) else {
        return false;
    };
    tail.strip_prefix("??")
        .is_some_and(|rest| rest.starts_with(SLASH))
        || (tail.starts_with(SLASH) && matches!(take(tail).0, "?" | "."))
}

pub(super) fn clean(rest: &str) -> bool {
    !rest.split(SLASH).any(|part| part.ends_with([' ', '.']))
}

pub(super) fn address(path: &str) -> Address<'_> {
    use Address::{Blocked, Local, Share};
    if path.contains('\0') {
        return Blocked;
    }
    let Some(tail) = path.strip_prefix(SLASH) else {
        return Local;
    };
    if !tail.starts_with(SLASH) && !device(path) {
        return Local;
    }
    let (mut name, mut rest) = take(tail);
    if device(path) {
        (name, rest) = take(rest);
        if !clean(rest) {
            return Blocked;
        }
        if drive(name) || volume(name) {
            return Local;
        }
        if !name.eq_ignore_ascii_case("UNC") {
            return Blocked;
        }
        (name, rest) = take(rest);
    }
    let Some((name, port)) = server(name) else {
        return Blocked;
    };
    let (share, _) = take(rest);
    if !visible(share)
        || share.encode_utf16().count() > 255
        || share.contains([':', '*', '?', '"', '<', '>', '|'])
    {
        return Blocked;
    }
    Share {
        name,
        port,
        rest,
        share,
    }
}
