## Add the parser dependency

Extend `[dependencies]` in the independent `stask/Cargo.toml`. Keep `publish = false`. If the tests already use `template-core`, move its declaration from `[dev-dependencies]` when the handler needs it at runtime. Match the `bpaf` and `template-core` sources used by `template-stask` so the parser and handler share types. Check each provider on its declared index before refreshing `stask/Cargo.lock`. The runner prefers strict packages at every product stage. During initial publication, a compatible upgrade provider can supply a package that has no strict release yet.

```toml
[dependencies]
bpaf = { version = "0.10.2", registry = "cargo-strict", default-features = false }
template-core = { version = "0.17.2", registry = "cargo-strict" }
template-stask = { version = "0.17.2", registry = "cargo-strict" }
thiserror = { version = "2.1.2", registry = "cargo-strict" }
```

Let the strict runtime select its compatible derive on the same index. Patch incoming requests for the runtime at their original sources. Leave the upgrade runtime paired with its own exact derive wherever an upstream consumer requires it. Refresh the runner lock and inspect the selected package IDs.
