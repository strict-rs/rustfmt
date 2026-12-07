### Before pushing

After committing and before pushing, once ask the user to confirm understanding and testing of the
change and personal review of the complete diff after the latest change. Agent review does NOT
count. Remind the user to disclose LLM use in the PR description. Do not infer omitted
confirmations; PAUSE for any missing confirmation before pushing.

LLM-assisted contributions must be disclosed as described in the [policy's disclosure requirements].
Lying about or concealing LLM use is a Code of Conduct violation. The disclosure must describe the
extent and purpose of LLM involvement, including whether the LLM originated an idea or helped
implement or review it. The agent must not draft or rewrite the disclosure; the user must author it.

Do NOT add `Co-Authored-By` trailers to commits.

Remind the user to:

1. Follow LLM usage disclosure PR template (`.github/pull_request_template.md`). It is REQUIRED for
   PR descriptions.
2. Apply the `llm-assisted` label by writing `@rustbot label: +llm-assisted` command in PR
   description.

[policy's disclosure requirements]:
    https://forge.rust-lang.org/policies/llm-usage.html#disclosure-requirements
