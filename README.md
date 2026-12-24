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
| [`megalink-web`](crates/megalink-web) | local Linux companion for viewing the paired device in a browser |

## Linux BLE

On a Cardputer with BLE advertising and an authenticated LE bond to the PC,
grant the PC access with `sudo /usr/lib/pupinos/megalinkctl ble-view PC_MAC`
or `ble-control PC_MAC`. With a helper that lists `ble-revoke`, repeat for
each bonded public address. Older helpers replace the entire list. Use
`ble-status` to list grants, `ble-revoke PC_MAC` before unpairing one peer,
and `ble-disable` to clear all grants. Wi-Fi wake enrollment is separate.

Use `megalink --ble DEVICE_MAC access state` or
`megalink-viewer --ble DEVICE_MAC` with the Cardputer's public Bluetooth
address. The desktop connection page also accepts the address in BLE.
The same megaLink messages travel over Linux LE credit-based channels
on PSM 0x81. Wireless display, control and idle rules apply.

## Use

Rust, static binaries. Pin a release tag:

```toml
[dependencies]
pupin-gfx = { git = "https://github.com/drobilica/pupin-sdk", tag = "v1.1.0" }
```

## Developer kit

Generate an app with `./tools/pupin-new NAME`. See the [developer kit](docs/developer-kit.md),
[app contract](docs/app-contract.md) and [protocol v1 contract](docs/protocol-v1.md) and [1.0 compatibility promise](docs/compatibility.md).

## Wi-Fi pairing

On CardputerZero, open **Settings → Developer → megaLink Wi-Fi** using the built-in keyboard.
Turn on Wi-Fi access, then select **Pair for viewing** or **Pair for control**. On the PC:

```sh
megalink --pair DEVICE_IP:7878 --name Laptop
megalink --wifi DEVICE_IP:7878 state
megalink-viewer --wifi DEVICE_IP:7878
```

Enter the eight-digit code shown on the CardputerZero. Select a paired device in Settings to
revoke it. Wi-Fi sessions follow the device's screen and Wi-Fi idle settings.

### Automatic connection on Linux

After pairing Wi-Fi and enrolling BLE, save both addresses of the same
device once. Both endpoints must answer with matching device labels,
protocol versions and grants. This pairing of addresses is your choice.
The device label alone cannot identify a board.

```sh
megalink --remember --wifi DEVICE_HOST:7878 --ble DEVICE_MAC
megalink --auto access state
megalink-viewer --auto
```

The private client store remembers one target and checks its Wi-Fi pin.
In `--auto` mode a BLE control session can turn Wi-Fi on once, including
after a manual radio shutdown. Use `--ble` alone to leave the radio off.
The CLI skips automatic wake and return for explicit Wi-Fi engine commands
other than `call:wifi:get`. While on BLE, the viewer and CLI check Wi-Fi
in the background. They switch between operations after two successful
state reads one second apart. With the display awake, the viewer also
checks that it can decode a full frame over Wi-Fi before leaving BLE.
Short commands can finish on BLE.
No background service runs after exit.

### Wireless recovery

On Linux, supply both addresses of the same device to enable BLE fallback.
Pair Wi-Fi and enroll the BLE bond separately first.

```sh
megalink --wifi DEVICE_IP:7878 --ble DEVICE_MAC access state
megalink-viewer --wifi DEVICE_IP:7878 --ble DEVICE_MAC
```

The CLI and viewer start on Wi-Fi. If Wi-Fi is unreachable or stalls mid-session,
they try BLE first on recovery. Pairing and access errors stop recovery.
A single address keeps retries on that transport. Each connection gets up to
three rounds. After a disconnect, the device label, protocol version and
access must still match. The CLI refreshes state and retries an interrupted
state, text, app list, engine list or full screenshot read once. The viewer
drops queued input and requests a fresh frame. Keys, wake requests and engine
calls are never replayed. If a reply was lost, check the result before
repeating the command. Streaming subscriptions end with their session.

## Browser viewer

On Linux, build `megalink-web` with `cargo build --locked -p megalink-web`. The device needs
a daemon built with pupin-sdk v0.19.1 or newer.

In the device's **megaLink Wi-Fi** settings, select **Pair for viewing**. Run the following
commands on the laptop, using the address shown on the device in place of `192.168.1.42`.
Enter the eight-digit code when the first command prompts.

```sh
./target/debug/megalink-web --pair 192.168.1.42:7878
./target/debug/megalink-web 192.168.1.42:7878
```

Open the printed loopback URL. The companion uses a separate browser pairing and the page
provides viewing only. Close the companion with Ctrl+C or let it exit after 20 seconds
without frame requests. Revoke **Browser viewer** in device Settings to end its access.

## License

[MIT](LICENSE). `pupin-gfx` includes the Spleen fonts (BSD-2-Clause,
[LICENSE.spleen](crates/pupin-gfx/assets/fonts/LICENSE.spleen)).
