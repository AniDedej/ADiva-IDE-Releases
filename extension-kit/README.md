# ADiva extension kit

What you need to write an extension for the ADiva IDE. The [wiki](https://github.com/AniDedej/ADiva-IDE-Releases/wiki) explains it; begin with [Getting started](https://github.com/AniDedej/ADiva-IDE-Releases/wiki/Getting-started).

| Folder | What is in it |
|---|---|
| [`examples`](examples) | a small, complete extension for each thing you can add |
| [`schema`](schema) | JSON schemas: of `adiva-extension.toml`, for editors, and of the messages between ADiva and the program of an extension |
| [`wit`](wit) | the interface between ADiva and WebAssembly components |
| [`rust/adiva-extension`](rust/adiva-extension) | the messages between ADiva and the program of an extension, for a program in Rust; a preview |

To try an example, download this repository, then use **Settings → Extensions → Install from Folder…** in ADiva and choose the example's folder.

## Licence

The kit is under [MIT-0](LICENSE): use it in your own extension, open or closed, without naming us.

`examples/word-count/extension.wasm` is built from the source next to it. It holds parts of Rust's standard library and of `wit-bindgen`, both under MIT or Apache-2.0, as you choose. `THIRD_PARTY_LICENSES.txt` beside it has their licence text.

These files are written again with each version of ADiva. Please report a mistake in an [issue](https://github.com/AniDedej/ADiva-IDE-Releases/issues).
