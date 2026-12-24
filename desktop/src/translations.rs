//! Checks that every text of the interface has a French translation: Slint silently shows the English one otherwise.

use std::fs::{read_dir, read_to_string};
use std::path::Path;

/// The first text of each `@tr("…")`, with the component it is in, or with the context that is given to it.
fn texts(source: &str) -> Vec<(String, String)> {
    let mut component = "";
    let mut found = Vec::new();
    for line in source.lines() {
        let words = line.strip_prefix("export ").unwrap_or(line);
        if let Some(rest) = words.strip_prefix("component ").or_else(|| words.strip_prefix("global ")) {
            component = rest.split(' ').next().unwrap_or_default();
        }
        let after = line.split("@tr(\"").skip(1);
        found.extend(after.filter_map(|text| {
            let mut parts = text.split('"');
            let (first, then, second) = (parts.next()?, parts.next().unwrap_or_default(), parts.next());
            let (context, text) = if then.trim() == "=>" { (first, second?) } else { (component, first) };
            Some((context.to_owned(), text.to_owned()))
        }));
    }
    found
}

#[test]
fn every_text_is_translated() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"));
    let french = read_to_string(directory.join("lang/fr/LC_MESSAGES/navette-desktop.po")).unwrap();
    let mut count = 0;
    for file in read_dir(directory.join("ui")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "slint") {
            continue;
        }
        for (component, text) in texts(&read_to_string(&path).unwrap()) {
            let entry = format!("msgctxt \"{component}\"\nmsgid \"{text}\"\n");
            assert!(french.contains(&entry), "not translated: {component}, {text}");
            count += 1;
        }
    }
    assert!(count > 100);
    assert!(!french.contains("msgstr \"\"\n\n"), "a translation is empty");
}
