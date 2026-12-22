# Fuzzing

Millions of random messages are thrown at everything that reads data from outside, looking for a crash or for a
message that has two encodings. It needs Linux or macOS, the nightly toolchain and
[cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz):

```sh
cd core
cargo +nightly fuzz run decode
cargo +nightly fuzz run content
```

It runs for a minute on each pull request, and longer every week (`.github/workflows/fuzz.yml`).
