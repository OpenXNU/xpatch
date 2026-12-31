/// Identifiers can repeat words of earlier ones.
#[derive(Default)]
pub(super) struct Identifiers {
    words: Vec<Vec<u8>>,
}

const MAX_WORDS: usize = 26;
const MIN_WORD_BYTES: usize = 2;

impl Identifiers {
    pub(super) fn read(&mut self, text: &[u8], at: &mut usize) -> Option<String> {
        let mut has_words = false;
        let mut is_punycode = false;
        if next_if(text, at, b'0') {
            is_punycode = next_if(text, at, b'0');
            has_words = !is_punycode;
        }
        let mut name = Vec::new();
        loop {
            while has_words && let Some(&c) = text.get(*at).filter(|c| c.is_ascii_alphabetic()) {
                *at += 1;
                name.extend(self.words.get(usize::from(c.to_ascii_lowercase() - b'a'))?);
                has_words = c.is_ascii_lowercase();
            }
            if next_if(text, at, b'0') {
                break;
            }
            let bytes = natural(text, at)?;
            if is_punycode {
                next_if(text, at, b'_');
            }
            let part = text.get(*at..at.checked_add(bytes)?)?;
            *at += bytes;
            name.extend(part);
            if !is_punycode {
                self.add_words(part);
            }
            if !has_words {
                break;
            }
        }
        String::from_utf8(name).ok().filter(|name| !name.is_empty())
    }

    fn add_words(&mut self, part: &[u8]) {
        let mut start = None;
        for i in 0..=part.len() {
            let c = part.get(i).copied().unwrap_or(b'_');
            if let Some(first) = start {
                let is_end =
                    c == b'_' || (c.is_ascii_uppercase() && !part[i - 1].is_ascii_uppercase());
                if is_end {
                    if i - first >= MIN_WORD_BYTES && self.words.len() < MAX_WORDS {
                        self.words.push(part[first..i].to_vec());
                    }
                    start = None;
                }
            }
            if start.is_none() && c != b'_' && !c.is_ascii_digit() {
                start = Some(i);
            }
        }
    }
}

pub(super) fn natural(text: &[u8], at: &mut usize) -> Option<usize> {
    let digits = text.get(*at..)?.iter().take_while(|c| c.is_ascii_digit()).count();
    let value = str::from_utf8(&text[*at..*at + digits]).ok()?.parse().ok()?;
    *at += digits;
    Some(value)
}

fn next_if(text: &[u8], at: &mut usize, expected: u8) -> bool {
    let found = text.get(*at) == Some(&expected);
    *at += usize::from(found);
    found
}
