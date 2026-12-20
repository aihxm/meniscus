## What and why

<!-- What does this change, and which problem does it solve? Link the issue if there is one. -->

## How it was tested

<!-- Commands run, hardware and Windows build, and what could not be tested. Pictures for anything visible. -->

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --all-targets --features tools -- -D warnings`
- [ ] `cargo test`

## Checklist

- [ ] No code injected into other processes, no Windows files patched, no administrator rights needed.
- [ ] New `unsafe` code that casts pointers or reads foreign memory has a `// SAFETY:` comment.
- [ ] Anything new that runs in the background respects the pace (`Asleep`, `Still`, `Lively`).
- [ ] `CHANGELOG.md` is updated for changes users will notice.
