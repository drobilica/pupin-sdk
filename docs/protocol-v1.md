# megaLink protocol v1

The supported transports are the local debugging socket (ADB forwarding), local simulator
TCP and the paired Wi-Fi transport. BLE is experimental and not part of the stable contract.
The Wi-Fi transport uses authenticated encrypted records from `megalink-secure`; do not
send plaintext envelopes to a remote device or fall back to unauthenticated sessions.

## Framing and messages

Each plaintext record is a four-byte little-endian unsigned payload length followed by that
many bytes of protobuf `Envelope`. The payload limit is 1 MiB. A reader handles fragmented
and coalesced reads; close on a framing or decoding error. Field 1 is the request id (uint32).
The body is a protobuf oneof with the following field numbers.

| Tag | Message | Response / role |
|---:|---|---|
| 10 | Hello | Welcome |
| 11 | Welcome | Negotiated session information |
| 12 | Done | Successful command |
| 13 | Failure | Failed command |
| 20 | Key | Done |
| 30 | FramePull | Frame (pending until changed) |
| 31 | Frame | Frame update |
| 40 | TextPull | Text |
| 41 | Text | Screen text |
| 50 | Settle | Done |
| 51 | Until | Done |
| 60 | AppsPull | Apps |
| 61 | Apps | App list |
| 62 | AppStart | Done |
| 63 | AppStop | Done |
| 70 | StatePull | State |
| 71 | State | Device state |
| 72 | Mirror | Done |
| 73 | Wake | Done |
| 80 | EngineCall | EngineReply |
| 81 | EngineReply | Typed engine data |
| 82 | EngineWatch | Done |
| 83 | EngineEvent | Unsolicited, id 0 |
| 84 | EnginesPull | Engines |
| 85 | Engines | Engine names |

The canonical field definitions are [wire.rs](../crates/megalink-proto/src/wire.rs).
Engine payloads are the protobuf definitions in [pupin-engine](../crates/pupin-engine/src).
Field numbers and existing enum values must never be reused. Add new optional
fields/messages; unknown fields and body tags decode without failure; the server returns Unsupported for an unknown request body. Unknown enum
values are not valid commands. Do not infer permission from a feature bit.

Clients send Hello (version 1) first and await Welcome. Capability bits are mirror (1),
keys (2), text (4), apps (8), and engines (16). Welcome.access: 0 unreported, 1 local,
2 view, 3 control. A missing access field is not a grant. Requests use a nonzero id,
responses echo it, and unsolicited engine events use id 0. Treat disconnect or timeout
after a mutation as an uncertain result, not as permission to repeat it. On reconnection,
negotiate again and request current state and a fresh keyframe.

## Display frames

For CardputerZero, frames are 320 × 170 RGB565 little-endian pixels, 640 bytes per row.
A Frame contains a sequence, keyframe flag, sorted non-overlapping row runs and an LZ4
raw block. The block decompresses to exactly 640 bytes per listed row, in run order.
XOR those bytes into the previous frame; start from zero for a keyframe.
An outstanding FramePull remains pending while the framebuffer is unchanged; a replacement pull can receive Busy.
A missing or repeated delta is rejected without modifying the frame. Request a new
keyframe when the sequence is lost. Different valid LZ4 encoders need not emit identical bytes.

## Compatibility

Fixed, independently encoded v1 vectors in the protocol crate cover request and response
field numbers, an unknown-field extension and keyframe/delta decoding. Verify old vectors
against new code rather than regenerating fixtures when changing the protocol. Transport
failure tests exercise truncated responses and fresh session recovery. Never treat hardware
connectivity or power consumption as verified by protocol fixtures.
