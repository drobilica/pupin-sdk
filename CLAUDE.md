# pupin-sdk

Shared MIT crates for pupinOS software: `pupin-gfx` (drawing, fonts, themes, widgets, input),
`megalink-proto` (device protocol, frame codec), `pupin-engine` (engine host, client and each
engine's API), the `megalink` command line; later the client core.
Used by pupinUI and apps through Cargo git dependencies pinned to a `vX.Y.Z` tag; a release is
a tag. Protocol fields keep their tags forever; new fields and messages only add.

## Checks

```sh
./tools/test-pupin-new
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

Follow the shared workflow and owner approval rules in [pupin-docs/CLAUDE.md](../pupin-docs/CLAUDE.md).
The work queue is in [pupin-docs/docs/features.md](../pupin-docs/docs/features.md).
