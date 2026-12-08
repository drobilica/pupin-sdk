# pupin-sdk

Shared MIT crates for pupinOS software: `pupin-gfx` (drawing, fonts, themes, widgets, input),
`megalink-proto` (device protocol, frame codec), `pupin-engine` (engine host, client and each
engine's API), the `megalink` command line; later the client core.
Used by pupinUI and apps through Cargo git dependencies pinned to a `vX.Y.Z` tag; a release is
a tag. Protocol fields keep their tags forever; new fields and messages only add.

## Checks

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked --target aarch64-unknown-linux-musl --exclude megalink-viewer
```

The desktop-only X11 viewer is covered by native tests and Clippy, not the static device target.
On x86-64, set `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER=qemu-aarch64-static`
to execute ARM64 tests.

A change that users see is checked on the device through a consumer (pupinUI's `./deploy.sh`
built against the local checkout with a `[patch]` entry).

## How changes are made

The same loop on every machine and in every pupin repo (pupinOS, pupinUI, pupin-sdk, pupinRF, apt,
pupin-docs). The feature plan, the work queue and when to ask the owner are in pupin-docs
(`../pupin-docs/CLAUDE.md`, `docs/features.md`):

1. **Change.** Small, focused commits. Don't overexplain. No code comments unless truly
   necessary (a measured hardware fact, the reason for a workaround, `SAFETY:`), and then one
   line. Docs and commit messages stay short.
2. **Test.** Run the checks above; they must pass with no warnings.
3. **Device check** when the change touches hardware, boot, packaging or anything the user
   sees on the screen: deploy to the test device and confirm it works there. Stopping and
   starting apps on the test device needs no confirmation: it is a dev device.
4. **Independent review, once per feature.** When a feature is complete, one fresh subagent
   on the Fable model reviews the whole feature (`git diff` from where it started, uncommitted
   work included) for correctness, code best practices, maintainability (structure and names
   that read clearly without comments, so someone new ramps up quickly) and whether the task
   is actually done. Give it the goal and the diff, not your reasoning. Fix what is real and
   rerun the tests.
   Small fixes, docs and follow-ups to a reviewed feature get no review of their own.
   **Decisions** that come up along the way go to one fresh Fable subagent, given the question,
   options and constraints; its call stands. The owner is asked only for what needs their
   hands (hardware, reflash), public releases, secrets, deleting data or spending.
5. **Push and verify.** Follow the shared rule in pupin-docs using `./pupin push sdk`.
   Do not push failing, unverified or experimental work.

Work happens on more than one computer. `git fetch` before starting and push finished work
promptly, so the other machine does not build on a stale tree.
