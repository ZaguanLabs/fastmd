//! CommonMark 0.31.2 character classes, entity decoding, unescaping,
//! URL percent-encoding, and link label normalization.

use crate::tables::entities::lookup_entity;
use crate::tables::unicode::{casefold_char, is_unicode_punctuation, is_unicode_whitespace};
use alloc::string::String;

/// CommonMark §2.4 ASCII punctuation characters (escapable with `\`).
#[inline]
pub const fn is_ascii_punctuation(b: u8) -> bool {
    matches!(
        b,
        b'!' | b'"'
            | b'#'
            | b'$'
            | b'%'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b':'
            | b';'
            | b'<'
            | b'='
            | b'>'
            | b'?'
            | b'@'
            | b'['
            | b'\\'
            | b']'
            | b'^'
            | b'_'
            | b'`'
            | b'{'
            | b'|'
            | b'}'
            | b'~'
    )
}

#[inline]
pub const fn is_ascii_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

#[inline]
pub fn is_cm_whitespace(c: char) -> bool {
    is_unicode_whitespace(c)
}

#[inline]
pub fn is_cm_punctuation(c: char) -> bool {
    is_unicode_punctuation(c)
}

/// Normalize a CommonMark link reference label (§4.7):
/// strip leading/trailing whitespace, collapse internal whitespace runs to a single space,
/// and apply full Unicode case folding.
pub fn normalize_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_ws = false;
    let mut started = false;
    for ch in raw.chars() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if started {
                in_ws = true;
            }
        } else {
            if in_ws {
                out.push(' ');
                in_ws = false;
            }
            started = true;
            casefold_char(ch, &mut out);
        }
    }
    out
}

/// Try to decode an HTML character reference starting at `bytes[0] == b'&'`.
/// Returns `(decoded_str_or_char, bytes_consumed)` if valid.
pub enum DecodedEntity {
    Static(&'static str),
    Char(char),
}

impl DecodedEntity {
    #[inline]
    pub fn push_to(&self, out: &mut String) {
        match *self {
            DecodedEntity::Static(s) => out.push_str(s),
            DecodedEntity::Char(c) => out.push(c),
        }
    }
}

pub fn decode_entity(bytes: &[u8]) -> Option<(DecodedEntity, usize)> {
    if bytes.len() < 4 || bytes[0] != b'&' {
        return None;
    }
    if bytes[1] == b'#' {
        // Numeric character reference
        if bytes.len() >= 5 && (bytes[2] == b'x' || bytes[2] == b'X') {
            // Hexadecimal: 1..=6 hex digits + ';'
            let mut i = 3;
            let mut val: u32 = 0;
            while i < bytes.len() && i - 3 < 6 && bytes[i].is_ascii_hexdigit() {
                let d = match bytes[i] {
                    b'0'..=b'9' => (bytes[i] - b'0') as u32,
                    b'a'..=b'f' => (bytes[i] - b'a' + 10) as u32,
                    b'A'..=b'F' => (bytes[i] - b'A' + 10) as u32,
                    _ => unreachable!(),
                };
                val = (val << 4) | d;
                i += 1;
            }
            if i > 3 && i < bytes.len() && bytes[i] == b';' {
                let ch = if val == 0 {
                    '\u{FFFD}'
                } else {
                    char::from_u32(val).unwrap_or('\u{FFFD}')
                };
                return Some((DecodedEntity::Char(ch), i + 1));
            }
        } else {
            // Decimal: 1..=7 decimal digits + ';'
            let mut i = 2;
            let mut val: u32 = 0;
            while i < bytes.len() && i - 2 < 7 && bytes[i].is_ascii_digit() {
                val = val * 10 + (bytes[i] - b'0') as u32;
                i += 1;
            }
            if i > 2 && i < bytes.len() && bytes[i] == b';' {
                let ch = if val == 0 {
                    '\u{FFFD}'
                } else {
                    char::from_u32(val).unwrap_or('\u{FFFD}')
                };
                return Some((DecodedEntity::Char(ch), i + 1));
            }
        }
        return None;
    }

    // Named HTML5 entity: ASCII alpha + up to 31 alphanumeric + ';'
    if !bytes[1].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 2;
    while i < bytes.len() && i < 34 && bytes[i].is_ascii_alphanumeric() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b';' {
        let name = &bytes[1..i];
        if let Some(s) = lookup_entity(name) {
            return Some((DecodedEntity::Static(s), i + 1));
        }
    }
    None
}

/// Unescape CommonMark backslash escapes and HTML entities in a string
/// (used for code fence info strings, link destinations, and link titles).
pub fn unescape_string(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut copy_start = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() && is_ascii_punctuation(bytes[i + 1]) => {
                out.push_str(&input[copy_start..i]);
                out.push(bytes[i + 1] as char);
                i += 2;
                copy_start = i;
            }
            b'&' => {
                if let Some((ent, len)) = decode_entity(&bytes[i..]) {
                    out.push_str(&input[copy_start..i]);
                    ent.push_to(&mut out);
                    i += len;
                    copy_start = i;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    if copy_start == 0 {
        return String::from(input);
    }
    out.push_str(&input[copy_start..]);
    out
}

/// Percent-encode a URL destination for HTML `href`/`src` per CommonMark spec,
/// preserving already-valid `%XX` hex escapes and RFC 3986 safe characters.
pub fn percent_encode_url(url: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = url.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'%' if i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit() =>
            {
                out.push('%');
                out.push(bytes[i + 1] as char);
                out.push(bytes[i + 2] as char);
                i += 3;
            }
            // Characters left unencoded by CommonMark / cmark
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')'
            | b';'
            | b'/'
            | b'?'
            | b':'
            | b'@'
            | b'&'
            | b'='
            | b'+'
            | b'$'
            | b','
            | b'#' => {
                // Note: '&' will be HTML-escaped by the HTML writer if needed;
                // callers pass through escape_html_attr when emitting attributes.
                out.push(b as char);
                i += 1;
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
                i += 1;
            }
        }
    }
}

/// HTML block type 6 tag names (CommonMark §4.6, sorted lowercase for binary search).
pub static HTML_BLOCK_TYPE6_TAGS: &[&[u8]] = &[
    b"address",
    b"article",
    b"aside",
    b"base",
    b"basefont",
    b"blockquote",
    b"body",
    b"caption",
    b"center",
    b"col",
    b"colgroup",
    b"dd",
    b"details",
    b"dialog",
    b"dir",
    b"div",
    b"dl",
    b"dt",
    b"fieldset",
    b"figcaption",
    b"figure",
    b"footer",
    b"form",
    b"frame",
    b"frameset",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
    b"head",
    b"header",
    b"hr",
    b"html",
    b"iframe",
    b"legend",
    b"li",
    b"link",
    b"main",
    b"menu",
    b"menuitem",
    b"nav",
    b"noframes",
    b"ol",
    b"optgroup",
    b"option",
    b"p",
    b"param",
    b"search",
    b"section",
    b"summary",
    b"table",
    b"tbody",
    b"td",
    b"tfoot",
    b"th",
    b"thead",
    b"title",
    b"tr",
    b"track",
    b"ul",
];

#[inline]
pub fn is_html_block_type6_tag(tag: &[u8]) -> bool {
    if tag.is_empty() || tag.len() > 16 {
        return false;
    }
    let mut lower = [0u8; 16];
    for (i, &b) in tag.iter().enumerate() {
        lower[i] = b.to_ascii_lowercase();
    }
    HTML_BLOCK_TYPE6_TAGS
        .binary_search(&&lower[..tag.len()])
        .is_ok()
}

/// Check if `bytes` starts with an ASCII case-insensitive prefix.
#[inline]
pub fn starts_with_ignore_ascii_case(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// Match an HTML open tag (`<tagname ...>`) starting at `bytes[0] == b'<'`.
/// Returns total bytes consumed if valid per CommonMark §6.6.
pub fn scan_html_open_tag(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 3 || bytes[0] != b'<' || !bytes[1].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 2;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    // Attributes
    loop {
        let ws_start = i;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        let had_ws = i > ws_start;
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' {
            return Some(i + 1);
        }
        if bytes[i] == b'/' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'>' {
                return Some(i + 2);
            }
            return None;
        }
        if !had_ws {
            return None;
        }
        // Attribute name: [A-Za-z_:][A-Za-z0-9_.:-]*
        if !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' || bytes[i] == b':') {
            return None;
        }
        i += 1;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric()
                || matches!(bytes[i], b'_' | b'.' | b':' | b'-'))
        {
            i += 1;
        }
        // Optional attribute value specification
        let save = i;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
                i += 1;
            }
            if i >= bytes.len() {
                return None;
            }
            match bytes[i] {
                b'\'' => {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'\'' {
                        i += 1;
                    }
                    if i >= bytes.len() {
                        return None;
                    }
                    i += 1;
                }
                b'"' => {
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'"' {
                        i += 1;
                    }
                    if i >= bytes.len() {
                        return None;
                    }
                    i += 1;
                }
                _ => {
                    let vstart = i;
                    while i < bytes.len()
                        && !matches!(
                            bytes[i],
                            b' ' | b'\t'
                                | b'\n'
                                | b'\r'
                                | b'"'
                                | b'\''
                                | b'='
                                | b'<'
                                | b'>'
                                | b'`'
                        )
                    {
                        i += 1;
                    }
                    if i == vstart {
                        return None;
                    }
                }
            }
        } else {
            i = save;
        }
    }
}

/// Match an HTML closing tag (`</tagname>`) starting at `bytes[0] == b'<'`.
pub fn scan_html_closing_tag(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 4 || bytes[0] != b'<' || bytes[1] != b'/' || !bytes[2].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 3;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'>' {
        Some(i + 1)
    } else {
        None
    }
}
