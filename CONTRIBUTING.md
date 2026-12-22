# Contributing

Thank you for looking at SlimLLM. It is a small project with one maintainer, so please open an
issue to talk about a larger change before writing it. SlimLLM 1.0.0 supports Windows only
(NVIDIA graphics cards).

## Build from source

You need Rust (stable, see `rust-toolchain.toml`), Git, the NVIDIA CUDA toolkit
and Visual Studio C++ build tools. Paths for your machine go in `.cargo/config.toml`.

```
git clone https://github.com/scotttheis/SlimLLM.git
cd SlimLLM
cargo build --release -p slimllm-cli
```

## Before you send a change

```
bash scripts/check.sh          # format, Clippy, tests and doc tests
bash scripts/check.sh --full   # also cargo audit and cargo deny
```

Keep changes focused, add or update a test for a fixed bug, and do not commit model files,
keys, personal paths or screenshots of private data.

## Licence

By contributing you agree that your change is released under the MIT licence in
[LICENSE](LICENSE).
