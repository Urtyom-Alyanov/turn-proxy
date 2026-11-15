use bytes::{Buf, BufMut, Bytes, BytesMut};
use chrono::{DateTime, TimeZone, Utc};
use uuid::Uuid;

use crate::proto::{
    MAX_ACK_RANGES,
    addr_target::TargetAddress,
    command::Command,
    error::{ConnError, ProtocolError},
    traits::{ProtocolDecode, ProtocolEncode, read_u8, read_u16, read_u64, take},
};

type OpenResult = Result<(), ConnError>;

bitflags::bitflags! {
    /// Capabilities negotiated per stream when it is opened.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct StreamFlags: u16 {
        /// ZSTD compression is requested/accepted for this stream.
        const COMPRESS_ZSTD = 0b0000_0000_0000_0001;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    // Service commands (control stream)
    Ping {
        timestamp: DateTime<Utc>,
    },
    Pong {
        timestamp: DateTime<Utc>,
    },
    Authorize {
        session_id: Uuid,
        timestamp: DateTime<Utc>,
        hmac: [u8; 32],
    },
    AuthOk,
    AuthErr {
        reason: ConnError,
    },
    WindowUpdate {
        max_offset: u64,
    },
    GoAway {
        last_stream_id: u16,
        reason: Option<ConnError>,
    },
    /// Reserved for Profile D (pure DTLS). Acknowledges packet numbers.
    Ack {
        largest_acked: u64,
        ranges: Vec<(u64, u64)>,
    },

    // TCP (own stream)
    TcpOpen {
        stream_flags: StreamFlags,
        target: TargetAddress,
    },
    TcpOpenResult {
        stream_flags: StreamFlags,
        result: OpenResult,
    },
    TcpData {
        data: Bytes,
    },
    TcpClose {
        reason: Option<ConnError>,
    },
    TcpReset {
        reason: Option<ConnError>,
    },

    // UDP (one association per stream)
    UdpAssociate {
        stream_flags: StreamFlags,
    },
    UdpAssociateResult {
        stream_flags: StreamFlags,
        bound_addr: TargetAddress,
        result: OpenResult,
    },
    UdpData {
        target: TargetAddress,
        data: Bytes,
    },
    UdpTerminate {
        reason: Option<ConnError>,
    },
}

fn ensure_empty(buf: &impl Buf) -> Result<(), ProtocolError> {
    if buf.has_remaining() {
        Err(ProtocolError::TrailingBytes(buf.remaining()))
    } else {
        Ok(())
    }
}

fn encode_reason(reason: &Option<ConnError>, buf: &mut BytesMut) {
    buf.put_u8((*reason).map(|e| e as u8).unwrap_or(0x00));
}

fn decode_reason(buf: &mut impl Buf) -> Result<Option<ConnError>, ProtocolError> {
    match read_u8(buf)? {
        0x00 => Ok(None),
        code => Ok(Some(ConnError::try_from(code)?)),
    }
}

fn decode_stream_flags(buf: &mut impl Buf) -> Result<StreamFlags, ProtocolError> {
    let bits = read_u16(buf)?;
    StreamFlags::from_bits(bits).ok_or(ProtocolError::InvalidStreamFlags(bits))
}

struct TimestampService;

impl TimestampService {
    fn decode(buf: &mut impl Buf) -> Result<DateTime<Utc>, ProtocolError> {
        let millis = read_u64(buf)?;
        let millis = i64::try_from(millis).map_err(|_| ProtocolError::InvalidTimestamp(millis))?;

        match Utc.timestamp_millis_opt(millis) {
            chrono::offset::LocalResult::Single(dt) => Ok(dt),
            _ => Err(ProtocolError::InvalidTimestamp(millis as u64)),
        }
    }

    fn encode(dt: &DateTime<Utc>, buf: &mut impl BufMut) {
        buf.put_u64(dt.timestamp_millis() as u64);
    }
}

impl ProtocolDecode for OpenResult {
    fn decode(buf: &mut impl Buf) -> Result<Self, ProtocolError> {
        match read_u8(buf)? {
            0x00 => Ok(Ok(())),
            code => Ok(Err(ConnError::try_from(code)?)),
        }
    }
}

impl ProtocolEncode for OpenResult {
    fn encode(&self, buf: &mut BytesMut) -> Result<(), ProtocolError> {
        let code = match self {
            Ok(()) => 0x00,
            Err(e) => *e as u8,
        };

        buf.put_u8(code);
        Ok(())
    }
}

impl Message {
    pub fn ping_now() -> Self {
        Self::Ping {
            timestamp: Utc::now(),
        }
    }

    pub fn pong_for(ping_ts: DateTime<Utc>) -> Self {
        Self::Pong { timestamp: ping_ts }
    }

    pub fn command(&self) -> Command {
        match self {
            Self::Ping { .. } => Command::Ping,
            Self::Pong { .. } => Command::Pong,
            Self::Authorize { .. } => Command::Authorize,
            Self::AuthOk => Command::AuthOk,
            Self::AuthErr { .. } => Command::AuthErr,
            Self::WindowUpdate { .. } => Command::WindowUpdate,
            Self::GoAway { .. } => Command::GoAway,
            Self::Ack { .. } => Command::Ack,
            Self::TcpOpen { .. } => Command::TcpOpen,
            Self::TcpOpenResult { .. } => Command::TcpOpenResult,
            Self::TcpData { .. } => Command::TcpData,
            Self::TcpClose { .. } => Command::TcpClose,
            Self::TcpReset { .. } => Command::TcpReset,
            Self::UdpAssociate { .. } => Command::UdpAssociate,
            Self::UdpAssociateResult { .. } => Command::UdpAssociateResult,
            Self::UdpData { .. } => Command::UdpData,
            Self::UdpTerminate { .. } => Command::UdpTerminate,
        }
    }

    pub fn decode(command: Command, payload: &mut impl Buf) -> Result<Self, ProtocolError> {
        Ok(match command {
            Command::Ping => {
                let timestamp = TimestampService::decode(payload)?;
                ensure_empty(&*payload)?;
                Self::Ping { timestamp }
            }
            Command::Pong => {
                let timestamp = TimestampService::decode(payload)?;
                ensure_empty(&*payload)?;
                Self::Pong { timestamp }
            }
            Command::Authorize => {
                let session_id = Uuid::from_bytes(take::<16>(payload)?);
                let timestamp = TimestampService::decode(payload)?;
                let hmac = take::<32>(payload)?;
                ensure_empty(&*payload)?;
                Self::Authorize {
                    session_id,
                    timestamp,
                    hmac,
                }
            }
            Command::AuthOk => {
                ensure_empty(&*payload)?;
                Self::AuthOk
            }
            Command::AuthErr => {
                let reason = ConnError::try_from(read_u8(payload)?)?;
                ensure_empty(&*payload)?;
                Self::AuthErr { reason }
            }
            Command::WindowUpdate => {
                let max_offset = read_u64(payload)?;
                ensure_empty(&*payload)?;
                Self::WindowUpdate { max_offset }
            }
            Command::GoAway => {
                let last_stream_id = read_u16(payload)?;
                let reason = decode_reason(payload)?;
                ensure_empty(&*payload)?;
                Self::GoAway {
                    last_stream_id,
                    reason,
                }
            }
            Command::Ack => {
                let largest_acked = read_u64(payload)?;
                let count = read_u16(payload)? as usize;

                if count > MAX_ACK_RANGES {
                    return Err(ProtocolError::TooManyAckRanges {
                        count,
                        max: MAX_ACK_RANGES,
                    });
                }

                let mut ranges = Vec::with_capacity(count);

                for _ in 0..count {
                    let start = read_u64(payload)?;
                    let end = read_u64(payload)?;
                    ranges.push((start, end));
                }

                ensure_empty(&*payload)?;
                Self::Ack {
                    largest_acked,
                    ranges,
                }
            }

            Command::TcpOpen => {
                let stream_flags = decode_stream_flags(payload)?;
                let target = TargetAddress::decode(payload)?;
                ensure_empty(&*payload)?;
                Self::TcpOpen {
                    stream_flags,
                    target,
                }
            }
            Command::TcpOpenResult => {
                let stream_flags = decode_stream_flags(payload)?;
                let result = OpenResult::decode(payload)?;
                ensure_empty(&*payload)?;
                Self::TcpOpenResult {
                    stream_flags,
                    result,
                }
            }
            Command::TcpData => Self::TcpData {
                data: payload.copy_to_bytes(payload.remaining()),
            },
            Command::TcpClose => {
                let reason = decode_reason(payload)?;
                ensure_empty(&*payload)?;
                Self::TcpClose { reason }
            }
            Command::TcpReset => {
                let reason = decode_reason(payload)?;
                ensure_empty(&*payload)?;
                Self::TcpReset { reason }
            }

            Command::UdpAssociate => {
                let stream_flags = decode_stream_flags(payload)?;
                ensure_empty(&*payload)?;
                Self::UdpAssociate { stream_flags }
            }
            Command::UdpAssociateResult => {
                let stream_flags = decode_stream_flags(payload)?;
                let result = OpenResult::decode(payload)?;
                let bound_addr = TargetAddress::decode(payload)?;
                ensure_empty(&*payload)?;
                Self::UdpAssociateResult {
                    stream_flags,
                    bound_addr,
                    result,
                }
            }
            Command::UdpData => {
                let target = TargetAddress::decode(payload)?;
                let data = payload.copy_to_bytes(payload.remaining());
                Self::UdpData { target, data }
            }
            Command::UdpTerminate => {
                let reason = decode_reason(payload)?;
                ensure_empty(&*payload)?;
                Self::UdpTerminate { reason }
            }
        })
    }
}

impl ProtocolEncode for Message {
    fn encode(&self, buf: &mut BytesMut) -> Result<(), ProtocolError> {
        match self {
            Self::Ping { timestamp } | Self::Pong { timestamp } => {
                TimestampService::encode(timestamp, buf);
            }
            Self::Authorize {
                session_id,
                timestamp,
                hmac,
            } => {
                buf.put_slice(session_id.as_bytes());
                TimestampService::encode(timestamp, buf);
                buf.put_slice(hmac);
            }
            Self::AuthOk => {}
            Self::AuthErr { reason } => buf.put_u8(*reason as u8),
            Self::WindowUpdate { max_offset } => buf.put_u64(*max_offset),
            Self::GoAway {
                last_stream_id,
                reason,
            } => {
                buf.put_u16(*last_stream_id);
                encode_reason(reason, buf);
            }
            Self::Ack {
                largest_acked,
                ranges,
            } => {
                if ranges.len() > MAX_ACK_RANGES {
                    return Err(ProtocolError::TooManyAckRanges {
                        count: ranges.len(),
                        max: MAX_ACK_RANGES,
                    });
                }

                buf.put_u64(*largest_acked);
                buf.put_u16(ranges.len() as u16);
                for (start, end) in ranges {
                    buf.put_u64(*start);
                    buf.put_u64(*end);
                }
            }

            Self::TcpOpen {
                stream_flags,
                target,
            } => {
                buf.put_u16(stream_flags.bits());
                target.encode(buf)?;
            }
            Self::TcpOpenResult {
                stream_flags,
                result,
            } => {
                buf.put_u16(stream_flags.bits());
                result.encode(buf)?;
            }
            Self::TcpData { data } => buf.put_slice(data),
            Self::TcpClose { reason } | Self::TcpReset { reason } => encode_reason(reason, buf),

            Self::UdpAssociate { stream_flags } => buf.put_u16(stream_flags.bits()),
            Self::UdpAssociateResult {
                stream_flags,
                bound_addr,
                result,
            } => {
                buf.put_u16(stream_flags.bits());
                result.encode(buf)?;
                bound_addr.encode(buf)?;
            }
            Self::UdpData { target, data } => {
                target.encode(buf)?;
                buf.put_slice(data);
            }
            Self::UdpTerminate { reason } => encode_reason(reason, buf),
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::proto::frame::{Frame, FrameFlags, Version};

    fn ts() -> DateTime<Utc> {
        Utc.timestamp_millis_opt(1_700_000_000_123)
            .single()
            .unwrap()
    }

    fn roundtrip(msg: Message) {
        let mut buf = BytesMut::new();
        msg.encode(&mut buf).unwrap();

        let mut src = buf.freeze();
        let decoded = Message::decode(msg.command(), &mut src).unwrap();

        assert_eq!(decoded, msg);
        assert!(!src.has_remaining());
    }

    #[test]
    fn ping_pong_roundtrip() {
        roundtrip(Message::Ping { timestamp: ts() });
        roundtrip(Message::Pong { timestamp: ts() });
    }

    #[test]
    fn authorize_roundtrip() {
        roundtrip(Message::Authorize {
            session_id: Uuid::now_v7(),
            timestamp: ts(),
            hmac: [7u8; 32],
        });
    }

    #[test]
    fn service_roundtrip() {
        roundtrip(Message::AuthOk);
        roundtrip(Message::AuthErr {
            reason: ConnError::AuthFailed,
        });
        roundtrip(Message::WindowUpdate {
            max_offset: 1 << 20,
        });
        roundtrip(Message::GoAway {
            last_stream_id: 5,
            reason: Some(ConnError::Internal),
        });
        roundtrip(Message::GoAway {
            last_stream_id: 9,
            reason: Some(ConnError::StreamIdExhausted),
        });
        roundtrip(Message::Ack {
            largest_acked: 100,
            ranges: vec![(90, 100), (50, 60)],
        });
    }

    #[test]
    fn tcp_roundtrip() {
        roundtrip(Message::TcpOpen {
            stream_flags: StreamFlags::COMPRESS_ZSTD,
            target: TargetAddress::Domain("example.com".to_string(), 443),
        });
        roundtrip(Message::TcpOpenResult {
            stream_flags: StreamFlags::COMPRESS_ZSTD,
            result: Ok(()),
        });
        roundtrip(Message::TcpOpenResult {
            stream_flags: StreamFlags::empty(),
            result: Err(ConnError::ConnectionRefused),
        });
        roundtrip(Message::TcpData {
            data: Bytes::from_static(b"hello"),
        });
        roundtrip(Message::TcpClose { reason: None });
        roundtrip(Message::TcpReset {
            reason: Some(ConnError::Timeout),
        });
    }

    #[test]
    fn udp_roundtrip() {
        roundtrip(Message::UdpAssociate {
            stream_flags: StreamFlags::empty(),
        });
        roundtrip(Message::UdpAssociateResult {
            stream_flags: StreamFlags::COMPRESS_ZSTD,
            bound_addr: TargetAddress::Ip("0.0.0.0:0".parse().unwrap()),
            result: Ok(()),
        });
        roundtrip(Message::UdpData {
            target: TargetAddress::Ip("8.8.8.8:53".parse().unwrap()),
            data: Bytes::from_static(b"\x00\x01"),
        });
        roundtrip(Message::UdpTerminate {
            reason: Some(ConnError::RemoteClosed),
        });
    }

    #[test]
    fn invalid_stream_flags_are_rejected() {
        let mut src = &[0x80u8, 0x00][..];
        assert_eq!(
            Message::decode(Command::TcpOpen, &mut src),
            Err(ProtocolError::InvalidStreamFlags(0x8000))
        );
    }

    #[test]
    fn control_commands_are_marked() {
        assert!(Command::Authorize.is_control_only());
        assert!(Command::Ack.is_control_only());
        assert!(!Command::WindowUpdate.is_control_only());
        assert!(!Command::TcpOpen.is_control_only());
        assert!(!Command::UdpAssociate.is_control_only());

        assert!(Command::WindowUpdate.is_service());
        assert!(!Command::TcpOpen.is_service());

        assert!(Command::TcpData.allows_fin());
        assert!(!Command::TcpOpen.allows_fin());
        assert!(!Command::UdpTerminate.allows_fin());
    }

    #[test]
    fn auth_err_zero_is_rejected() {
        let mut src = &[0x00u8][..];
        assert_eq!(
            Message::decode(Command::AuthErr, &mut src),
            Err(ProtocolError::InvalidConnError(0x00))
        );
    }

    #[test]
    fn trailing_bytes_are_rejected() {
        let mut src = &b"x"[..];
        assert_eq!(
            Message::decode(Command::AuthOk, &mut src),
            Err(ProtocolError::TrailingBytes(1))
        );
    }

    #[test]
    fn truncated_payload_is_rejected() {
        let mut src = &[0u8; 4][..];
        assert!(matches!(
            Message::decode(Command::Authorize, &mut src),
            Err(ProtocolError::UnexpectedEof(_))
        ));
    }

    #[test]
    fn ack_range_count_limit() {
        let too_many = MAX_ACK_RANGES + 1;

        let msg = Message::Ack {
            largest_acked: 0,
            ranges: vec![(0, 0); too_many],
        };
        let mut buf = BytesMut::new();
        assert_eq!(
            msg.encode(&mut buf),
            Err(ProtocolError::TooManyAckRanges {
                count: too_many,
                max: MAX_ACK_RANGES,
            })
        );

        let mut payload = BytesMut::new();
        payload.put_u64(0);
        payload.put_u16(too_many as u16);
        let mut src = payload.freeze();
        assert_eq!(
            Message::decode(Command::Ack, &mut src),
            Err(ProtocolError::TooManyAckRanges {
                count: too_many,
                max: MAX_ACK_RANGES,
            })
        );
    }

    fn hex(bytes: &[u8]) -> String {
        bytes
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn frame_payload(message: &Message) -> Bytes {
        let mut buf = BytesMut::new();
        message.encode(&mut buf).unwrap();
        buf.freeze()
    }

    fn encode_frame(
        command: Command,
        stream_id: u16,
        packet_number: u64,
        stream_offset: u64,
        flags: FrameFlags,
        payload: Bytes,
    ) -> String {
        let bytes = Frame::new(Version::V1, command, stream_id, payload)
            .with_packet_number(packet_number)
            .with_stream_offset(stream_offset)
            .with_flags(flags)
            .encode(|_| Bytes::new())
            .unwrap();

        hex(&bytes)
    }

    #[test]
    fn wire_test_vectors() {
        let ping = Message::Ping {
            timestamp: Utc.timestamp_millis_opt(0).single().unwrap(),
        };
        assert_eq!(
            encode_frame(
                Command::Ping,
                0,
                0,
                0,
                FrameFlags::empty(),
                frame_payload(&ping),
            ),
            "67 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
             00 00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 \
             00 00 00 00"
        );

        let authorize = Message::Authorize {
            session_id: Uuid::from_bytes([
                0x01, 0x8F, 0x3B, 0x1E, 0x7C, 0x2A, 0x7D, 0x4E, 0x9A, 0x1B, 0x2C, 0x3D, 0x4E, 0x5F,
                0x60, 0x71,
            ]),
            timestamp: ts(),
            hmac: [
                0x75, 0xD2, 0xD3, 0xDF, 0xF1, 0x06, 0x96, 0x95, 0xFA, 0x73, 0x2E, 0x25, 0xD5, 0x52,
                0x3C, 0x54, 0x4E, 0x78, 0xD4, 0x57, 0xAA, 0xCE, 0x12, 0x91, 0x77, 0xFD, 0x84, 0x75,
                0xB1, 0xC4, 0xAA, 0x2F,
            ],
        };
        assert_eq!(
            encode_frame(
                Command::Authorize,
                0,
                1,
                0,
                FrameFlags::empty(),
                frame_payload(&authorize),
            ),
            "67 01 02 00 00 00 00 00 00 00 00 00 00 00 00 01 \
             00 00 00 00 00 00 00 00 00 38 00 00 01 8F 3B 1E \
             7C 2A 7D 4E 9A 1B 2C 3D 4E 5F 60 71 00 00 01 8B \
             CF E5 68 7B 75 D2 D3 DF F1 06 96 95 FA 73 2E 25 \
             D5 52 3C 54 4E 78 D4 57 AA CE 12 91 77 FD 84 75 \
             B1 C4 AA 2F"
        );

        let tcp_open = Message::TcpOpen {
            stream_flags: StreamFlags::COMPRESS_ZSTD,
            target: TargetAddress::Domain("example.com".to_string(), 443),
        };
        assert_eq!(
            encode_frame(
                Command::TcpOpen,
                1,
                2,
                0,
                FrameFlags::empty(),
                frame_payload(&tcp_open),
            ),
            "67 01 10 00 00 00 00 01 00 00 00 00 00 00 00 02 \
             00 00 00 00 00 00 00 00 00 11 00 00 00 01 03 0B \
             65 78 61 6D 70 6C 65 2E 63 6F 6D 01 BB"
        );

        let tcp_data_start = Message::TcpData {
            data: Bytes::from_static(b"hello"),
        };
        assert_eq!(
            encode_frame(
                Command::TcpData,
                1,
                3,
                0,
                FrameFlags::empty(),
                frame_payload(&tcp_data_start),
            ),
            "67 01 12 00 00 00 00 01 00 00 00 00 00 00 00 03 \
             00 00 00 00 00 00 00 00 00 05 00 00 68 65 6C 6C \
             6F"
        );

        let tcp_data_compressed = Message::TcpData {
            data: Bytes::from_static(&[
                0x00, 0x00, 0x00, 0x05, 0x28, 0xB5, 0x2F, 0xFD, 0x20, 0x05, 0x29, 0x00, 0x00, 0x68,
                0x65, 0x6C, 0x6C, 0x6F,
            ]),
        };
        assert_eq!(
            encode_frame(
                Command::TcpData,
                3,
                4,
                0,
                FrameFlags::COMPRESSED,
                frame_payload(&tcp_data_compressed),
            ),
            "67 01 12 00 00 02 00 03 00 00 00 00 00 00 00 04 \
             00 00 00 00 00 00 00 00 00 12 00 00 00 00 00 05 \
             28 B5 2F FD 20 05 29 00 00 68 65 6C 6C 6F"
        );

        let tcp_data_fin = Message::TcpData {
            data: Bytes::from_static(b"world"),
        };
        assert_eq!(
            encode_frame(
                Command::TcpData,
                1,
                5,
                5,
                FrameFlags::FIN,
                frame_payload(&tcp_data_fin),
            ),
            "67 01 12 00 00 01 00 01 00 00 00 00 00 00 00 05 \
             00 00 00 00 00 00 00 05 00 05 00 00 77 6F 72 6C \
             64"
        );

        let udp_data = Message::UdpData {
            target: TargetAddress::Ip("192.0.2.1:53".parse().unwrap()),
            data: Bytes::from_static(&[0x01, 0x02, 0x03]),
        };
        assert_eq!(
            encode_frame(
                Command::UdpData,
                5,
                6,
                0,
                FrameFlags::empty(),
                frame_payload(&udp_data),
            ),
            "67 01 22 00 00 00 00 05 00 00 00 00 00 00 00 06 \
             00 00 00 00 00 00 00 00 00 0A 00 00 01 C0 00 02 \
             01 00 35 01 02 03"
        );

        let tcp_close = Message::TcpClose { reason: None };
        assert_eq!(
            encode_frame(
                Command::TcpClose,
                1,
                7,
                10,
                FrameFlags::empty(),
                frame_payload(&tcp_close),
            ),
            "67 01 13 00 00 00 00 01 00 00 00 00 00 00 00 07 \
             00 00 00 00 00 00 00 0A 00 01 00 00 00"
        );

        let pong = Message::Pong {
            timestamp: Utc.timestamp_millis_opt(100).single().unwrap(),
        };
        assert_eq!(
            encode_frame(
                Command::Pong,
                0,
                8,
                0,
                FrameFlags::empty(),
                frame_payload(&pong),
            ),
            "67 01 01 00 00 00 00 00 00 00 00 00 00 00 00 08 \
             00 00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 \
             00 00 00 64"
        );

        let window_connection = Message::WindowUpdate {
            max_offset: 1 << 20,
        };
        assert_eq!(
            encode_frame(
                Command::WindowUpdate,
                0,
                9,
                0,
                FrameFlags::empty(),
                frame_payload(&window_connection),
            ),
            "67 01 03 00 00 00 00 00 00 00 00 00 00 00 00 09 \
             00 00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 \
             00 10 00 00"
        );

        let window_stream = Message::WindowUpdate {
            max_offset: 1 << 18,
        };
        assert_eq!(
            encode_frame(
                Command::WindowUpdate,
                1,
                10,
                0,
                FrameFlags::empty(),
                frame_payload(&window_stream),
            ),
            "67 01 03 00 00 00 00 01 00 00 00 00 00 00 00 0A \
             00 00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 \
             00 04 00 00"
        );

        let tcp_open_result = Message::TcpOpenResult {
            stream_flags: StreamFlags::COMPRESS_ZSTD,
            result: Ok(()),
        };
        assert_eq!(
            encode_frame(
                Command::TcpOpenResult,
                1,
                11,
                0,
                FrameFlags::empty(),
                frame_payload(&tcp_open_result),
            ),
            "67 01 11 00 00 00 00 01 00 00 00 00 00 00 00 0B \
             00 00 00 00 00 00 00 00 00 03 00 00 00 01 00"
        );

        let udp_associate_result = Message::UdpAssociateResult {
            stream_flags: StreamFlags::empty(),
            bound_addr: TargetAddress::Ip("192.0.2.1:12345".parse().unwrap()),
            result: Ok(()),
        };
        assert_eq!(
            encode_frame(
                Command::UdpAssociateResult,
                5,
                12,
                0,
                FrameFlags::empty(),
                frame_payload(&udp_associate_result),
            ),
            "67 01 21 00 00 00 00 05 00 00 00 00 00 00 00 0C \
             00 00 00 00 00 00 00 00 00 0A 00 00 00 00 00 01 \
             C0 00 02 01 30 39"
        );

        let goaway = Message::GoAway {
            last_stream_id: 3,
            reason: None,
        };
        assert_eq!(
            encode_frame(
                Command::GoAway,
                0,
                13,
                0,
                FrameFlags::empty(),
                frame_payload(&goaway),
            ),
            "67 01 06 00 00 00 00 00 00 00 00 00 00 00 00 0D \
             00 00 00 00 00 00 00 00 00 03 00 00 00 03 00"
        );

        let ipv6 = Message::UdpData {
            target: TargetAddress::Ip("[2001:db8::1]:53".parse().unwrap()),
            data: Bytes::from_static(&[0x01, 0x02, 0x03]),
        };
        assert_eq!(
            encode_frame(
                Command::UdpData,
                5,
                14,
                0,
                FrameFlags::empty(),
                frame_payload(&ipv6),
            ),
            "67 01 22 00 00 00 00 05 00 00 00 00 00 00 00 0E \
             00 00 00 00 00 00 00 00 00 16 00 00 02 20 01 0D \
             B8 00 00 00 00 00 00 00 00 00 00 00 01 00 35 01 \
             02 03"
        );

        let padded = Frame::new(
            Version::V1,
            Command::TcpData,
            1,
            frame_payload(&Message::TcpData {
                data: Bytes::from_static(b"hi"),
            }),
        )
        .with_packet_number(15)
        .with_padding(4)
        .encode(|len| Bytes::from(vec![0xAA; len]))
        .unwrap();
        assert_eq!(
            hex(&padded),
            "67 01 12 00 00 00 00 01 00 00 00 00 00 00 00 0F \
             00 00 00 00 00 00 00 00 00 02 00 04 68 69 AA AA \
             AA AA"
        );

        let empty_fin = encode_frame(Command::TcpData, 1, 17, 10, FrameFlags::FIN, Bytes::new());
        assert_eq!(
            empty_fin,
            "67 01 12 00 00 01 00 01 00 00 00 00 00 00 00 11 \
             00 00 00 00 00 00 00 0A 00 00 00 00"
        );
    }

    #[test]
    fn negative_domain_vector() {
        let mut wire = Bytes::from_static(&[
            0x67, 0x01, 0x10, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00,
            0x00, 0x00, 0x03, 0x00, 0x01, 0xBB,
        ]);
        let frame = Frame::decode(&mut wire).unwrap();
        let mut payload = frame.payload().clone();
        assert_eq!(
            Message::decode(frame.command(), &mut payload),
            Err(ProtocolError::InvalidDomain)
        );
    }
}
