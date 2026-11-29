# ShareDash

Local file transfer between Android phones, between a phone and a Windows PC, and between Windows PCs.

ShareDash includes a native Windows desktop application built with Rust and GPUI, an interactive terminal client, and a Jetpack Compose Android companion. Devices exchange files directly over reachable local connections; no cloud account is required.

**Status:** early development. The Rust package is version `0.1.0`. Hardware support and throughput depend on the device, cable, network adapter, and operating system.

[Desktop guide](DESKTOP_GUIDE.md) · [Architecture](HOW_IT_WORKS.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## A transfer using both connections

![The Galaxy A56 sender shows separate USB and Wi-Fi progress rings while the Windows GUI shows the same incoming file.](assets/sharedash-transfer.png)

A Galaxy A56 sent **1 GiB to Windows in 9.71 seconds**, averaging **110.6 MB/s (105.5 MiB/s)**. USB tethering carried 372 MiB and 5 GHz Wi-Fi Direct carried 652 MiB. The received file’s SHA-256 matched the original. The app screens show live rates partway through the transfer. [More benchmarks in both directions](#simultaneous-usb-tethering-and-wi-fi-direct-benchmarks)

## Capabilities

| Area | Current implementation |
| --- | --- |
| Desktop interface | Connection assistants, device details, native file and folder selection, transfer progress, and incoming-transfer status |
| USB connections | Android USB tethering or ADB port forwarding |
| Wireless connections | Phone-hosted Wi-Fi Direct, a Windows hotspot fallback for phone-to-PC setup, and local IP discovery for PC-to-PC |
| Multipath sending | Concurrent chunk workers across available USB and Wi-Fi targets |
| Folder transfer | Windows packages a selected folder into a ZIP. Android walks the selected folder tree and sends its files individually. |
| Progress | Bytes transferred, average send speed, estimated time remaining, and per-channel statistics |
| Integrity | CRC32 checks on the desktop HTTP chunk path; separate binary-protocol modules provide encryption and cryptographic hash utilities |

Multipath can use both connections, but it is not guaranteed to outperform the faster single connection. ShareDash's desktop HTTP transfer path does **not** provide application-level end-to-end encryption. See [Security](SECURITY.md) for the current trust boundary.

## Intentional behavior to preserve

The CLI is a working reference. Keep app-specific changes in the Android app and Windows GUI, and preserve the CLI’s connection flow and existing HTTP responses.

Use these behaviors as regression checks when changing discovery, pairing, transfer workers, or either UI. If a path looks redundant or stops working, check which device and connection state used it in the last working release before removing it. Update this section when a product decision deliberately changes one of these behaviors. [V1_GUI_2 source baseline](https://github.com/SamSunny4/ShareDash/tree/V1_GUI_2)

| When | Expected behavior and reason |
| --- | --- |
| A phone starts wireless setup | The phone hosts a Wi-Fi Direct group and shows the network name and password for the other device to join. Request 5 GHz when preferred and fall back to automatic band selection if needed. Discovery uses UDP and HTTP. Bluetooth LE is intentionally absent. |
| Wi-Fi is off or already connected to a router | Ask to enable Wi-Fi only when the radio is off. If already on a router network, explain that sharing the radio can reduce speed. Android may report the phone's own Direct group as a Wi-Fi network. Exclude that group when checking for a router. Offer to open Wi-Fi settings so the user can turn off auto-reconnect and disconnect, or **Continue on this Wi-Fi**. Continuing keeps the router association while still starting Wi-Fi Direct. |
| A user connects a USB cable | Prefer the USB tethering interface when reachable. **Open tethering settings** targets Android’s tethering page and gives manual directions if the phone cannot open it. On Windows, authorized ADB forward and reverse connections provide a second USB path so either device can send. |
| A Windows user sends over normal USB tethering | USB debugging is optional. The GUI tunes the tether upload socket on standard 1500-byte paths, including when Wi-Fi Direct is also active. When the phone advertises deflate support, Windows samples USB chunks and compresses each chunk that saves at least 12.5%. Wi-Fi chunks keep their original encoding. The phone checks the original length and CRC32. Older receivers continue to receive ordinary chunks. |
| Windows sends a large file in USB-only mode | For files of 64 MiB or larger, the GUI can distribute chunks across tethering and an existing ADB forward on the physical cable. It checks that both endpoints report the same phone ID. Both count toward the USB ring. Tethering works on its own when debugging is off. |
| A PC adds wireless to a phone connection | Android confirms the group, reads the owner address from its Wi-Fi Direct interface, and sends the credentials and phone ID over USB. Windows remembers that ID before switching networks. It retries joining for up to 45 seconds, verifies the ID through Wi-Fi, and pairs over the verified link. A Direct network can have a DHCP server without a default internet gateway. If USB drops, Wi-Fi can finish pairing on its own. Show **USB + Wi-Fi** when both links reach the paired phone. On timeout, offer **Retry connection** and **Use USB only**. The PC hotspot is a fallback after an explicit phone hosting failure. Windows hotspot settings open only on user request. Wireless-only setup verifies the owner of the group shown on the phone. |
| A peer appears or accepts a request | Discovery lists candidates. Pairing confirmation supplies the transfer target. The Windows connection assistant should take the user to **Transfer** with the confirmed peer and usable links. Keep this distinct from detecting a cable or submitting a pairing request. |
| Android shares files with a connected PC | The system share sheet and in-app file picker use the paired recipient. Android checks the PC identity on each return path. It uses the PC's actual Direct address and listening port, binds each chunk to its verified interface, and can send to a PC that joined the phone-hosted group over DHCP. |
| The Windows GUI opens while Direct is connected | Preserve the active Windows WLAN profile so the phone stays reachable. Install or update the selected phone's profile during connection setup. |
| Both links reach the same peer | USB and Wi-Fi workers take different chunks from a shared queue. For large files, Windows sends with two tether workers and four Direct workers. Android sends with four workers on each link. A faster link can carry more of the file. Preserve single-link sending, retries, offset writes for out-of-order chunks, and counting a successful retry only once. The Android receiver releases a stalled chunk after five seconds without incoming data so another link can finish it. Android also supports older receivers through the single-stream send endpoint when the chunk endpoint returns HTTP 404. |
| An Android transfer is active | Reuse send buffers and file channels, keep background subnet scans out of the transfer, and retain foreground transfer notifications. The progress rings show each link’s contribution to total bytes. USB runs anticlockwise and Wi-Fi runs clockwise. Show aggregate progress when the transport breakdown is unavailable. |

Android also accepts files from the system share sheet, including multiple files. Keep those entry points working alongside the in-app file and folder pickers. [Android connection and send flow](android/app/src/main/java/com/sharedash/app/MainActivity.kt) · [Android receiver](android/app/src/main/java/com/sharedash/app/server/AndroidHttpServer.kt) · [Windows connection flow](src/gui/app.rs)

### Checking a change

- For setup changes, exercise Wi-Fi off, already on a router, and USB only. Confirm that accepting a peer reaches **Transfer** and that declining wireless setup leaves USB usable.
- For transfer changes, send in both directions, compare source and destination SHA-256 hashes, and check the USB-only, Wi-Fi-only, and combined paths affected by the change. Include a retry or interrupted link when changing worker or progress accounting.
- Phone-to-PC has been tested. A 25 MiB Android-emulator-to-Windows send also passed an independent SHA-256 comparison. Simultaneous USB and Wi-Fi Direct throughput between two physical phones still needs hardware verification.

## Build and run the desktop app

### Requirements

- Windows with a supported graphics driver for GPUI.
- Rust and Cargo, using the MSVC toolchain.
- Visual Studio Build Tools with the C++ build tools and Windows SDK.
- The Android companion app for phone transfers.
- ADB available on `PATH` when using the debugging-based USB connection. USB tethering is a separate connection method.

The repository does not currently declare a minimum supported Rust version. Use a toolchain compatible with the checked-in `Cargo.lock`.

From the repository root:

```powershell
cargo run --locked --release --features gui --bin sharedash-gui
```

For development:

```powershell
cargo run --locked --features gui --bin sharedash-gui
```

The existing `run_windows_app.bat` launcher runs the development GUI command.

To produce an executable:

```powershell
cargo build --locked --release --features gui --bin sharedash-gui
```

Output: `target/release/sharedash-gui.exe`.

### First transfer

1. Open ShareDash on both devices.
2. Select **Connect phone** or **Connect PC** in the desktop navigation.
3. Follow the connection steps and confirm the intended peer.
4. Open **Transfer**, choose a file or folder, and select the connection mode.
5. Select **Start transfer** and keep both devices connected until completion.

On Windows, received files are stored in:

```text
%USERPROFILE%\Downloads\ShareDash_Received
```

Use **Received files** on the overview or device-details page to open this folder. For connection-specific instructions and limitations, see the [desktop guide](DESKTOP_GUIDE.md).

## Terminal client

The terminal client remains a separate entry point:

```powershell
cargo run --locked --release --bin sharedash
```

Both executable entry points accept these options:

| Option | Default | Purpose |
| --- | --- | --- |
| `--port`, `-p` | `54321` | HTTP and WebSocket listening port |
| `--name` | `ShareDash Desktop` | Device name shown to peers |
| `--db-path` | `./sharedash_data/manifest.db` | SQLite manifest database path |

Example:

```powershell
cargo run --locked --features gui --bin sharedash-gui -- --name "Sam's PC" --port 54322
```

Changing the listening port does not rewrite every discovery or ADB default. Use the default port for ordinary device-to-device setup. The terminal executable starts its interactive menu alongside the server; `--port` is not a headless-mode switch.

## Android companion

The Android source is in [android/](android/). Its build configuration specifies minimum API 26, compile/target API 35, and Java 17.

Build with the checked-in Windows Gradle wrapper:

```powershell
cd android
.\gradlew.bat assembleDebug
```

The output is `android/app/build/outputs/apk/debug/app-debug.apk`. Install a built APK with:

```powershell
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
```

Run that installation command from the repository root. Existing packaged artifacts are listed in [dist/README.md](dist/README.md); they may predate the current source.

## Development checks

```powershell
cargo check --locked --features gui --bin sharedash-gui
cargo test --locked --lib
cargo test --locked --test protocol_test --test corruption_test --test failover_test
```

The GUI is behind an optional feature. A default `cargo check` does not validate the desktop views. Protocol and simulation tests do not replace a physical USB/Wi-Fi interoperability test.

See [CONTRIBUTING.md](CONTRIBUTING.md) for validation scope and review expectations.

## Repository map

| Path | Responsibility |
| --- | --- |
| [src/gui/](src/gui/) | Desktop state, views, widgets, and GUI transfer orchestration |
| [src/bin/sharedash_gui.rs](src/bin/sharedash_gui.rs) | GPUI application entry point |
| [src/main.rs](src/main.rs), [src/cli.rs](src/cli.rs) | Terminal entry point and interactive workflows |
| [src/server/](src/server/) | Axum HTTP endpoints, receive handlers, and WebSocket telemetry |
| [src/discovery/](src/discovery/) | UDP discovery, pairing helpers |
| [src/hotspot.rs](src/hotspot.rs) | Windows network inspection and hotspot orchestration |
| [src/protocol/](src/protocol/), [src/scheduler/](src/scheduler/), [src/storage/](src/storage/) | Binary protocol, scheduling, manifests, and storage utilities |
| [src/transport/](src/transport/) | Transport implementations and simulation support |
| [android/](android/) | Android companion application |
| [docs/](docs/) | Static project website; not a dashboard served by the transfer API |
| [tests/](tests/), [scripts/](scripts/) | Integration tests and benchmark utilities |

## Performance

In a user-reported PC → phone transfer, `data1.dd` (2,137.52 MiB) took **21.37 s** at **100.0 MiB/s** combined. USB carried 30.6% of the bytes at 30.6 MiB/s and Wi-Fi carried 69.4% at 69.4 MiB/s. The sender reported no worker errors across 536 chunks averaging 4.0 MiB, each with a CRC32 checksum. A destination file hash was not recorded.

A separate Windows GUI sender run to a Samsung SM-A566E transferred **1,024 MiB in 12.79 s (80.05 MiB/s)**. USB tethering carried 398 MiB at 31.11 MiB/s and Wi-Fi Direct carried 626 MiB at 48.94 MiB/s. All 258 chunks received acknowledgements with zero retries. These are sender measurements from the debug build.

Before socket tuning, USB tethering alone on the same Galaxy A56 produced the following results with a 1 GiB file, Samsung's Windows RNDIS driver 2.21.4.0, the release GUI transfer engine and a debug APK. The destination SHA-256 matched in each ShareDash run.

| Direction | ShareDash | Plain TCP over the same tether |
| --- | ---: | ---: |
| PC → phone | 28.4–28.6 MiB/s | 27.9 MiB/s |
| Phone → PC | 38.8 MiB/s | 39.2 MiB/s |

The plain TCP download to the phone counted and discarded the bytes. The reverse test read the same file from the phone. The direction difference persisted outside ShareDash. Two, four and six GUI upload workers gave similar results on this tether.

With ADB unavailable to the sender, the tuned Windows tether upload measured **28.8 MiB/s** on the incompressible 1 GiB fixture. On a separate 1 GiB disk-image fixture with alternating random and zero-filled chunks, negotiated lossless compression raised file throughput from **29.2 to 57.3 MiB/s**. Both destination hashes matched.

With USB debugging authorized, the release GUI sent the same 1 GiB file over tethering and ADB together in **33.56 s and 33.63 s (30.52 and 30.45 MiB/s)**. Both runs used two workers per USB endpoint, acknowledged all 258 chunks without retries, and matched the source SHA-256 on the phone. Wi-Fi carried zero file bytes.

Transfer speeds and progress use original file bytes. GUI chunk logs also record `wire_body_bytes`, the encoded HTTP body size. The `usb_body_bytes` and `wifi_body_bytes` completion fields sum those bodies for acknowledged chunks. HTTP headers and retransmissions are excluded.

Measure USB-only, Wi-Fi-only, and combined transfers on the same hardware and file before comparing results. Record the file size, direction, elapsed time, adapter and cable details, and destination hash.

The desktop displays binary units: MiB and MiB/s use 1,048,576 bytes. A Wi-Fi adapter's advertised Mbps link rate is not the file-transfer rate. Historical benchmark claims are not a guarantee for other systems. See [scripts/README.md](scripts/README.md) for the available tools.

### Wi-Fi Direct benchmarks

A Galaxy A56 and a Windows PC transferred the same incompressible 1 GiB file over a 5 GHz Direct group at 5745 MHz. Windows used Ethernet for internet access. Each completed trial below verified the destination SHA-256 and used Wi-Fi for all file bytes. Rates are end-to-end file throughput.

| Direction | Setting | Observed MiB/s |
| --- | --- | ---: |
| PC → phone | 4 workers, 2 MiB chunks | 39.4, 82.4 |
| PC → phone | **4 workers, 4 MiB chunks** | **82.8, 80.8** |
| PC → phone | 4 workers, 8 MiB chunks | 68.1, 81.7 |
| Phone → PC | 2 / 3 workers | 66.5 / 46.1 |
| Phone → PC | **4 workers, 4 MiB chunks** | **77.4, 77.5, 76.8** |
| Phone → PC | 5 workers | 29.4, 78.1, 73.6 |
| Phone → PC | 6 workers | 77.2, 77.0 |

In the initial Windows sender comparison, two, four and six workers reached 78.8, 82.0 and 81.7 MiB/s respectively with 4 MiB chunks. A separate initial run stalled and hit the benchmark timeout. The GUI now uses recent Wi-Fi chunk acknowledgement times to retry stalled requests sooner and restores its full timeout after a connection error. The Wi-Fi lane uses four workers in both single-link and simultaneous modes. This series measured Wi-Fi alone.

### Simultaneous USB tethering and Wi-Fi Direct benchmarks

A Windows PC and a Galaxy A56 transferred the same incompressible 1 GiB file over USB tethering and a 5 GHz Direct group. The Windows sender used the release GUI transfer engine. The phone sent through Android's share action to the running Windows GUI. Both links carried file data in every run below, and every destination SHA-256 matched. Times cover file transfer and acknowledgements and exclude joining the network and checking the hash.

| Direction | USB / Direct workers | Transfer time | File throughput | MiB over USB / Direct |
| --- | ---: | ---: | ---: | ---: |
| PC → phone | 2 / 4 | 9.36 s | 109.4 MiB/s | 296 / 728 |
| PC → phone | 2 / 4 | 9.34 s | 109.6 MiB/s | 278 / 746 |
| Phone → PC | 4 / 4 | 9.24 s | 110.9 MiB/s | 356 / 668 |
| Phone → PC | 4 / 4 | 9.44 s | 108.4 MiB/s | 356 / 668 |
| PC → phone, immediately after joining Direct | 2 / 4 | 13.16 s | 77.8 MiB/s | 400 / 624 |
| Phone → PC, same session | 4 / 4 | 9.09 s | 112.7 MiB/s | 350 / 674 |
| PC → phone, repeat on the same Direct network | 2 / 4 | 11.13 s | 92.0 MiB/s | 356 / 668 |

The 77.8 MiB/s run retried four Wi-Fi chunks. The 92.0 MiB/s repeat and both 109 MiB/s runs completed without retries.

In the Windows chunk-size comparison, 2, 4 and 8 MiB chunks reached 86.8, 107.8 and 82.2 MiB/s respectively with two tether workers and four Direct workers. The default remains 4 MiB for large files, with smaller chunks near the end. Increasing Direct workers from four to six reduced throughput in both directions on this setup. Worker counts set concurrency. The byte split follows acknowledgement speed and varies between transfers.

A second 1 GiB fixture with alternating random and zero-filled chunks took 7.65 s from PC to phone (133.8 MiB/s of original file data). USB carried 448 MiB of file data in 233.0 MiB of HTTP bodies. Direct carried the remaining 576 MiB. The receiver hash matched. In a separate recovery test, Wi-Fi delivered only the first 128 KiB of a 2 MiB chunk and stayed open. The phone acknowledged the complete USB retry after 5.06 s, and the destination hash matched.

### Wi-Fi 6 on the Galaxy A56

On the tested Samsung SM-A566E, the vendor file `/vendor/etc/wifi/p2p_supplicant_overlay.conf` set `p2p_go_he=0`. This disables 802.11ax by default when the phone hosts a Direct group. The Windows Intel AX211 driver reported ax support, but both recorded Direct sessions negotiated 802.11ac. ShareDash requests the 5 GHz band. Android's public group configuration allows a band or frequency request and exposes no ax preference. Keep phone-hosted Direct as the default. A phone-hosted local-only hotspot or a PC-hosted connection would need separate tests for the negotiated radio type, simultaneous USB tethering and throughput in both directions. [Android group configuration](https://developer.android.com/reference/android/net/wifi/p2p/WifiP2pConfig.Builder) · [Android supplicant configuration](https://android.googlesource.com/platform/external/wpa_supplicant_8/+/master/wpa_supplicant/config.h)

### Windows GUI transfer logs

Open **Device & network details → Transfer logs**. The GUI writes timestamped JSON Lines files in `%LOCALAPPDATA%\ShareDash\logs` and keeps up to eight 4 MiB logs. Search by transfer ID to follow a send or receive. Send records include the selected endpoints, per-chunk acknowledgement times, retries, one-second throughput samples and final USB and Wi-Fi byte totals. Receive records include the link, chunk, HTTP status and receiver processing time. Filenames and local network addresses appear in these logs.

## License and support

ShareDash is distributed under the [MIT License](LICENSE). Use [GitHub Issues](https://github.com/SamSunny4/ShareDash/issues/new/choose) for reproducible bugs and feature requests. Report vulnerabilities privately using the process in [SECURITY.md](SECURITY.md).
