# SDK 1.0 compatibility promise

The SDK version and git release tag use semantic versioning. Pin `v1.0.0` (or a later
compatible release) for reproducible app and client builds. The 1.x line preserves documented
public Rust library APIs and app runtime contracts; add capabilities without breaking existing
consumers. Remove or change a stable API only in a new major version, with migration notes.

- [App contract](app-contract.md): launcher entry and app lifecycle, keyboard/display, theme,
  text and status integration.
- [Protocol v1](protocol-v1.md): envelope framing, field numbers, enums, engine calls and frame
  decoder. Wire version remains 1; release version is independent of the wire version.
- [Developer kit](developer-kit.md): generator, local simulator, CLI and compatibility checks.

Supported megaLink transports are USB debugging, local simulator and paired Wi-Fi. Both ends
can negotiate capabilities; the server's access grant is authoritative. BLE is experimental,
not a 1.0 support promise. No automatic downgrade of authenticated transports on failure.

For changes to 1.x, test native and ARM64 builds, fixed v1 wire/frame fixtures, typed engine
payload fixtures, and fresh-session recovery after interrupted commands. Add fixtures before
introducing a new public protocol operation. Do not rewrite old fixtures to make changed
field numbers pass. Document new capabilities and preserve the behavior of old peers.
