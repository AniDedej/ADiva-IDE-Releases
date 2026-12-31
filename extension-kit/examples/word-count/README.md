# Word count

A command in the palette that counts the words of the open file. `extension.wasm` is built from `src/lib.rs`.

To build it again you need [Rust](https://rustup.rs). In this folder:

```sh
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/word_count.wasm extension.wasm
```

The source is under MIT-0. `extension.wasm` also holds code by others: keep `THIRD_PARTY_LICENSES.txt` beside it when you pass it on.
