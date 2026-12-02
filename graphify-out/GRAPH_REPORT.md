# Graph Report - ShareDash  (2026-12-02)

## Corpus Check
- 122 files · ~404,942 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 24 file(s) not represented in the graph (top: .xml 9, (none) 3, .toml 2)

## Summary
- 2122 nodes · 4890 edges · 109 communities (74 shown, 35 thin omitted)
- Extraction: 98% EXTRACTED · 2% INFERRED · 0% AMBIGUOUS · INFERRED: 117 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `7752e555`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- api.rs
- engine.rs
- hotspot.rs
- HotspotManager.kt
- MainActivity.kt
- theme.rs
- benchmark_suite.py
- Theme.kt
- MainActivity
- AndroidHttpServer
- lib.rs
- receive_view.rs
- sharedash_setup.rs
- cli_widgets.rs
- TransferScreen.kt
- AsyncTransport
- widgets.rs
- wifi.rs
- app.rs
- WifiDirectTransport
- WifiCapsInfo
- FrameType
- NeoCard
- tether.rs
- UsbTransport
- settings.rs
- Discovery and connection setup
- BridgeCards.kt
- mdns.rs
- cli.rs
- MockSimTransport
- message.rs
- chunker.rs
- TransferHistoryScreen.kt
- ShareDashApp
- Performance
- TransferForegroundService
- wifi_direct.rs
- SettingsScreen.kt
- SetupApp
- sparse_writer.rs
- GuiEngine
- Drawing
- TransferHistoryManager
- create_hotspot_with_band
- PhoneHotspot
- UdpDiscoveryManager
- app.js
- DirectProbe
- arc
- LanTransport
- QuicInetTransport
- receive.rs
- adb.rs
- manifest_db.rs
- .run_pc_to_pc_wizard
- .executeRealTransfer
- FrameType
- transfer_log.rs
- run_gui_chunk_worker
- select_optimal_pc_to_pc_host
- ChunkDecodingTest.kt
- build_release.ps1
- TerminalCli
- TransportMetrics
- ChunkPool
- TransportKind
- frame.rs
- BytesMut
- How ShareDash works
- WizardEvent
- NetworkScope
- dynamic_scheduler.rs
- PieceGrid.kt
- Desktop guide
- ShareDash
- TransferEvent
- TransferStatus
- .send_file_multipath_loop
- AndroidSparseFileWriter
- NavTab
- Contributing
- Frame
- Contributor Covenant Code of Conduct
- path
- PULL_REQUEST_TEMPLATE.md
- ChunkState
- AndroidPairingCoordinator
- TransferUiStage
- Color.kt
- Roadmap
- Diagnostic and benchmark scripts
- Security
- ChunkStatus
- SetupStage
- sharedash
- execute_elevated_and_wait

## God Nodes (most connected - your core abstractions)
1. `MainActivity` - 48 edges
2. `AppState` - 42 edges
3. `NeoCard()` - 35 edges
4. `GuiEngine` - 35 edges
5. `AndroidHttpServer` - 34 edges
6. `MockSimTransport` - 31 edges
7. `FrameType` - 30 edges
8. `NeoInset()` - 29 edges
9. `NeoButton()` - 28 edges
10. `TerminalCli` - 26 edges

## Surprising Connections (you probably didn't know these)
- `test_select_optimal_pc_to_pc_host_and_band()` --calls--> `select_optimal_pc_to_pc_host()`  [INFERRED]
  tests/test_pc_to_pc.rs → src/hotspot.rs
- `mock_responder()` --references--> `MockSimTransport`  [EXTRACTED]
  tests/corruption_test.rs → src/transport/mock_sim.rs
- `mock_responder()` --references--> `MockSimTransport`  [EXTRACTED]
  tests/failover_test.rs → src/transport/mock_sim.rs
- `mock_responder()` --references--> `MockSimTransport`  [EXTRACTED]
  tests/multipath_benchmark.rs → src/transport/mock_sim.rs
- `ActiveTransferScreen()` --calls--> `formatFileSize()`  [INFERRED]
  android/app/src/main/java/com/sharedash/app/ui/screens/TransferScreen.kt → android/app/src/main/java/com/sharedash/app/ui/screens/TransferHistoryScreen.kt

## Import Cycles
- None detected.

## Communities (109 total, 35 thin omitted)

### Community 1 - "api.rs"
Cohesion: 0.05
Nodes (55): PairingManager, PairingSession, ACTIVE_CHUNK_RECEIVERS, ActiveIncomingChunkSession, ADB_CACHE, ADB_CACHE_TTL_SECS, AdbCacheEntry, AppState (+47 more)

### Community 2 - "engine.rs"
Cohesion: 0.08
Nodes (8): gui_pair_response(), GuiActivatePayload, GuiActivateState, GuiInstanceLock, handle_gui_activate(), handle_wifi_connect(), incoming_pair_request(), verifies_legacy_phone_over_http_with_usb_offline_and_rejects_other_devices()

### Community 3 - "hotspot.rs"
Cohesion: 0.11
Nodes (14): apply_and_connect_profile(), check_pc_wifi_adapter_enabled(), connect_to_phone_hotspot(), detect_usb_tethering_peer(), detect_usb_tethering_peer_detailed(), DirectPcPeer, ensure_pc_wifi_adapter_enabled(), fast_scan_hotspot_clients() (+6 more)

### Community 4 - "HotspotManager.kt"
Cohesion: 0.07
Nodes (7): Active, Error, HotspotManager, ActionListener, HotspotState, Idle, Starting

### Community 5 - "MainActivity.kt"
Cohesion: 0.07
Nodes (9): DeviceIdentity, PeerProbe, postChunkDetailed(), PostResult, NOT_FOUND, RETRY, SUCCESS, probeEndpoint() (+1 more)

### Community 6 - "theme.rs"
Cohesion: 0.13
Nodes (35): accent_blue(), accent_cyan(), accent_green(), accent_red(), accent_yellow(), apply(), bg_active(), bg_base() (+27 more)

### Community 7 - "benchmark_suite.py"
Cohesion: 0.10
Nodes (16): check_adb_state(), install_and_start_app(), perform_stream_transfer(), probe_phone(), run_cmd(), run_suite(), setup_adb(), get_file_sha256() (+8 more)

### Community 9 - "MainActivity"
Cohesion: 0.07
Nodes (3): InterfaceKey, MainActivity, NetworkCallback

### Community 11 - "lib.rs"
Cohesion: 0.07
Nodes (8): hidden_std_command(), hidden_tokio_command(), mock_responder(), test_cryptographic_corruption_rejection_and_recovery(), mock_responder(), test_work_stealing_and_cable_disconnect_failover(), mock_responder(), test_multipath_concurrent_transports()

### Community 13 - "receive_view.rs"
Cohesion: 0.18
Nodes (6): ReceivedFile, featured_card(), file_detail(), file_row(), progress_details(), render_receive_view()

### Community 14 - "sharedash_setup.rs"
Cohesion: 0.09
Nodes (21): ACCENT_MINT, ACCENT_MINT_HOVER, ACCENT_MINT_INK, BACKEND_SETUP_EXE, BG_BTN_SECONDARY, BG_BTN_SECONDARY_HOVER, BG_FOOTER, BG_INPUT (+13 more)

### Community 15 - "cli_widgets.rs"
Cohesion: 0.08
Nodes (24): animated_scan_progress(), BLUE, BOLD, BOLD_CYAN, BOLD_GREEN, BOLD_RED, BOLD_WHITE, BOLD_YELLOW (+16 more)

### Community 16 - "TransferScreen.kt"
Cohesion: 0.17
Nodes (4): ActiveTransferScreen(), TransferCategoryItem(), TransferIdleScreen(), TransferScreen()

### Community 17 - "AsyncTransport"
Cohesion: 0.10
Nodes (11): build_local_capabilities(), HandshakeState, Established, Failed, Idle, SynReceived, SynSent, SessionInfo (+3 more)

### Community 18 - "widgets.rs"
Cohesion: 0.08
Nodes (35): render_home_view(), render_info_view(), render_pc2pc_view(), render_transfer_view(), action_button(), android_mark(), back_button(), banner() (+27 more)

### Community 19 - "wifi.rs"
Cohesion: 0.13
Nodes (17): check_pc_wifi_adapter_enabled(), classify_phone_hotspot(), connect_to_phone_hotspot(), connected_wifi_ssids(), install_wifi_profile(), phone_profile_xml(), PhoneHotspot, Ready (+9 more)

### Community 21 - "app.rs"
Cohesion: 0.11
Nodes (15): HardwareMonitorData, ChannelStats, DiscoveredDevice, TransferProgressSnapshot, HomeStatus, PendingPairData, InfoViewState, InterfaceEntry (+7 more)

### Community 23 - "WifiCapsInfo"
Cohesion: 0.29
Nodes (7): WifiCapsInfo, detect_pc_wifi_caps(), HotspotHostChoice, Pc, Phone, select_best_hotspot_host(), select_optimal_hotspot_host()

### Community 24 - "FrameType"
Cohesion: 0.08
Nodes (25): FrameType, BenchmarkProbe, BenchmarkResp, Capabilities, ChunkAck, ChunkData, ChunkReject, ChunkReq (+17 more)

### Community 25 - "NeoCard"
Cohesion: 0.12
Nodes (12): ConnectingDialog(), UsbPromptDialog(), WifiDisconnectPromptDialog(), WirelessWarningDialog(), ConnectedScreen(), SendCategoryCard(), DiscoveryScreen(), HomeScreen() (+4 more)

### Community 28 - "settings.rs"
Cohesion: 0.15
Nodes (6): ask_name(), Preferences, row(), ShareDashApp, valid_name(), writable_folder()

### Community 29 - "Discovery and connection setup"
Cohesion: 0.40
Nodes (5): Discovery and connection setup, Pairing is distinct from transfer authorization, PC setup, Phone setup, UDP discovery

### Community 30 - "BridgeCards.kt"
Cohesion: 0.12
Nodes (6): BridgeBadge(), RecommendationRow(), SmartBridgeStrip(), TransportRecommendationCard(), MultipathSpeedometer(), TransportBox()

### Community 31 - "mdns.rs"
Cohesion: 0.13
Nodes (7): CURRENT_APP_VERSION, DiscoveredPeer, DISCOVERY_BROADCAST_PORT, is_version_compatible(), MIN_SUPPORTED_APP_VERSION, PeerBeacon, PeerDiscovery

### Community 32 - "cli.rs"
Cohesion: 0.15
Nodes (8): DiscoveredItem, DynamicWorkDispatcher, run_transport_chunk_worker(), stream_upload_channel(), TransferChunkInfo, ChannelProgress, draw_transfer_progress(), init_transfer_progress()

### Community 34 - "message.rs"
Cohesion: 0.07
Nodes (24): BenchmarkProbeMessage, BenchmarkRespMessage, ChunkAckMessage, ChunkRejectMessage, ChunkReqMessage, ControlMessageWrapper, HelloMessage, HelloRespMessage (+16 more)

### Community 35 - "chunker.rs"
Cohesion: 0.06
Nodes (14): deflate_if_useful(), skips_incompressible_data_and_round_trips_compressible_data(), SessionCrypto, test_encryption_roundtrip(), test_hashers(), FileMetadata, AdaptiveChunker, ChunkInfo (+6 more)

### Community 36 - "TransferHistoryScreen.kt"
Cohesion: 0.09
Nodes (5): CompactTransferRecordRow(), formatFileSize(), getFileIcon(), openReceivedFile(), TransferHistoryScreen()

### Community 37 - "ShareDashApp"
Cohesion: 0.16
Nodes (10): ActiveView, Home, Info, PcToPc, Receive, Settings, Transfer, Wizard (+2 more)

### Community 38 - "Performance"
Cohesion: 0.40
Nodes (5): Performance, Simultaneous USB tethering and Wi-Fi Direct benchmarks, Wi-Fi 6 on the Galaxy A56, Wi-Fi Direct benchmarks, Windows GUI transfer logs

### Community 40 - "wifi_direct.rs"
Cohesion: 0.30
Nodes (3): FrameCodec, detect_wifi_capabilities(), WifiCapabilities

### Community 41 - "SettingsScreen.kt"
Cohesion: 0.07
Nodes (3): PairingScreen(), DiagnosticsItem(), SettingsScreen()

### Community 43 - "sparse_writer.rs"
Cohesion: 0.16
Nodes (4): FileTime, set_file_mtime(), SparseWriter, test_sparse_writer_write_out_of_order()

### Community 44 - "GuiEngine"
Cohesion: 0.12
Nodes (8): concurrent_chunks_and_lost_ack_write_one_complete_file(), GuiEngine, local_peer_ips(), matches_wifi_profile(), PairedEndpoint, receive_fixture_from_android(), route_source(), send_fixture_to_android()

### Community 45 - "Drawing"
Cohesion: 0.23
Nodes (4): Drawing, Illustration, Receive, Send

### Community 46 - "TransferHistoryManager"
Cohesion: 0.14
Nodes (6): TransferStatus, CANCELLED, COMPLETED, FAILED, IN_PROGRESS, TransferHistoryManager

### Community 47 - "create_hotspot_with_band"
Cohesion: 0.60
Nodes (5): create_hotspot(), create_hotspot_with_band(), detect_hotspot_gateway(), get_hotspot_status(), HotspotInfo

### Community 48 - "PhoneHotspot"
Cohesion: 0.50
Nodes (5): PhoneHotspot, Ready, Unavailable, UsbOnly, request_phone_hotspot()

### Community 50 - "app.js"
Cohesion: 0.20
Nodes (4): initDemoTabs(), initSpeedCalculator(), formatTime(), update()

### Community 51 - "DirectProbe"
Cohesion: 0.14
Nodes (12): a_joined_network_waits_for_phone_verification_without_reconnecting(), a_rejected_join_preserves_the_windows_error_at_timeout(), DirectProbe, DifferentPhone, NoReply, NoRoute, UnconfirmedHost, UnrecognizedReply (+4 more)

### Community 52 - "arc"
Cohesion: 0.14
Nodes (5): Args, main(), show_startup_error(), try_activate_running_instance(), Args

### Community 55 - "receive.rs"
Cohesion: 0.10
Nodes (9): ChunkReceiver, FileReceipt, monitor(), ReceiveActivity, ReceiveStatus, Completed, Failed, Receiving (+1 more)

### Community 56 - "adb.rs"
Cohesion: 0.31
Nodes (11): BRIDGE_PORT, devices(), ensure_forward(), ensure_reverse(), find(), has_mapping(), has_phone_forward(), PHONE_PORT (+3 more)

### Community 58 - ".run_pc_to_pc_wizard"
Cohesion: 0.21
Nodes (7): draw_spinner_frame(), print_ok(), print_phase_header(), print_step_result(), print_tree_item(), print_warn(), with_spinner()

### Community 59 - ".executeRealTransfer"
Cohesion: 0.13
Nodes (17): ChunkTask, ChunkInfo, ChunkState, COMPLETED, CORRUPTED, IN_FLIGHT, PENDING, ChunkVisualItem (+9 more)

### Community 60 - "FrameType"
Cohesion: 0.09
Nodes (18): Frame, FrameHeader, FrameType, BENCHMARK_PROBE, BENCHMARK_RESP, CAPABILITIES, CHUNK_ACK, CHUNK_DATA (+10 more)

### Community 61 - "transfer_log.rs"
Cohesion: 0.24
Nodes (7): directory(), MAX_BYTES, MAX_FILES, new_file(), QUEUE, record(), SKIPPED

### Community 62 - "run_gui_chunk_worker"
Cohesion: 0.14
Nodes (9): failing_link_leaves_its_chunk_for_the_other_link(), GuiChunkInfo, GuiFileSource, Mapped, Shared, GuiWorkDispatcher, package_directory_to_zip(), run_gui_chunk_worker() (+1 more)

### Community 68 - "TransportMetrics"
Cohesion: 0.13
Nodes (12): AggregateMetrics, ChunkVisualState, SchedulerTelemetry, TransportMetrics, TransportState, Active, Benchmarking, Closed (+4 more)

### Community 69 - "ChunkPool"
Cohesion: 0.18
Nodes (3): ChunkPool, ChunkPoolInner, InFlightInfo

### Community 70 - "TransportKind"
Cohesion: 0.09
Nodes (7): TransportKind, LAN, USB, WIFI_DIRECT, SourceSocketFactory, TransferLink, ChunkTransportTest

### Community 71 - "frame.rs"
Cohesion: 0.15
Nodes (9): FLAG_BENCHMARK, FLAG_COMPRESSED, FLAG_ENCRYPTED, FLAG_NONE, FLAG_PRIORITY, FRAME_HEADER_LEN, MAGIC_BYTES, MAX_PAYLOAD_SIZE (+1 more)

### Community 73 - "How ShareDash works"
Cohesion: 0.15
Nodes (13): Binary-protocol library, Chunk sizing, Component boundaries, Content preparation, Desktop sending path, Dispatch and retries, How ShareDash works, HTTP surface (+5 more)

### Community 74 - "WizardEvent"
Cohesion: 0.11
Nodes (13): WizardEvent, CapsSynchronized, HotspotCredsTransferred, Log, NeedsChoice, PairConfirmed, Phase2Start, Phase3OptimalHost (+5 more)

### Community 75 - "NetworkScope"
Cohesion: 0.18
Nodes (7): default_install_dir(), InstallOptions, main(), NetworkScope, AllNetworks, PrivateOnly, SkipFirewall

### Community 79 - "PieceGrid.kt"
Cohesion: 0.13
Nodes (3): LegendChip(), PieceVisualizerGrid(), QuickShareRadar()

### Community 80 - "Desktop guide"
Cohesion: 0.18
Nodes (11): ADB connection, Add Wi-Fi, Connect an Android phone, Connect another computer, Current limits, Desktop guide, Navigation, Receive files (+3 more)

### Community 81 - "ShareDash"
Cohesion: 0.15
Nodes (13): A transfer using both connections, Android companion, Build and run the desktop app, Capabilities, Checking a change, Development checks, First transfer, Intentional behavior to preserve (+5 more)

### Community 82 - "TransferEvent"
Cohesion: 0.18
Nodes (10): TransferEvent, Cancelled, ChunkCompleted, ChunkCorrupt, Completed, Failed, Progress, Started (+2 more)

### Community 83 - "TransferStatus"
Cohesion: 0.20
Nodes (8): TransferRecord, TransferStatus, Active, Cancelled, Completed, Failed, Paused, Pending

### Community 86 - ".send_file_multipath_loop"
Cohesion: 0.33
Nodes (6): get_dir_size(), package_directory_to_zip(), print_channel_summary(), print_fail(), prompt(), prompt_choice()

### Community 90 - "NavTab"
Cohesion: 0.22
Nodes (6): BottomPillBar(), NavTab, HISTORY, HOME, SETTINGS, TRANSFER

### Community 91 - "Contributing"
Cohesion: 0.22
Nodes (9): Benchmarking, Choose the correct layer, Code and documentation standards, Contributing, Desktop review, Development setup, Pull requests, Transfer review (+1 more)

### Community 93 - "Contributor Covenant Code of Conduct"
Cohesion: 0.25
Nodes (7): Attribution, Contributor Covenant Code of Conduct, Enforcement, Enforcement Responsibilities, Our Pledge, Our Standards, Scope

### Community 99 - "path"
Cohesion: 0.32
Nodes (3): find_rc_exe(), main(), parse_version()

### Community 101 - "PULL_REQUEST_TEMPLATE.md"
Cohesion: 0.29
Nodes (6): ✅ Contributor Checklist, 📋 Description, 🔗 Related Issue(s), 📸 Screenshots / Logs (if applicable), 🧪 Testing & Verification, 🛠️ Type of Change

### Community 105 - "ChunkState"
Cohesion: 0.33
Nodes (5): ChunkState, Completed, Corrupt, InFlight, Pending

### Community 109 - "TransferUiStage"
Cohesion: 0.40
Nodes (5): TransferUiStage, COMPLETED, FAILED, TRANSFERRING, VERIFYING

### Community 112 - "Roadmap"
Cohesion: 0.40
Nodes (5): Desktop usability, Implemented foundations, Longer-term exploration, Reliability and security priorities, Roadmap

### Community 113 - "Diagnostic and benchmark scripts"
Cohesion: 0.40
Nodes (5): Diagnostic and benchmark scripts, Prepare a fixture, Record results consistently, Run a hardware experiment, Run a model

### Community 114 - "Security"
Cohesion: 0.40
Nodes (5): Current implementation, Operating guidance, Reporting a vulnerability, Security, Security work still required

### Community 115 - "ChunkStatus"
Cohesion: 0.40
Nodes (5): ChunkStatus, Completed, Corrupted, InFlight, Unassigned

### Community 117 - "SetupStage"
Cohesion: 0.50
Nodes (4): SetupStage, Configure, Finished, Installing

### Community 147 - "execute_elevated_and_wait"
Cohesion: 0.28
Nodes (6): execute_elevated_and_wait(), InstallEvent, Done, Progress, run_elevated_backend(), to_wide_null()

## Knowledge Gaps
- **152 isolated node(s):** `sharedash`, `Idle`, `Starting`, `USB`, `WIFI_DIRECT` (+147 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 736 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **35 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `MockSimTransport` connect `MockSimTransport` to `api.rs`, `lib.rs`, `TransportMetrics`, `AsyncTransport`?**
  _High betweenness centrality (0.050) - this node is a cross-community bridge._
- **What connects `sharedash`, `Idle`, `Starting` to the rest of the system?**
  _152 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `HomeScreen.kt` be split into smaller, more focused modules?**
  _Cohesion score 0.0782608695652174 - nodes in this community are weakly interconnected._
- **Why does `Preferences` connect `settings.rs` to `ShareDashApp`, `GuiEngine`, `app.rs`, `theme.rs`?**
  _High betweenness centrality (0.048) - this node is a cross-community bridge._
- **Should `api.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.05197368421052632 - nodes in this community are weakly interconnected._
- **Why does `AndroidHttpServer` connect `AndroidHttpServer` to `MainActivity`, `UdpDiscoveryManager.kt`?**
  _High betweenness centrality (0.040) - this node is a cross-community bridge._
- **Should `engine.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.07755102040816327 - nodes in this community are weakly interconnected._