# Project Goal: Fixing Issues and Refining UI
# Strict Agent Guardrails (MUST FOLLOW)
- **Stop Over-Reading:** Run at most **2** `read` or `grep` commands per turn before writing or editing Rust code.
- **Small Incremental Steps (~150 lines max):** Add no more than ~150 new lines per step (the total file can grow past 150 lines as features are added).
- **Compile After Every Edit:** Immediately run `cargo check --message-format=short` after every `.rs` file change and fix all errors before moving on.


