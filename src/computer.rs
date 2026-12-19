//! A computer's ID and name. The client creates both once. The owner of the
//! chats can rename the computer, and only the owner sees its name.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

/// The handshake header that names the computer of a receiver.
pub const HEADER: &str = "suprowire-computer";
const MAX_NAME: usize = 64;

/// A computer ID: 32 lowercase hexadecimal digits.
pub fn id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Characters that reorder or hide text without showing themselves. Joiners
/// stay, so emoji sequences keep their shape.
fn invisible(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// A name a person can read on one line, or None if nothing is left. Cloud
/// cleans names the same way. `src/computer_names.json` holds the shared cases.
pub fn name(value: &str) -> Option<String> {
    let text = value
        .chars()
        .filter_map(|c| match c {
            c if c.is_whitespace() => Some(' '),
            c if c.is_control() || invisible(c) => None,
            c => Some(c),
        })
        .collect::<String>();
    let text = text
        .split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_NAME)
        .collect::<String>();
    let text = text.trim_end();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The header value for a computer: its ID and encoded name.
pub fn header(computer_id: &str, computer_name: &str) -> String {
    format!(
        "{computer_id}.{}",
        URL_SAFE_NO_PAD.encode(computer_name.as_bytes())
    )
}

/// The ID and name from a header value, if both are valid.
pub fn parse(value: &str) -> Option<(String, String)> {
    let (computer_id, encoded) = value.split_once('.')?;
    if !id(computer_id) || encoded.len() > 4 * MAX_NAME * 4 / 3 + 4 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some((computer_id.to_owned(), name(&text)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_one_short_line() {
        let cases: Vec<(String, Option<String>)> =
            serde_json::from_str(include_str!("computer_names.json")).unwrap();
        assert!(cases.len() >= 10);
        for (input, expected) in cases {
            assert_eq!(name(&input), expected, "{input:?}");
        }
    }

    #[test]
    fn a_header_carries_a_valid_id_and_name() {
        let computer = "0123456789abcdef0123456789abcdef";
        let value = header(computer, "Studio Mac");
        assert_eq!(parse(&value), Some((computer.into(), "Studio Mac".into())));
        assert_eq!(parse(&header(&computer.to_uppercase(), "x")), None);
        assert_eq!(parse(&format!("{computer}.")), None);
        assert_eq!(parse(&format!("{computer}.%%%")), None);
        assert_eq!(parse(computer), None);
    }
}
