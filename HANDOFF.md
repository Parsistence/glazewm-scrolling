# Handoff

State of unmerged work, for picking it up in a later session. `IDEAS.md` describes the ideas themselves.

## State

Work in progress on the open items in `IDEAS.md` ("For future exploration"). `feat/scrolling-layout` has only documentation changes from it; code is on local `idea/*` branches, based on `feat/scrolling-layout`. None are merged or pushed.

| Branch | What | Status |
| --- | --- | --- |
| `idea/focus-modal-dialog` | Focus the dialog of a disabled window instead of the window. | In progress |
| `idea/preview-shadows` | Preview shadows that match the real ones when a slide starts and ends. | In progress |

## How to resume

1. `git branch --list 'idea/*'`, then `git log --oneline feat/scrolling-layout..<branch>`.
2. Before committing on a branch: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-features`.
