# pupin-sdk

The shared building blocks of [pupinOS](https://github.com/drobilica/pupinOS) software: apps,
the home screen ([pupinUI](https://github.com/drobilica/pupinUI)), system services and the
tools that talk to a device. Everything here is MIT licensed, so anything can build on it.

| Crate | What |
|---|---|
| [`pupin-gfx`](crates/pupin-gfx) | drawing, Spleen fonts, themes, widgets and keyboard input for the 320x170 RGB565 panel of the M5Stack CardputerZero; `theme::system()`, the theme chosen in Settings; `screen_text` for megaLink (`examples/hello.rs` is a whole app); a desktop simulator window (feature `sim`) |
| [`megalink-proto`](crates/megalink-proto) | the protocol between a device and its clients: length-prefixed protobuf messages (keys, frames, screen text, apps, state) and the frame codec (changed rows, XOR with the previous frame, LZ4); no I/O |
| [`pupin-engine`](crates/pupin-engine) | engines: small on-device services that each own one area (power, display, Wi-Fi, Bluetooth, sound) and that every UI, on the device or remote, calls the same way. The host they run in, the client UIs use, and each engine's typed API |
| [`megalink`](crates/megalink) | command line for a device over USB debugging: `megalink key:right until:">Terminal" shot:screen.png`, `megalink call:test:ping`; `megalink --help` lists the steps and engine APIs |

| [`megalink-client`](crates/megalink-client) | shared ADB and TCP connection, request framing and session lifetime |
| [`megalink-server`](crates/megalink-server) | shared Linux protocol server used by pupinOS and the simulator |
| [`megalink-sim`](crates/megalink-sim) | real Linux pupinUI and apps with virtual input and screen, same-user loopback and simulated engines |
| [`megalink-viewer`](crates/megalink-viewer) | live 1:1 screen, PC typing and clickable keyboard over USB or local simulation |

## Use

Rust, static binaries. Pin a release tag:

```toml
[dependencies]
pupin-gfx = { git = "https://github.com/drobilica/pupin-sdk", tag = "v0.11.0" }
```

## Simulator and viewer

Build pupinUI for Linux with `cargo build --no-default-features` in its checkout. Build the
SDK tools with `cargo build -p megalink -p megalink-sim -p megalink-viewer`.

```sh
megalink-sim --ui /path/to/pupinUI/target/debug/pupinui --port 7878
megalink --connect 127.0.0.1:7878 state
megalink-viewer --connect 127.0.0.1:7878
megalink-viewer -s CARDPUTER_SERIAL
```

Pass `--apps DIR` to the simulator to include desktop entries for native Linux builds of the
apps. The simulator starts a private home and separate engine sockets for each run.

The viewer uses the existing CardputerZero photo in `~/.cache/pupinrf/cardputerzero-front.png`
when present. You can give it a different PNG with `--photo PATH`. The companion `.txt` file
contains the panel's horizontal position, vertical position and integer scale in pixels.
Use `--bare` for the built-in keyboard below the undecorated panel.

## License

[MIT](LICENSE). `pupin-gfx` includes the Spleen fonts (BSD-2-Clause,
[LICENSE.spleen](crates/pupin-gfx/assets/fonts/LICENSE.spleen)).
