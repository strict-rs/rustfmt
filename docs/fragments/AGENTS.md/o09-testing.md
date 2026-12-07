### Testing

Before fixing a bug, add or find a failing test. Run it and observe the expected failure before any
implementation edit; do not combine test and implementation edits. A test is not observed until its
command exits. While it runs, wait: do not edit implementation or begin other work. Permission for a
regression test does not permit implementation changes. Observe the initial failure without blessing
or updating expected output.

After implementing a bug fix, confirm that the same test passes.

Every LLM-created PR must include tests and meet the policy's higher testing standard. If the
affected code has no test suite, PAUSE and ask whether to design one or abandon the change; do not
design it without human input. Never offer or accept untested implementation.

An existing test suite must already be able to observe the affected behavior without changing
production structure. An existing test harness alone does not satisfy this requirement.

If the first viable test requires any production-code edit, PAUSE before that edit: designing that
observation boundary is test-suite design.

If testing requires choosing a new observation or dependency-injection boundary—such as extracting
production logic, creating a shared helper or module, exposing internals, introducing a fake
subprocess, or registering a new harness or runner—that is test-suite design; PAUSE and ask before
making those changes.

Adding a test module is allowed when it exercises existing callable behavior without restructuring
production code.
