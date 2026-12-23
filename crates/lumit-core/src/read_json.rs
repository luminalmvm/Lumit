use serde::de::DeserializeOwned;

const GUESSES: usize = 64;

pub fn read_with_blank_numbers_as_zero<T: DeserializeOwned>(
    text: &str,
) -> Result<T, serde_json::Error> {
    let mut error = match serde_json::from_str(text) {
        Err(e) if blank_number(text.as_bytes(), &e).is_some() => e,
        read => return read,
    };
    let mut text = text.as_bytes().to_vec();
    'blank: while let Some(at) = blank_number(&text, &error) {
        let mut attempts = Vec::new();
        let mut before = at;
        while attempts.len() < GUESSES {
            let Some(null) = text[..before].windows(4).rposition(|w| w == b"null") else {
                break;
            };
            attempts.push(vec![null]);
            before = null;
        }
        attempts.push(blanks_in_object_before(&text, at));
        for blanks in attempts {
            for null in &blanks {
                text[*null..null + 4].copy_from_slice(b"0.00");
            }
            match serde_json::from_slice(&text) {
                Ok(read) => return Ok(read),
                Err(e) if blank_number(&text, &e).is_some_and(|next| next > at) => {
                    error = e;
                    continue 'blank;
                }
                Err(_) => {}
            }
            for null in blanks {
                text[null..null + 4].copy_from_slice(b"null");
            }
        }
        break;
    }
    Err(error)
}

fn blanks_in_object_before(text: &[u8], at: usize) -> Vec<usize> {
    let mut depth = 0;
    let start = text[..at].iter().rposition(|byte| {
        depth += i32::from(*byte == b'}') - i32::from(*byte == b'{');
        *byte == b'{' && depth <= 0
    });
    let start = start.unwrap_or(at);
    let nulls = text[start..at].windows(4).enumerate();
    nulls
        .filter(|(_, word)| *word == b"null")
        .map(|(offset, _)| start + offset)
        .filter(|null| {
            let key = text[start..*null].trim_ascii_end();
            !key.ends_with(b"\"fill\":") && !key.ends_with(b"\"stroke\":")
        })
        .collect()
}

fn blank_number(text: &[u8], error: &serde_json::Error) -> Option<usize> {
    let said = error.to_string();
    if !said.starts_with("invalid type: null, expected f")
        && !said.starts_with("data did not match any variant")
    {
        return None;
    }
    if error.line() == 0 {
        return Some(text.len());
    }
    let above: usize = text
        .split_inclusive(|b| *b == b'\n')
        .take(error.line().saturating_sub(1))
        .map(<[u8]>::len)
        .sum();
    Some((above + error.column()).min(text.len()))
}
