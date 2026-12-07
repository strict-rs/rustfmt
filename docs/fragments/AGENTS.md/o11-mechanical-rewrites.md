### Mechanical rewrites

Follow the rustc-dev-guide's [LLM guidance]. For a permitted mass rename or mechanical rewrite, find
an existing formatter, linter, or syntax-aware rewrite tool. If one exists, the next mutating action
must run it; do not edit target files first or reproduce its rewrite manually. If none exists,
explain that direct LLM rewriting is discouraged and ask before proceeding.

[LLM guidance]: https://rustc-dev-guide.rust-lang.org/llm-guidance.html

For `rustfmt`, use `cargo fmt`. Do NOT invoke `rustfmt` directly. The rustfmt repository is special
when it comes to formatting, `cargo fmt` has proper configuration to dogfood `rustfmt`'s formatting
on its own source tree.

DO NOT manually rewrite snapshot tests. `rustfmt` snapshot tests
are particularly sensitive because it has strict formatting stability guarantees. Direct the user to
the [#llm-mentoring Zulip] for help.
This restriction does not apply to mechanically regenerating an expectation for a user-authored
diagnostic as described in [Prohibited text](#prohibited-text).

If a request conflicts with these rules, direct the user to the [#llm-mentoring Zulip] for help.

[#llm-mentoring Zulip]: https://rust-lang.zulipchat.com/#narrow/channel/606558-llm-mentoring/
