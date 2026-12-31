# adiva-extension

For the program of an ADiva extension, written in Rust: the messages between the program and ADiva, the loop that reads and writes them, and an ADiva for tests.

```toml
[dependencies]
adiva-extension = { git = "https://github.com/AniDedej/ADiva-IDE-Releases" }
```

`cargo doc --open` shows how to begin. A program in another language can speak the same messages: they are JSON-RPC 2.0 over stdin and stdout, in packets with a `Content-Length`, as in the Language Server Protocol.

This is a preview. The messages may still change with a new version of ADiva.

The crate is under MIT-0: use it in your own extension, open or closed, without naming us.
