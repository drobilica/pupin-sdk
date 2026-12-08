# Pupin developer kit

Build a Rust framebuffer application without writing a launcher or a remote-control service.
The starter opens every keyboard, uses the system theme, waits for events instead of polling,
answers screen-text requests, and closes on double Escape.

## Start an app

From the SDK checkout:

```sh
./tools/pupin-new fruit-counter
cd fruit-counter
cargo build
cargo build --release --target aarch64-unknown-linux-musl
```

Use `--local-sdk` instead of a released git dependency when testing SDK changes locally.
The generator refuses an existing directory. Commit `Cargo.lock` after the first build.
The app's desktop entry installs alongside the binary; see [app contract](app-contract.md).

## Test without a board

Build pupinUI natively from its checkout and build `megalink-sim` and `megalink` from the SDK.
Use absolute paths for the simulator's UI binary and the generated app executable.

```sh
# From the SDK checkout:
cargo build --locked -p megalink-sim -p megalink
# In the generated project after cargo build:
mkdir -p sim-apps
sed "s|^Exec=.*|Exec=\"$PWD/target/debug/fruit-counter\"|" fruit-counter.desktop >sim-apps/fruit-counter.desktop
/path/to/pupin-sdk/target/debug/megalink-sim --ui /path/to/pupinUI/target/debug/pupinui --apps "$PWD/sim-apps"
```

Use the loopback address printed by the simulator in another terminal:

```sh
/path/to/pupin-sdk/target/debug/megalink --connect 127.0.0.1:PORT apps start:fruit-counter until:Apples key:enter text
/path/to/pupin-sdk/target/debug/megalink --connect 127.0.0.1:PORT stop
```

The simulator provides fixtures for engines; it is not a hardware simulator. Never expose its
plain loopback connection to a network. Real Wi-Fi sessions use explicit device pairing and
authenticated encryption. See [protocol contract](protocol-v1.md) for wire compatibility.

## Compatibility and adverse links

Run `cargo test --workspace --locked` and the SDK workspace Clippy and ARM64 checks.
Fixed v1 wire vectors are in `crates/megalink-proto/tests/fixtures`; client tests exercise
interruption and fresh-session recovery. Use bounded deadlines, distinguish failed requests from
confirmed completion, and do not blindly replay mutations after a disconnect. A successful
simulator test does not prove physical BLE reliability, battery life or reconnect latency.
