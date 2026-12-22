# Getting help

SlimLLM 1.0.0 runs on Windows only (NVIDIA graphics cards). Issues on GitHub are the only support route.

- **Something does not work:** open a [bug report](../../issues/new?template=bug_report.yml).
  Include the output of `slimllm doctor` and the last lines of `slimllm errors`.
- **Your graphics card:** tell us what runs well (or not) with a
  [hardware report](../../issues/new?template=hardware_report.yml). This helps the list of
  tested cards grow.
- **Install and setup questions:** read the [quick start in the README](README.md) and
  [docs/SETUP.md](docs/SETUP.md) first; most first-run problems are covered there.
- **Security problems:** do not open an issue. See [SECURITY.md](SECURITY.md).

The app reports its own problems in `<data folder>/logs/errors.log`. Please check it before
you write, and leave out any API key or token.
