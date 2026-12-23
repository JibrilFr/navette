//! Cuts long names in the middle: their end tells which file it is.

/// Names that always fit.
const SHORT: usize = 16;
/// An extension is not longer.
const MAX_EXTENSION: usize = 8;
/// What is kept before the extension.
const KEPT: usize = 5;

/// The start of a name, that can be cut, and its end, that is always shown.
pub(crate) fn split(name: &str) -> (&str, &str) {
    let letters: Vec<(usize, char)> = name.char_indices().collect();
    if letters.len() <= SHORT {
        return (name, "");
    }
    let dot = letters.iter().rposition(|(_, letter)| *letter == '.');
    let extension = dot.map(|dot| letters.len() - dot).filter(|length| *length <= MAX_EXTENSION).unwrap_or(0);
    let mut start = letters.len() - extension - KEPT;
    // An accent stays with its letter.
    while start > 0 && letters.get(start).is_some_and(|(_, letter)| is_attached(*letter)) {
        start -= 1;
    }
    letters.get(start).and_then(|(at, _)| name.split_at_checked(*at)).unwrap_or((name, ""))
}

fn is_attached(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_long_name_is_kept() {
        for (name, parts) in [
            ("photo.jpg", ("photo.jpg", "")),
            ("rapport de la réunion 2026.pdf", ("rapport de la réunion", " 2026.pdf")),
            ("archive.of.something.verylongextension", ("archive.of.something.verylongexte", "nsion")),
            ("a file without extension", ("a file without exte", "nsion")),
            ("", ("", "")),
        ] {
            assert_eq!(split(name), parts);
        }
    }

    #[test]
    fn an_accent_is_never_alone() {
        let (start, end) = split("une photo de l’e\u{301}te\u{301}.jpeg");
        assert_eq!((start, end), ("une photo de l’", "e\u{301}te\u{301}.jpeg"));
        let (start, end) = split("une photo de cafe\u{301}abcd.jpeg");
        assert_eq!((start, end), ("une photo de caf", "e\u{301}abcd.jpeg"));
    }
}
