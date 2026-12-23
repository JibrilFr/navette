//! The page with the recovery words, to print or to keep (`docs/protocol.md` §12.1).
//!
//! It is written by hand as a PDF: one page of text with the fonts that every reader has. The secret never goes through
//! a library or a file of ours.

use std::fmt::Write as _;
use zeroize::Zeroizing;

/// The texts of the page, already translated.
#[derive(Clone, Copy, Debug)]
pub struct Sheet<'a> {
    /// The title.
    pub title: &'a str,
    /// What the words are for, and how to keep them.
    pub explanation: &'a str,
    /// The line with the address of the relay.
    pub relay: &'a str,
    /// The words, separated by spaces.
    pub words: &'a str,
}

/// A4, in points.
const WIDTH: u16 = 595;
const HEIGHT: u16 = 842;
const MARGIN: u16 = 64;
/// Letters are at most this many on a line of explanation: with Helvetica at 11 points, they fit between the margins.
const LINE_LEN: usize = 80;

impl Sheet<'_> {
    /// Writes the page as a PDF file.
    #[must_use]
    pub fn to_pdf(&self) -> Zeroizing<Vec<u8>> {
        let page = self.page();
        let objects = [
            b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
            b"<</Type/Pages/Kids[3 0 R]/Count 1>>".to_vec(),
            format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 {WIDTH} {HEIGHT}]/Contents 4 0 R\
                 /Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>"
            )
            .into_bytes(),
            [format!("<</Length {}>>stream\n", page.len()).as_bytes(), &page, b"\nendstream"].concat(),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_vec(),
            b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>".to_vec(),
        ]
        .map(Zeroizing::new);

        // Large enough for everything, so that no copy is left behind when it grows.
        let mut file = Zeroizing::new(Vec::with_capacity(page.len() + 2_048));
        file.extend_from_slice(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n");
        let mut table = String::from("0000000000 65535 f \n");
        for (index, object) in objects.iter().enumerate() {
            let _ = writeln!(table, "{:010} 00000 n ", file.len());
            file.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            file.extend_from_slice(object);
            file.extend_from_slice(b"\nendobj\n");
        }
        let (start, count) = (file.len(), objects.len() + 1);
        let end = format!("xref\n0 {count}\n{table}trailer\n<</Size {count}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n");
        file.extend_from_slice(end.as_bytes());
        file
    }

    fn page(&self) -> Zeroizing<Vec<u8>> {
        let mut page = Zeroizing::new(Vec::with_capacity(8_192));
        let mut height = HEIGHT - MARGIN - 24;
        write(&mut page, "F2", 24, MARGIN, height, self.title);
        height -= 36;
        for line in wrap(self.explanation) {
            write(&mut page, "F1", 11, MARGIN, height, &line);
            height -= 16;
        }
        height -= 24;
        for (index, word) in self.words.split_whitespace().enumerate() {
            let column = if index % 2 == 0 { MARGIN } else { WIDTH / 2 };
            let number = Zeroizing::new(format!("{}.  {word}", index + 1));
            write(&mut page, "F2", 18, column, height, &number);
            if index % 2 == 1 {
                height -= 34;
            }
        }
        write(&mut page, "F1", 12, MARGIN, height - 12, self.relay);
        page
    }
}

fn write(page: &mut Vec<u8>, font: &str, size: u16, left: u16, bottom: u16, text: &str) {
    page.extend_from_slice(format!("BT /{font} {size} Tf {left} {bottom} Td (").as_bytes());
    for byte in encode(text) {
        if matches!(byte, b'(' | b')' | b'\\') {
            page.push(b'\\');
        }
        page.push(byte);
    }
    page.extend_from_slice(b") Tj ET\n");
}

fn wrap(text: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let Some(line) = lines.last_mut() else { break };
        if !line.is_empty() && line.chars().count() + word.chars().count() >= LINE_LEN {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

/// The letters of Windows-1252, the encoding of these fonts. The French words may have their accents apart.
fn encode(text: &str) -> impl Iterator<Item = u8> {
    let mut letters = text.chars().peekable();
    std::iter::from_fn(move || {
        let letter = letters.next()?;
        let composed = letters.peek().and_then(|accent| compose(letter, *accent));
        if composed.is_some() {
            letters.next();
        }
        let letter = composed.unwrap_or(letter);
        Some(match letter {
            '€' => 0x80,
            '…' => 0x85,
            'œ' => 0x9c,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '–' => 0x96,
            '—' => 0x97,
            '\u{2011}' => b'-',
            '\u{202f}' => 0xa0,
            letter => u8::try_from(letter).ok().filter(|byte| !(0x80..0xa0).contains(byte)).unwrap_or(b'?'),
        })
    })
}

fn compose(letter: char, accent: char) -> Option<char> {
    Some(match (letter, accent) {
        ('e', '\u{301}') => 'é',
        ('e', '\u{300}') => 'è',
        ('e', '\u{302}') => 'ê',
        ('a', '\u{300}') => 'à',
        ('a', '\u{302}') => 'â',
        ('i', '\u{302}') => 'î',
        ('o', '\u{302}') => 'ô',
        ('u', '\u{302}') => 'û',
        ('c', '\u{327}') => 'ç',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use navette_core::words::Language;

    const WORDS: &str = "un deux trois quatre cinq six sept huit neuf dix onze (douze)";

    fn sheet() -> Zeroizing<Vec<u8>> {
        let explanation = "Garde cette feuille. ".repeat(20);
        Sheet { title: "Navette", explanation: &explanation, relay: "Relais : x.workers.dev", words: WORDS }.to_pdf()
    }

    fn find(file: &[u8], text: &[u8]) -> Option<usize> {
        file.windows(text.len()).position(|window| window == text)
    }

    #[test]
    fn the_page_has_every_word() {
        let file = sheet();
        for word in ["(1.  un)", "(11.  onze)", r"(12.  \(douze\))", "(Relais : x.workers.dev)"] {
            assert!(find(&file, word.as_bytes()).is_some(), "{word}");
        }
    }

    #[test]
    fn the_table_gives_the_place_of_each_object() {
        let file = sheet();
        let text = String::from_utf8_lossy(&file[find(&file, b"xref\n0 7\n").unwrap()..]).into_owned();
        for (index, line) in text.lines().skip(3).take(6).enumerate() {
            let place: usize = line[..10].parse().unwrap();
            assert!(file[place..].starts_with(format!("{} 0 obj", index + 1).as_bytes()));
            assert_eq!(line.len(), 19);
        }
        let start: usize = text.lines().rev().nth(1).unwrap().parse().unwrap();
        assert!(file[start..].starts_with(b"xref"));
    }

    #[test]
    fn every_french_word_can_be_written() {
        assert_eq!(encode("e\u{301}te\u{301} d’œuvre").collect::<Vec<_>>(), b"\xe9t\xe9 d\x92\x9cuvre");
        for language in Language::ALL {
            let words = (0..2048).filter_map(|index| language.word(index));
            assert!(words.flat_map(encode).all(|byte| byte != b'?'));
        }
    }
}
