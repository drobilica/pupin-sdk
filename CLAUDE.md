# pupin-sdk

Shared MIT crates for pupinOS software: `pupin-ui` (drawing, fonts, themes, widgets, input),
`megalink-proto` (device protocol, frame codec), later engine APIs and the client core.
Used by pupinUI and apps through Cargo git dependencies pinned to a `vX.Y.Z` tag; a release is
a tag. Protocol fields keep their tags forever; new fields and messages only add.

## Checks

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked --target aarch64-unknown-linux-musl
```

A change that users see is checked on the device through a consumer (pupinUI's `./deploy.sh`
built against the local checkout with a `[patch]` entry).

## How changes are made

The same loop on every machine and in every pupin repo (pupinOS, pupinUI, pupin-sdk, apt and the others):

1. **Change.** Small, focused commits. Don't overexplain. No code comments unless truly
   necessary (a measured hardware fact, the reason for a workaround, `SAFETY:`), and then one
   line. Docs and commit messages stay short.
2. **Test.** Run the checks above; they must pass with no warnings.
3. **Device check** when the change touches hardware, boot, packaging or anything the user
   sees on the screen: deploy to the test device and confirm it works there. Stopping and
   starting apps on the test device needs no confirmation: it is a dev device.
4. **Independent review.** Before every push, a fresh subagent reviews the diff
   (`git diff $(git merge-base origin/main HEAD)`, which includes uncommitted work) for correctness bugs. Give it the diff and the goal, not your
   reasoning or conclusions. Fix what it finds that is real, and rerun the tests.
5. **Push.** When 2-4 pass, commit and push to `main` without asking, then report the commit
   hash and what changed. Do not push failing, unverified or experimental work.
   Network and git commands run under `timeout`.

Work happens on more than one computer. `git fetch` before starting and push finished work
promptly, so the other machine does not build on a stale tree.
