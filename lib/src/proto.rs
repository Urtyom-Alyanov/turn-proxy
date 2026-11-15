pub mod addr_target;
pub mod command;
pub mod error;
pub mod frame;
pub mod message;
pub mod traits;

/// First byte of every frame. Used to detect desynchronization only; it does
/// not provide any security (the protocol runs inside DTLS).
pub const MAGIC_BYTE: u8 = 0x67;

/// Version of the protocol implemented by this crate.
pub const PROTOCOL_VERSION: u8 = 0x01;

/// Size of the fixed frame header in bytes.
pub const HEADER_SIZE: usize = 28;

/// Maximum payload size that fits into the `Payload Length` field.
pub const MAX_PAYLOAD: usize = u16::MAX as usize;

/// Maximum padding size that fits into the `Padding Length` field.
pub const MAX_PADDING: usize = u16::MAX as usize;

/// Default maximum uncompressed size of a single compressed payload.
pub const MAX_UNCOMPRESSED_FRAME: usize = 1024 * 1024;

/// Maximum decompression ratio (`uncompressed / compressed`) per frame.
pub const MAX_COMPRESSION_RATIO: u64 = 128;

/// Maximum size of a single frame for Profile S (SCTP/DataChannel). Keeps the
/// frame within the common SCTP `maxMessageSize` of 64 KiB.
pub const MAX_FRAME_SIZE: usize = 64 * 1024;

/// Maximum `Payload` that fits into one frame with no padding:
/// `MAX_FRAME_SIZE - HEADER_SIZE` (65508 bytes with the default 64 KiB frame).
pub const MAX_FRAME_PAYLOAD: usize = MAX_FRAME_SIZE - HEADER_SIZE;

/// Maximum number of ACK ranges that fit into one `Ack` frame:
/// `(MAX_FRAME_SIZE - HEADER_SIZE - 10) / 16` (4093 with the default frame size).
pub const MAX_ACK_RANGES: usize = (MAX_FRAME_SIZE - HEADER_SIZE - 10) / 16;

/// Default timeout for the `Authorize` handshake.
pub const DEFAULT_AUTH_TIMEOUT_MS: u64 = 10_000;

/// Default timeout for draining a connection after a graceful `GoAway(0x00)`.
/// `GoAway(StreamIdExhausted)` is not bounded by this value: the old connection
/// lives until its streams finish or `IDLE_TIMEOUT` expires.
pub const DEFAULT_DRAIN_TIMEOUT_MS: u64 = 30_000;

/// Default keep-alive interval.
pub const DEFAULT_PING_INTERVAL_MS: u64 = 15_000;

/// Default idle timeout (no frames received).
pub const DEFAULT_IDLE_TIMEOUT_MS: u64 = 45_000;

/// How long a closed stream's state is retained to classify late frames.
pub const DEFAULT_STREAM_LINGER_MS: u64 = 30_000;

/// Maximum ZSTD decoder window size.
pub const MAX_ZSTD_WINDOW: usize = 1024 * 1024;

/// Capacity of the `late_bytes` leaky bucket. The bucket drains at
/// `LATE_BYTES_RATE_PER_SEC`; exceeding this capacity is a connection-level
/// `ProtocolError`.
pub const MAX_LATE_BYTES: usize = 1024 * 1024;

/// Rate at which the `late_bytes` bucket recovers, in bytes per second.
pub const LATE_BYTES_RATE_PER_SEC: usize = 64 * 1024;

/// Maximum early-data bytes exempt from `late_bytes` on a stream rejected via
/// `TcpOpenResult(Reason)`. A frame is exempt only when its end
/// (`Stream Offset + Payload Length`) is within this limit; otherwise the whole
/// frame is accounted in `late_bytes`.
pub const EARLY_REJECT_EXEMPT: usize = 16 * 1024;

/// Capacity of the policy-rejection leaky bucket. The bucket drains at
/// `REJECTIONS_RATE_PER_SEC`; exceeding this capacity is a connection-level
/// `ProtocolError`.
pub const MAX_REJECTIONS: usize = 64;

/// Rate at which the policy-rejection bucket recovers, in rejections per second.
pub const REJECTIONS_RATE_PER_SEC: usize = 16;

/// Minimum `Uncompressed Length` for a compressed frame. Zero is rejected:
/// an empty payload is never compressed.
pub const MIN_UNCOMPRESSED_FRAME: usize = 1;

/// DTLS exporter label used for channel binding.
pub const DTLS_EXPORTER_LABEL: &str = "EXPORTER-wrtcTP-v1";

/// DTLS exporter context. It is **not passed at all** (`use_context = false`).
/// For DTLS 1.2 (RFC 5705) "no context" and "zero-length context" produce
/// different exporter values, so the empty slice here is documentation only.
pub const DTLS_EXPORTER_CONTEXT: &[u8] = b"";

/// Whether the DTLS exporter context is passed to the exporter API.
pub const DTLS_EXPORTER_USE_CONTEXT: bool = false;

/// DTLS 1.2 connections MUST negotiate Extended Master Secret (RFC 7627);
/// otherwise channel binding is weaker. TLS 1.3 always uses EMS.
pub const DTLS_REQUIRE_EXTENDED_MASTER_SECRET: bool = true;

/// DTLS exporter output length in bytes.
pub const DTLS_EXPORTER_LENGTH: usize = 32;

/// Domain separation prefix for the `Authorize` HMAC. The trailing `0x00` is a
/// separator, not a version byte: the version is already part of the ASCII
/// prefix (`v1`).
pub const AUTH_DOMAIN_SEPARATOR: &[u8] = b"wrtcTP v1 auth\x00";

/// Stream ID reserved for connection-level control commands.
pub const CONTROL_STREAM_ID: u16 = 0;

/// Maximum number of streams that may be in `Opening` at once per connection.
/// Bounds server memory and concurrent DNS/policy checks while early data is
/// buffered before `TcpOpenResult`/`UdpAssociateResult`.
pub const MAX_OPENING_STREAMS: usize = 32;

/// Maximum number of concurrently open streams (`Opening`, `Open`,
/// `HalfClosedLocal`, `HalfClosedRemote`) per connection.
pub const MAX_CONCURRENT_STREAMS: usize = 1024;

/// Default idle timeout for a UDP association (no datagrams in either
/// direction). Unlike TCP, UDP has no `FIN`, so this is the normal close path.
pub const DEFAULT_UDP_IDLE_TIMEOUT_MS: u64 = 60_000;

/// Default per-stream flow-control window (bytes).
pub const DEFAULT_STREAM_WINDOW: u64 = 256 * 1024;

/// Default connection-level flow-control window (bytes).
pub const DEFAULT_CONNECTION_WINDOW: u64 = 1024 * 1024;
