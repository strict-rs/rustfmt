### Before any edit

Apply these gates in order before editing the repository, including tests:

1. [Prohibited text](#prohibited-text): stop if the change requires the agent to author prohibited
   text.
2. [Reviewer](#reviewer): require a named reviewer unless the change qualifies for the
   local-development exception.

If investigation reveals a new output category or owner, reapply the relevant gate before the next
edit. For a mechanical rewrite, follow [Mechanical rewrites](#mechanical-rewrites) before the first
mutation.
