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

Coming next: a client core shared by desktop
and phone apps, a desktop viewer and an offline simulator.

## Use

Rust, static binaries. Pin a release tag:

```toml
[dependencies]
pupin-gfx = { git = "https://github.com/drobilica/pupin-sdk", tag = "v0.11.0" }
```

## License

[MIT](LICENSE). `pupin-gfx` includes the Spleen fonts (BSD-2-Clause,
[LICENSE.spleen](crates/pupin-gfx/assets/fonts/LICENSE.spleen)).
