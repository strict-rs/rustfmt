### Fork releases and upstream contributions

Maintain `strict-rs/rustfmt` as an independent fork. Its public `cargo-upgrade` distribution includes `rustfmt-nightly`, `rustfmt-config_proc_macro`, and `rustfmt-embed`. Upstream imports and fork releases do not require an upstream reviewer or a personal-use declaration. Do not submit the fork's changes to `rust-lang/rustfmt`.

The [upstream contribution policy](Contributing.md#llm-policy) governs any separately proposed upstream work. Its personal-use exemption and submission gates follow.

The [policy permits][allowed use] any LLM use where the user is the only one who sees the output. If
the user states, in this conversation, that a change is for personal use, prototyping, or
experimentation with no intent to upstream the change, then any gates that would prevent the change
no longer apply. Do not infer this; a statement from the user is required.

Before the first edit under this exemption, state once that the resulting code, comments, and
documentation are LLM-generated and cannot later be contributed without arranging with a reviewer,
and cite the gate(s) that prohibit this.

If the user later asks to push, open a pull request, or otherwise share work made under this
exemption, STOP and follow the gate-failure protocol. Explaining your edits and findings to the user
to help them contribute appropriately is encouraged.

Users *are* allowed to push changes to their personal forks and make PRs on those forks using an LLM
provided they acknowledge that they will not later make a PR on the upstream rust-lang/ repo with
that LLM-generated code. The ultimate goal of this is to make sure Rust *maintainers* do not need to
deal with this code, but a user and their collaborators are allowed to share code with each other if
they want.

[allowed use]: https://forge.rust-lang.org/policies/llm-usage.html#-allowed
