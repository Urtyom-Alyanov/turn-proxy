use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::proto::{
    HEADER_SIZE, MAGIC_BYTE, MAX_FRAME_SIZE, MAX_PADDING, MAX_PAYLOAD, command::Command,
    error::ProtocolError,
};

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct FrameFlags: u16 {
        /// Stream is closed for writing (`TCP FIN` analogue).
        const FIN        = 0b0000_0000_0000_0001;
        /// Payload is compressed with ZSTD.
        const COMPRESSED = 0b0000_0000_0000_0010;
        /// Frame is a fragment. Reserved for Profile D (pure DTLS).
        const FRAGMENTED = 0b0000_0000_0000_0100;
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    V1 = 0x01,
}

impl TryFrom<u8> for Version {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x01 => Ok(Self::V1),
            ver => Err(ProtocolError::UnknownVersion(ver)),
        }
    }
}

/// Transport profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Reliable ordered message transport (SCTP/WebRTC DataChannel).
    S,
    /// Pure DTLS over UDP (planned). Uses `FRAGMENTED` and `Ack`.
    D,
}

fn validate_stream_offset(command: Command, stream_offset: u64) -> Result<(), ProtocolError> {
    if stream_offset != 0 && !command.allows_stream_offset() {
        return Err(ProtocolError::InvalidStreamOffset {
            command: command as u8,
            offset: stream_offset,
        });
    }

    Ok(())
}

fn validate_flags(
    profile: Profile,
    command: Command,
    flags: FrameFlags,
    payload_length: usize,
) -> Result<(), ProtocolError> {
    if profile == Profile::S && flags.contains(FrameFlags::FRAGMENTED) {
        return Err(ProtocolError::FragmentedNotAllowed);
    }

    if flags.contains(FrameFlags::FIN) && !command.allows_fin() {
        return Err(ProtocolError::FinNotAllowed(command as u8));
    }

    if flags.contains(FrameFlags::COMPRESSED) {
        if !command.allows_compressed() {
            return Err(ProtocolError::CompressionNotAllowed(command as u8));
        }

        if payload_length == 0 {
            return Err(ProtocolError::CompressedEmptyPayload);
        }
    }

    if command == Command::TcpData && payload_length == 0 && !flags.contains(FrameFlags::FIN) {
        return Err(ProtocolError::EmptyTcpDataWithoutFin);
    }

    Ok(())
}

/// A protocol frame.
///
/// ```shell
/// 0                   1                   2                   3
/// 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// |   Magic Byte  |    Version    |    Command    |    Reserved   |
/// |     (0x67)    |    (1 byte)   |    (1 byte)   |     (0x00)    |
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// |          Frame Flags          |           Stream ID           |
/// |           (2 bytes)           |           (2 bytes)           |
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// |                       Packet Number (8 bytes)                 |
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// |                       Stream Offset (8 bytes)                 |
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// |       Payload Length (N)      |       Padding Length (L)      |
/// |           (2 bytes)           |           (2 bytes)           |
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// |                       Payload (N bytes)                       |
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// |                       Padding (L bytes)                       |
/// +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    version: Version,
    command: Command,

    stream_id: u16,
    packet_number: u64,
    stream_offset: u64,

    padding_length: usize,
    flags: FrameFlags,

    payload: Bytes,
}

impl Frame {
    pub fn new(version: Version, command: Command, stream_id: u16, payload: Bytes) -> Self {
        Self {
            version,
            command,
            stream_id,
            packet_number: 0,
            stream_offset: 0,
            padding_length: 0,
            flags: FrameFlags::empty(),
            payload,
        }
    }

    pub fn with_packet_number(mut self, packet_number: u64) -> Self {
        self.packet_number = packet_number;
        self
    }

    pub fn with_stream_offset(mut self, stream_offset: u64) -> Self {
        self.stream_offset = stream_offset;
        self
    }

    pub fn with_flags(mut self, flags: FrameFlags) -> Self {
        self.flags = flags;
        self
    }

    pub fn with_padding(mut self, padding_length: usize) -> Self {
        self.padding_length = padding_length;
        self
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn command(&self) -> Command {
        self.command
    }

    pub fn stream_id(&self) -> u16 {
        self.stream_id
    }

    pub fn packet_number(&self) -> u64 {
        self.packet_number
    }

    pub fn stream_offset(&self) -> u64 {
        self.stream_offset
    }

    pub fn flags(&self) -> FrameFlags {
        self.flags
    }

    pub fn payload(&self) -> &Bytes {
        &self.payload
    }

    pub fn padding_length(&self) -> usize {
        self.padding_length
    }

    /// Encode the frame into a byte buffer using Profile S.
    ///
    /// `padding_generator` receives the requested padding length and must
    /// return exactly that many bytes.
    pub fn encode(&self, padding_generator: fn(usize) -> Bytes) -> Result<Bytes, ProtocolError> {
        self.encode_profile(Profile::S, padding_generator)
    }

    /// Encode the frame for the given transport profile.
    pub fn encode_profile(
        &self,
        profile: Profile,
        padding_generator: fn(usize) -> Bytes,
    ) -> Result<Bytes, ProtocolError> {
        let payload_length = self.payload.len();

        if payload_length > MAX_PAYLOAD {
            return Err(ProtocolError::PayloadTooLarge {
                size: payload_length,
                max: MAX_PAYLOAD,
            });
        }

        if self.padding_length > MAX_PADDING {
            return Err(ProtocolError::PaddingTooLarge {
                size: self.padding_length,
                max: MAX_PADDING,
            });
        }

        let total_size = HEADER_SIZE + payload_length + self.padding_length;
        if total_size > MAX_FRAME_SIZE {
            return Err(ProtocolError::FrameTooLarge {
                size: total_size,
                max: MAX_FRAME_SIZE,
            });
        }

        validate_stream_offset(self.command, self.stream_offset)?;
        validate_flags(profile, self.command, self.flags, payload_length)?;

        let padding = padding_generator(self.padding_length);
        if padding.len() != self.padding_length {
            return Err(ProtocolError::PaddingLengthMismatch {
                expected: self.padding_length,
                got: padding.len(),
            });
        }

        let mut byt = BytesMut::with_capacity(HEADER_SIZE + payload_length + self.padding_length);

        // HEADER
        byt.put_u8(MAGIC_BYTE);
        byt.put_u8(self.version as u8);
        byt.put_u8(self.command as u8);
        byt.put_u8(0u8); // Reserved

        byt.put_u16(self.flags.bits());
        byt.put_u16(self.stream_id);

        byt.put_u64(self.packet_number);
        byt.put_u64(self.stream_offset);

        byt.put_u16(payload_length as u16);
        byt.put_u16(self.padding_length as u16);

        // PAYLOAD + PADDING
        byt.put_slice(&self.payload);
        byt.put_slice(&padding);

        Ok(byt.freeze())
    }

    /// Decode a frame from a contiguous buffer using Profile S.
    ///
    /// A single DataChannel message is expected to hold exactly one frame, so
    /// the buffer is contiguous. A truncated frame is `UnexpectedEof`; the
    /// buffer is left untouched in that case.
    pub fn decode<B: Buf>(src: &mut B) -> Result<Self, ProtocolError> {
        Self::decode_profile(Profile::S, src)
    }

    /// Decode a frame for the given transport profile.
    pub fn decode_profile<B: Buf>(profile: Profile, src: &mut B) -> Result<Self, ProtocolError> {
        let header = src.chunk();
        if header.len() < HEADER_SIZE {
            return Err(ProtocolError::UnexpectedEof(HEADER_SIZE - header.len()));
        }

        let magic = header[0];
        let version = Version::try_from(header[1])?;
        let command = Command::try_from(header[2])?;
        let reserved = header[3];

        let flags_bits = u16::from_be_bytes([header[4], header[5]]);
        let stream_id = u16::from_be_bytes([header[6], header[7]]);

        let packet_number = u64::from_be_bytes(header[8..16].try_into().unwrap());
        let stream_offset = u64::from_be_bytes(header[16..24].try_into().unwrap());

        let payload_length = u16::from_be_bytes([header[24], header[25]]) as usize;
        let padding_length = u16::from_be_bytes([header[26], header[27]]) as usize;

        if magic != MAGIC_BYTE {
            return Err(ProtocolError::MagicIncorrect(magic));
        }

        if reserved != 0 {
            return Err(ProtocolError::InvalidReserved(reserved));
        }

        let total = HEADER_SIZE + payload_length + padding_length;
        if total > MAX_FRAME_SIZE {
            return Err(ProtocolError::FrameTooLarge {
                size: total,
                max: MAX_FRAME_SIZE,
            });
        }

        if src.remaining() < total {
            return Err(ProtocolError::UnexpectedEof(total - src.remaining()));
        }

        let flags =
            FrameFlags::from_bits(flags_bits).ok_or(ProtocolError::InvalidFlags(flags_bits))?;

        validate_stream_offset(command, stream_offset)?;
        validate_flags(profile, command, flags, payload_length)?;

        src.advance(HEADER_SIZE);

        let payload = src.copy_to_bytes(payload_length);
        let _padding = src.copy_to_bytes(padding_length);

        Ok(Self {
            version,
            command,
            stream_id,
            packet_number,
            stream_offset,
            padding_length,
            flags,
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_padding(_len: usize) -> Bytes {
        Bytes::new()
    }

    fn fill_padding(len: usize) -> Bytes {
        Bytes::from(vec![0xAA; len])
    }

    fn sample_frame() -> Frame {
        Frame::new(
            Version::V1,
            Command::TcpData,
            7,
            Bytes::from_static(b"hello"),
        )
        .with_packet_number(42)
        .with_stream_offset(1024)
        .with_flags(FrameFlags::FIN | FrameFlags::COMPRESSED)
        .with_padding(16)
    }

    #[test]
    fn roundtrip() {
        let frame = sample_frame();
        let bytes = frame.encode(fill_padding).unwrap();
        assert_eq!(bytes.len(), HEADER_SIZE + 5 + 16);

        let mut buf = bytes;
        let decoded = Frame::decode(&mut buf).unwrap();

        assert_eq!(decoded, frame);
        assert!(!buf.has_remaining());
    }

    #[test]
    fn header_is_28_bytes() {
        let frame = Frame::new(Version::V1, Command::Ping, 0, Bytes::new());
        let bytes = frame.encode(no_padding).unwrap();
        assert_eq!(bytes.len(), 28);
    }

    #[test]
    fn incomplete_returns_unexpected_eof_without_consuming() {
        let frame = sample_frame();
        let bytes = frame.encode(fill_padding).unwrap();
        let mut buf = &bytes[..HEADER_SIZE + 2];

        assert_eq!(
            Frame::decode(&mut buf),
            Err(ProtocolError::UnexpectedEof(19))
        );
        assert_eq!(buf.len(), HEADER_SIZE + 2);
    }

    #[test]
    fn truncation_takes_precedence_over_semantic_errors() {
        let mut bytes = [0u8; HEADER_SIZE];
        bytes[0] = MAGIC_BYTE;
        bytes[1] = Version::V1 as u8;
        bytes[2] = Command::Ping as u8;
        bytes[4..6].copy_from_slice(&0x8000u16.to_be_bytes());
        bytes[16..24].copy_from_slice(&1u64.to_be_bytes());
        bytes[24..26].copy_from_slice(&1u16.to_be_bytes());

        let mut buf = &bytes[..];
        assert_eq!(
            Frame::decode(&mut buf),
            Err(ProtocolError::UnexpectedEof(1))
        );
    }

    #[test]
    fn invalid_magic() {
        let frame = Frame::new(Version::V1, Command::Ping, 0, Bytes::new());
        let mut bytes = frame.encode(no_padding).unwrap().to_vec();
        bytes[0] = 0x00;

        let mut buf = &bytes[..];
        assert_eq!(
            Frame::decode(&mut buf),
            Err(ProtocolError::MagicIncorrect(0x00))
        );
    }

    #[test]
    fn invalid_version() {
        let frame = Frame::new(Version::V1, Command::Ping, 0, Bytes::new());
        let mut bytes = frame.encode(no_padding).unwrap().to_vec();
        bytes[1] = 0x09;

        let mut buf = &bytes[..];
        assert_eq!(
            Frame::decode(&mut buf),
            Err(ProtocolError::UnknownVersion(0x09))
        );
    }

    #[test]
    fn invalid_reserved() {
        let frame = Frame::new(Version::V1, Command::Ping, 0, Bytes::new());
        let mut bytes = frame.encode(no_padding).unwrap().to_vec();
        bytes[3] = 0x01;

        let mut buf = &bytes[..];
        assert_eq!(
            Frame::decode(&mut buf),
            Err(ProtocolError::InvalidReserved(0x01))
        );
    }

    #[test]
    fn invalid_flags() {
        let frame = Frame::new(Version::V1, Command::Ping, 0, Bytes::new());
        let mut bytes = frame.encode(no_padding).unwrap().to_vec();
        bytes[4] = 0x80;

        let mut buf = &bytes[..];
        assert_eq!(
            Frame::decode(&mut buf),
            Err(ProtocolError::InvalidFlags(0x8000))
        );
    }

    #[test]
    fn padding_generator_mismatch() {
        let frame = sample_frame();
        assert!(matches!(
            frame.encode(no_padding),
            Err(ProtocolError::PaddingLengthMismatch { .. })
        ));
    }

    #[test]
    fn fin_is_rejected_outside_tcp_data() {
        let frame =
            Frame::new(Version::V1, Command::TcpClose, 7, Bytes::new()).with_flags(FrameFlags::FIN);

        assert_eq!(
            frame.encode(no_padding),
            Err(ProtocolError::FinNotAllowed(Command::TcpClose as u8))
        );
    }

    #[test]
    fn compression_is_rejected_on_control_commands() {
        let frame = Frame::new(Version::V1, Command::Ping, 0, Bytes::from_static(b"x"))
            .with_flags(FrameFlags::COMPRESSED);

        assert_eq!(
            frame.encode(no_padding),
            Err(ProtocolError::CompressionNotAllowed(Command::Ping as u8))
        );
    }

    #[test]
    fn stream_offset_is_rejected_on_commands_that_do_not_use_it() {
        let control = Frame::new(Version::V1, Command::Ping, 0, Bytes::new()).with_stream_offset(1);
        assert_eq!(
            control.encode(no_padding),
            Err(ProtocolError::InvalidStreamOffset {
                command: Command::Ping as u8,
                offset: 1,
            })
        );

        let udp = Frame::new(Version::V1, Command::UdpData, 5, Bytes::new()).with_stream_offset(1);
        assert_eq!(
            udp.encode(no_padding),
            Err(ProtocolError::InvalidStreamOffset {
                command: Command::UdpData as u8,
                offset: 1,
            })
        );
    }

    #[test]
    fn empty_compressed_payload_is_rejected() {
        let frame = Frame::new(Version::V1, Command::TcpData, 7, Bytes::new())
            .with_flags(FrameFlags::FIN | FrameFlags::COMPRESSED);

        assert_eq!(
            frame.encode(no_padding),
            Err(ProtocolError::CompressedEmptyPayload)
        );
    }

    #[test]
    fn empty_tcp_data_without_fin_is_rejected() {
        let frame = Frame::new(Version::V1, Command::TcpData, 7, Bytes::new());
        assert_eq!(
            frame.encode(no_padding),
            Err(ProtocolError::EmptyTcpDataWithoutFin)
        );

        let fin =
            Frame::new(Version::V1, Command::TcpData, 7, Bytes::new()).with_flags(FrameFlags::FIN);
        assert!(fin.encode(no_padding).is_ok());
    }

    #[test]
    fn frame_larger_than_limit_is_rejected() {
        let frame = Frame::new(
            Version::V1,
            Command::TcpData,
            7,
            Bytes::from(vec![0u8; MAX_PAYLOAD]),
        );

        assert_eq!(
            frame.encode(no_padding),
            Err(ProtocolError::FrameTooLarge {
                size: HEADER_SIZE + MAX_PAYLOAD,
                max: MAX_FRAME_SIZE,
            })
        );
    }

    #[test]
    fn oversized_frame_is_rejected_on_decode() {
        let mut bytes = vec![0u8; HEADER_SIZE + MAX_PAYLOAD];
        bytes[0] = MAGIC_BYTE;
        bytes[1] = Version::V1 as u8;
        bytes[2] = Command::TcpData as u8;
        bytes[24..26].copy_from_slice(&(MAX_PAYLOAD as u16).to_be_bytes());

        let mut buf = &bytes[..];
        assert_eq!(
            Frame::decode(&mut buf),
            Err(ProtocolError::FrameTooLarge {
                size: HEADER_SIZE + MAX_PAYLOAD,
                max: MAX_FRAME_SIZE,
            })
        );
    }

    #[test]
    fn fragmented_is_rejected_in_profile_s() {
        let frame = Frame::new(Version::V1, Command::TcpData, 7, Bytes::from_static(b"x"))
            .with_flags(FrameFlags::FRAGMENTED);

        assert_eq!(
            frame.encode(no_padding),
            Err(ProtocolError::FragmentedNotAllowed)
        );
        assert!(frame.encode_profile(Profile::D, no_padding).is_ok());
    }

    fn hex_bytes(s: &str) -> Bytes {
        Bytes::from(
            s.split_whitespace()
                .map(|b| u8::from_str_radix(b, 16).unwrap())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn negative_wire_vectors() {
        let cases = [
            (
                "67 01 00 01 00 00 00 00 00 00 00 00 00 00 00 00 \
                 00 00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 \
                 00 00 00 00",
                ProtocolError::InvalidReserved(0x01),
            ),
            (
                "67 01 00 00 00 08 00 00 00 00 00 00 00 00 00 00 \
                 00 00 00 00 00 00 00 00 00 08 00 00 00 00 00 00 \
                 00 00 00 00",
                ProtocolError::InvalidFlags(0x0008),
            ),
            (
                "67 01 12 00 00 02 00 01 00 00 00 00 00 00 00 01 \
                 00 00 00 00 00 00 00 00 00 00 00 00",
                ProtocolError::CompressedEmptyPayload,
            ),
            (
                "67 01 12 00 00 00 00 01 00 00 00 00 00 00 00 10 \
                 00 00 00 00 00 00 00 00 00 00 00 00",
                ProtocolError::EmptyTcpDataWithoutFin,
            ),
            (
                "67 01 20 00 00 00 00 05 00 00 00 00 00 00 00 12 \
                 00 00 00 00 00 00 00 01 00 02 00 00 00 00",
                ProtocolError::InvalidStreamOffset {
                    command: Command::UdpAssociate as u8,
                    offset: 1,
                },
            ),
            (
                "67 01 10 00 00 00 00 01 00 00 00 00 00 00 00 13 \
                 00 00 00 00 00 00 00 01 00 09 00 00 00 00 01 C0 \
                 00 02 01 01 BB",
                ProtocolError::InvalidStreamOffset {
                    command: Command::TcpOpen as u8,
                    offset: 1,
                },
            ),
            (
                "67 01 13 00 00 01 00 01 00 00 00 00 00 00 00 01 \
                 00 00 00 00 00 00 00 00 00 01 00 00 00",
                ProtocolError::FinNotAllowed(Command::TcpClose as u8),
            ),
            (
                "67 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
                 00 00 00 00 00 00 00 01 00 00 00 00",
                ProtocolError::InvalidStreamOffset {
                    command: Command::Ping as u8,
                    offset: 1,
                },
            ),
            (
                "67 01 22 00 00 00 00 05 00 00 00 00 00 00 00 00 \
                 00 00 00 00 00 00 00 01 00 00 00 00",
                ProtocolError::InvalidStreamOffset {
                    command: Command::UdpData as u8,
                    offset: 1,
                },
            ),
        ];

        for (wire, expected) in cases {
            let mut src = hex_bytes(wire);
            assert_eq!(Frame::decode(&mut src), Err(expected));
        }

        let mut incomplete = hex_bytes(
            "67 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 \
             00 00 00 00 00 00 00 00 00 08 00 00 00 00 00 00",
        );
        assert_eq!(
            Frame::decode(&mut incomplete),
            Err(ProtocolError::UnexpectedEof(4))
        );
    }
}
