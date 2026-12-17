# mirui-live

Transport-agnostic live hot-reload and bidirectional mirroring extension for `mirui` & `mirvm`.

## Feature Layers

- **`default-features = false` (`wire`)** — Pure `core` (`#![no_std]`, zero `alloc`): canonical streaming COBS + CRC16 framing, `ByteStream` / `PacketStream` / `LiveLink` transport traits, and typed zero-copy `WireMessage` codecs (`wire::{appearance, capabilities, mirror, module, session}`).
- **`alloc`** — Adds heap-backed manifest types (`manifest::DeviceManifest`) without enabling the full device or host runtime.
- **`device` (default enables `["device", "mirvm?/mirx-api"]`)** — `#![no_std]` + `alloc` runtime `device::LiveHost` & `device::LivePreview` for ESP32, NuttX, LinuxFb, SDL, wgpu, or any `mirui::app::App`:
  - `.mirx` dynamic module hot-reload with `Model` state preservation and transfer watchdog timeout
  - Live Theme, `ColorToken`, Locale, Playback, X-Ray, and remote Pointer control
  - **Bidirectional Mirroring**: real ECS `ComputedRect` layout snapshots (`QueryLayout` → `LayoutSnapshot`), live device-to-host VM `Model` delta pushing (`ModelDelta`), and physical pointer mirroring (`DevicePointer`)
- **`std` / `host`** — `std` `host::HostClient` with `Hello`/`Welcome` capability negotiation, sliding-window chunk uploads, `seq`-matched ACKs, and built-in `SerialLink` (USB-CDC / UART) + `TcpLink` (`TCP_NODELAY`) transports.
- **`preflight`** — Convert a decoded device manifest into native support records for `mirvm::Module::native_issues`. This works with `alloc` independently of the transport.

## Transports

- **UART / USB-CDC / Bluetooth SPP / TCP / SPI stream**: implement `wire::ByteStream` and wrap in `wire::CobsLink`.
- **BLE GATT / UDP / WebSocket / ESP-NOW**: implement `wire::PacketStream` and wrap in `wire::PacketLink`.

## Device firmware

The default device build includes the `mirx` script namespace. For firmware
that uses MIRX only as a container or asset format, select
`default-features = false` and `features = ["device"]` on `mirui-live`.
If the firmware also uses `mirvm` directly, select
`default-features = false` and `features = ["builtins"]` there as well.
A module that imports the `mirx` namespace requires a host with that API.

At transfer completion, the device checks the module's native imports against
the installed VM before changing the preview or theme. A missing or incompatible
API returns a failed `ModuleStatus` with the namespace in its message.
The current preview stays active, so the host can retry with a compatible module.

## Device logs

Use the same macros in firmware and loaded modules. For example, a device
can keep its usual application sink while a Live session observes events.

```rust,ignore
app.with_log(local_sink);
live.attach(&mut app);
mirui::info!(target: "sensor", "reading {}", value);
```

Both attachment methods subscribe to the process-wide mirui logger. The
compile-time ceiling and runtime level still apply. Every attached host
with a successful handshake receives events from the whole process. Only
expose the link to trusted peers and keep secrets out of log messages.
Dropping the host removes its subscription. The next handshake discards
queued records from the previous session.

With `mirui/log-max-level-off`, attachment skips the listener and queue.
Explicit protocol diagnostics through `LiveHost::send_log` remain available.

With logging enabled, each host reserves a 728-byte ring buffer at attachment
(enough for four max-length 180-byte records plus framing, or a larger burst of
shorter messages). Formatting writes directly into a bounded UTF-8 buffer. No
transport I/O runs in a sink callback. `poll` and `tick` send at most one
record after control replies, outside active uploads. Overflow evicts the oldest
messages to keep recent ones. When a write fails on a busy link, the head record
stays queued and logging retries after 250 ms. A warning summarizes losses when
the queue drains. Delivery is best effort.

`HostEvent::Log` carries the mirui level (1–5, error through trace) and
up to 180 bytes of text including the target prefix. Smaller frames shorten
the text at a UTF-8 boundary. The frame sequence identifies the accepted
`Hello`. Direct startup diagnostics can use sequence zero before a session.

## Rendering on the device

Loading a module and presenting a frame have separate results. A preview can take
a new drawing path after an input event. `LiveHost::tick` returns the outcome of
the actual frame in `LivePollReport::step`. A skipped step has no outcome. Only
successful presentations count towards the frame rate.

After a handshake, `HostEvent::RenderStatus` reports a new drawing error and
clears it on the next successful presentation. The diagnostic is display text.
The host does not parse it to infer device capabilities. Idle steps, temporary
surface unavailability and pending resources leave the last status intact.
Reconnecting reports any active error again.

On the wire, `RenderStatus` (0x8b) carries the sequence of the current `Hello`
and one length-prefixed UTF-8 string with a one-byte length. An empty string
indicates recovery. Ignore events for earlier sessions.

The device linker also works without a compiler catalog. If the host needs
name-based lookup through `ApiCatalog`, enable `native-catalog` on `mirvm`.
Cargo combines build features across dependencies. Inspect the resolved
set with `cargo tree -e features -i mirvm` in the firmware project.

## A device for a known set of scripts

Generate a profile from every compiled module the firmware needs to support.

```bash
mircc native-profile panel.mirx clock.mirx --out firmware/src/device.rs
```

In the firmware entry point, attach Live once with that selection.

```rust
live.attach_with_profile(&mut app, include!("device.rs"))
    .set_vm_limits(mirvm::VmLimits::mcu_standard());
```

The profile fixes the available native calls at build time. Modules can still
change at runtime if they use a subset of those calls and match the native API
versions and fingerprints. A failed import reports its original namespace and
local ID in `ModuleStatus`, for example `cannot link native call mirx#13`.
The running preview and theme survive a rejected upload. Rebuild the profile
and firmware when the collection requires additional calls.

Use `live.attach(&mut app)` to keep all calls in the standard namespaces
enabled by Cargo. Both attachment paths use the same wire format.

Both methods return the app's VM. Set its execution budgets before the first
transfer. The MCU preset allows a shared 4 KiB value stack and up to 8 KiB
each of strings and vectors per module. The independent
`LiveLimits::mcu_256k()` transport preset accepts modules up to 64 KiB.
With a heap probe, it also checks for 24 KiB of headroom beyond the incoming
payload at admission. For packages at least half the limit, a fresh buffer
can reserve the full limit when the probe confirms there is room. If that
allocation fails, the receiver tries the exact size. This leaves space for a
larger edit when the running UI would otherwise fragment the heap.
The VM shares the verified receive buffer. After a
successful reload the receiver can reuse one retired buffer if the VM has
released it. The free heap already excludes that buffer, so a fitting edit
only needs the additional headroom. Aborting a transfer or opening a new
session returns the spare to the heap. Measure peak usage with real packages.

For a board with stable memory mappings, use
`live.with_module_storage(store, ram_limit)` and set `limits.max_module_bytes`
to the capacity of one slot. Larger uploads go straight to the store. A
smaller one can also take that path if RAM is tight. Reserve two independent
versions and a private key named `mirui-live.incoming`. After checking the
transfer checksum Live commits the bytes, opens the immutable snapshot,
removes its temporary name and verifies the mapped bytes. Running modules
and borrowed assets keep their own mappings until their last use. The
device's boot selection stays unchanged.

A successful `Hello` returns a nonzero session. Both clients use a fresh
`TransferId` for each upload within that session. Low-level Rust senders can
get one from `HostClient::next_transfer_id`. Include it in Begin, Chunk,
Commit and Abort. An ACK confirms the contiguous prefix received, including
bytes buffered by the storage driver. Within a window, a later ACK also
confirms the earlier chunks. On silence, both clients replay only the
unconfirmed suffix up to twice at 650 ms intervals, within the default
2,500 ms idle timeout. Only Commit publishes the stored bytes.
Retry a lost commit reply with the same transfer, entry and appearance.
The board can repeat its last result without mounting again. Packet sequences
still identify individual requests. Preview indices and counts are 16-bit
values. A missing index is an error. Preview selection uses the current
session and a transfer number of zero in the ACK. Wait for the matching
sequence, index and successful status before refreshing the displayed layout.

Choose a stable module token for each project. The host retains state only
when the token and module name match, so independent projects can use the
same exported symbols without sharing model values.

Use `LivePreview` for a device dedicated to running uploaded projects.
Its builder must recreate the same VM profile, fonts and services on the
supplied surface. Once the package, imports and requested entry are valid,
a project change can release the previous app's component pools and layout
caches. This also applies when an edit replaces the entire set of model
names. An ordinary edit keeps the app, including edits between two stateless
modules. A failed launch remounts the previous project in a fresh app when
a checkpoint was taken.

A checkpoint carries model fields that can outlive their VM. Local UI
state resets on rebuild. If the model holds VM-owned values such as a
string, Live keeps that VM for rollback and switches in place. A device
short of receive memory can also take a checkpoint before accepting the
first chunk. Hosts that own additional app resources can call `LiveHost::tick`
on their app directly to keep that app for its entire lifetime.

## Check the connected device

After `HostClient::hello`, check `Caps::NATIVE_MANIFEST` in the reply and
use `HostClient::query_caps` to fetch the current session's manifest. The
timeout covers all pages. Decode the returned bytes with
`manifest::DeviceManifest::decode`. A device streams its installed calls
directly from the VM, including extensions and component query IDs.

Compare the complete package length with `DeviceInfo::max_module_bytes`.
With `preflight` enabled, pass the result of `DeviceManifest::native_support`
to `Module::native_issues` to check the final imports. Two devices can have
the same namespace fingerprint and different selections. A new handshake
invalidates the previous result. If support is unknown, pause automatic
transfers until you can verify the current device.
