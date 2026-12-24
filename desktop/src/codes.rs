//! Finds the code to sign in somewhere, in a notification of a phone.
//!
//! It is better to miss one than to offer a price or a phone number: the notification is there anyway.

/// The lengths of these codes.
const LENGTHS: std::ops::RangeInclusive<usize> = 4..=8;
/// How far from the word that announces it, in characters.
const NEAR: usize = 60;

/// Words that announce a code, without accents.
const WORDS: [&str; 11] = [
    "code",
    "otp",
    "passcode",
    "verification",
    "verifier",
    "verifiez",
    "verify",
    "authentification",
    "authentication",
    "2fa",
    "mfa",
];
/// The same, in several words.
const PHRASES: [[&str; 2]; 3] = [["usage", "unique"], ["one", "time"], ["passe", "temporaire"]];
/// A code that is something else: what comes just before or after the word.
const OTHER_BEFORE: [&str; 17] = [
    "zip", "postal", "promo", "qr", "error", "area", "discount", "source", "gift", "dress", "country", "bar",
    "referral", "coupon", "product", "item", "voucher",
];
const OTHER_AFTER: [&str; 20] = [
    "postal",
    "promo",
    "promotionnel",
    "barre",
    "barres",
    "source",
    "erreur",
    "error",
    "civil",
    "article",
    "produit",
    "client",
    "parrainage",
    "remise",
    "cadeau",
    "reduction",
    "couleur",
    "avantage",
    "review",
    "couleurs",
];
/// What a number is, when it comes just after one of these words.
const OTHER_NUMBERS: [&str; 40] = [
    "commande",
    "order",
    "colis",
    "parcel",
    "facture",
    "invoice",
    "dossier",
    "ref",
    "reference",
    "n",
    "no",
    "numero",
    "number",
    "ticket",
    "vol",
    "flight",
    "train",
    "au",
    "appelez",
    "appeler",
    "composez",
    "call",
    "text",
    "to",
    "stop",
    "compte",
    "account",
    "carte",
    "card",
    "finissant",
    "ending",
    "in",
    "par",
    "eur",
    "usd",
    "gbp",
    "suivi",
    "tracking",
    "salle",
    "room",
];
const CURRENCIES: [&str; 8] = ["eur", "euro", "euros", "usd", "gbp", "chf", "dollars", "points"];

#[derive(Clone, Copy)]
struct Token {
    start: usize,
    end: usize,
}

/// The code of a notification, if there is one.
pub(crate) fn find(title: &str, text: &str) -> Option<String> {
    // Without letters, a title is the number of the one who sends it.
    let title = if title.contains(char::is_alphabetic) { title } else { "" };
    let text: Vec<char> = format!("{title}\n{text}").chars().map(plain).collect();
    let tokens = tokens(&text);
    let word = |at: usize| tokens.get(at).map_or_default(|token| slice(&text, *token));
    let announced: Vec<Token> =
        (0..tokens.len()).filter(|at| announces(&word, *at)).filter_map(|at| tokens.get(at).copied()).collect();
    let mut found: Option<(usize, String)> = None;
    let mut at = 0;
    while at < tokens.len() {
        let (code, last) = number(&text, &tokens, at);
        if let (Some(code), Some(first), Some(end)) = (code, tokens.get(at), tokens.get(last))
            && !is_something_else(&text, &word, at, last, (first.start, end.end), &code)
        {
            let distance = |word: &Token| {
                if word.end <= first.start { first.start - word.end } else { word.start.saturating_sub(end.end) }
            };
            let nearest = announced.iter().map(distance).min().filter(|distance| *distance <= NEAR);
            if let Some(distance) = nearest
                && found.as_ref().is_none_or(|(best, _)| distance < *best)
            {
                found = Some((distance, code));
            }
        }
        at = last + 1;
    }
    found.map(|(_, code)| code)
}

/// Without capitals and accents, one character for each.
fn plain(character: char) -> char {
    match character.to_lowercase().next().unwrap_or(character) {
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'à' | 'â' => 'a',
        'ç' => 'c',
        'ô' => 'o',
        'î' | 'ï' => 'i',
        'û' | 'ù' => 'u',
        '\u{a0}' | '\u{202f}' => ' ',
        other => other,
    }
}

/// The words and the numbers.
fn tokens(text: &[char]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (at, character) in text.iter().chain([&' ']).enumerate() {
        match (start, character.is_alphanumeric()) {
            (None, true) => start = Some(at),
            (Some(first), false) => {
                tokens.push(Token { start: first, end: at });
                start = None;
            }
            _ => {}
        }
    }
    tokens
}

fn slice(text: &[char], token: Token) -> String {
    text.get(token.start..token.end).unwrap_or_default().iter().collect()
}

fn announces(word: &impl Fn(usize) -> String, at: usize) -> bool {
    let (before, this, after) = (at.checked_sub(1).map_or_default(word), word(at), word(at + 1));
    if PHRASES.iter().any(|[first, second]| this == *first && after == *second) {
        return true;
    }
    WORDS.contains(&this.as_str())
        && !OTHER_BEFORE.contains(&before.as_str())
        // « code d’erreur »
        && !OTHER_AFTER.contains(&if after == "d" { word(at + 2) } else { after }.as_str())
}

/// The number that starts at this token, and its last token: some codes are written in two halves.
fn number(text: &[char], tokens: &[Token], at: usize) -> (Option<String>, usize) {
    let digits = |at: usize| {
        let token = *tokens.get(at)?;
        let word = slice(text, token);
        word.bytes().all(|byte| byte.is_ascii_digit()).then_some((token, word))
    };
    let Some((first, start)) = digits(at) else { return (None, at) };
    // Every number that follows closely: a phone number has more than two parts.
    let mut last = at;
    let mut end = first.end;
    let mut parts = vec![start];
    while let Some((next, part)) = digits(last + 1)
        && next.start == end + 1
        && text.get(end).is_some_and(|between| matches!(between, ' ' | '-' | '.'))
    {
        (last, end) = (last + 1, next.end);
        parts.push(part);
    }
    let is_dotted = text.get(first.end) == Some(&'.');
    let code = match parts.as_slice() {
        [whole] => Some(whole.clone()),
        [left, right] if left.len() == right.len() && matches!(left.len(), 3 | 4) && !is_dotted => {
            Some(format!("{left}{right}"))
        }
        _ => None,
    };
    (code.filter(|code| LENGTHS.contains(&code.len())), last)
}

/// A price, a date, a phone number, the number of an order…
fn is_something_else(
    text: &[char],
    word: &impl Fn(usize) -> String,
    first: usize,
    last: usize,
    (start, end): (usize, usize),
    code: &str,
) -> bool {
    let character = |at: Option<usize>| at.and_then(|at| text.get(at)).copied().unwrap_or(' ');
    let is_digit = |at: Option<usize>| character(at).is_ascii_digit();
    let previous = first.checked_sub(1).map_or_default(word);
    let is_glued_before = match character(start.checked_sub(1)) {
        '+' | '#' | '$' | '€' | '£' | '/' | '@' | '_' | '*' | '=' => true,
        ':' | '.' | ',' => is_digit(start.checked_sub(2)),
        // Google writes G-123456.
        '-' => previous != "g",
        _ => false,
    };
    let is_glued_after = match character(Some(end)) {
        '%' | '€' | '$' | '£' | '/' | '@' | '_' => true,
        ':' | '.' | ',' | '-' => is_digit(Some(end + 1)),
        ' ' => matches!(character(Some(end + 1)), '€' | '$' | '£' | '%'),
        _ => false,
    };
    let has_currency = character(start.checked_sub(2)) == '€' || CURRENCIES.contains(&word(last + 1).as_str());
    let is_other_number = OTHER_NUMBERS.contains(&previous.as_str());
    // A year, unless the word is just before it.
    let is_year = code.len() == 4 && (code.starts_with("19") || code.starts_with("20"));
    let is_said = matches!(previous.as_str(), "code" | "is" | "est" | "otp" | "passcode");
    is_glued_before || is_glued_after || has_currency || is_other_number || (is_year && !is_said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_found_in_real_messages() {
        for (title, text, code) in [
            ("Google", "G-482913 est votre code de validation Google.", "482913"),
            ("Google", "G-482913 is your Google verification code. Don't share it.", "482913"),
            ("Ameli", "Votre code de vérification est 048213. Il est valable 10 minutes.", "048213"),
            ("Banque", "Code : 48291337 pour valider votre achat de 45,90 EUR chez SNCF.", "48291337"),
            ("36665", "Votre code de sécurité à usage unique : 7731", "7731"),
            ("WhatsApp", "Votre code WhatsApp : 482-913\nNe le partagez pas", "482913"),
            ("Telegram", "Login code: 48291. Do not give this code to anyone.", "48291"),
            ("Microsoft", "Use 4829137 to verify your account", "4829137"),
            ("Doctolib", "482 913 est votre code Doctolib", "482913"),
            ("PayPal", "Your one-time password is 482913, valid until 10:45", "482913"),
            ("Impôts", "Votre mot de passe temporaire est 90817263", "90817263"),
            ("Steam", "Your code is 2031", "2031"),
            ("Apple", "Your Apple ID code is: 482913.\n\n@apple.com #482913", "482913"),
            ("Free", "Ne communiquez ce code à personne. 482913", "482913"),
            ("Maman", "Le code de l’immeuble c’est 4512", "4512"),
        ] {
            assert_eq!(find(title, text).as_deref(), Some(code), "{text}");
        }
    }

    #[test]
    fn what_only_looks_like_a_code_is_left_alone() {
        for (title, text) in [
            ("Amazon", "Votre commande 402913 est arrivée"),
            ("La Poste", "Votre colis 48291337 arrive demain. Code postal : 75011"),
            ("Boutique", "Code promo 482913 : -20 % jusqu’au 24/12/2026"),
            ("Shop", "Use promo code 482913 before 12/24/2026"),
            ("Banque", "Paiement de 1250 € avec le code de ta carte"),
            ("Bank", "A payment of $1250 was verified. Authentication done."),
            ("Banque", "Vérification : achat de 1250,00 EUR par carte finissant par 4829"),
            ("Travail", "Vérification du dossier 48291 terminée"),
            ("Paul", "Rappelle-moi au 06 12 34 56 78 pour le code"),
            ("Paul", "Le code ? Appelle le 0612345678"),
            ("Paul", "code: call +33612345678"),
            ("Info", "Répondez STOP au 36111. Code de la route : révisez"),
            ("Agenda", "Revue du code le 23/12/2026 à 14:30"),
            ("Agenda", "Code review 2026-12-23"),
            ("Agenda", "Réunion code en 2026"),
            ("Paul", "On se voit en 2026 ?"),
            ("Paul", "J’ai fait 12500 pas"),
            ("Erreur", "Code d’erreur 40412"),
            ("36665", "Votre code de sécurité a été modifié"),
            ("+33 6 12 34 56 78", "C’est quoi le code ?"),
            ("Mairie", "Le code postal est 75011"),
            ("GitHub", "Verification of version 1.4829.1 failed"),
            ("GitHub", "code abc123456"),
            ("", ""),
        ] {
            assert_eq!(find(title, text), None, "{text}");
        }
    }

    #[test]
    fn a_code_is_near_the_word_that_announces_it() {
        let far = "bla ".repeat(20);
        assert_eq!(find("", &format!("Le code arrive. {far} 482913")), None);
        assert_eq!(find("", "Réservation 731842 : ton code est 482913").as_deref(), Some("482913"));
    }
}
