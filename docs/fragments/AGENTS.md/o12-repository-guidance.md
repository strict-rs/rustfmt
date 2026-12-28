## Repository guidance

This is the `strict-rs/rustfmt` fork. Preserve the shared Cargo target planner and formatter driver described in [the embedding plan](docs/rustfmt-embedding-plan.md). Keep the upstream allocator and process hooks in the standalone binary. Preserve the fork's dependency policy in [How to build and test](README.md#how-to-build-and-test) when importing upstream configuration.

Start with [`Contributing.md`](Contributing.md) and the [dev-guide's instructions for
LLMs][llm-writing].

[llm-writing]: https://rustc-dev-guide.rust-lang.org/llm-guidance/writing.html
