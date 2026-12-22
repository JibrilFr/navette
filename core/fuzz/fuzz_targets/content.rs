//! Whatever a compromised device encrypts, reading the content never panics nor writes more than it received.
#![no_main]

use libfuzzer_sys::fuzz_target;
use navette_core::content_reader::ContentReader;

fuzz_target!(|input: (Vec<u8>, Vec<u8>)| {
    let (first, second) = input;
    let mut reader = ContentReader::default();
    let mut output = Vec::new();
    let read = reader
        .push(&first, &mut output)
        .and_then(|()| reader.push(&second, &mut output));
    assert!(output.len() <= first.len() + second.len());
    if read.is_ok() {
        let _ = reader.finish();
    }
});
