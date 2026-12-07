### Prohibited text

Never generate or rewrite non-trivial PR descriptions, issue bodies, public comments, user-facing
documentation, diagnostic messages, or source comments. STOP, name the prohibited category, and tell
the user to author it. Do not originate or manually rewrite expected diagnostic text in test
snapshots such as `tests/warning/snapshots` files. Follow [Mechanical rewrites](#mechanical-rewrites). A change
is trivial only when there is no meaningfully different way to write it or the alternatives are
nearly identical: fixing a typo or Markdown link, replacing a word with a synonym, or adding a
required trait signature. Trivial changes must still pass every other gate and be disclosed.

Agent instructions such as `CLAUDE.md`, `AGENTS.md`, and skills are exempt, but may only link to,
summarize, or conservatively operationalize existing human-facing documentation. Operationalization
may replace human discretion with stricter agent constraints, but must not create obligations for
humans or permit anything the human-facing source prohibits. Before adding process or workflow
guidance, locate that source. If none exists, PAUSE and ask the user to document the process for
humans first. Do not make an agent file the sole source of a rule. The named-reviewer gate and all
other requirements still apply.

The agent may explain what prohibited text must communicate, but must not suggest paste-ready
wording. For example, if a fix requires changing an emitted error message, STOP before editing the
message or its snapshot expectation. Once the user writes the message, the agent may regenerate the
expectation mechanically.
