use thiserror::Error;

#[derive(Error, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("Command `{0:#04X}` does not exist")]
    UnknownCommand(u8),

    #[error("Protocol version `{0:#04X}` is unknown or unsupported")]
    UnknownVersion(u8),

    #[error("Invalid magic byte `{0:#04X}` (expected `0x67`)")]
    MagicIncorrect(u8),

    #[error("Reserved byte must be zero, got `{0:#04X}`")]
    InvalidReserved(u8),

    #[error("Invalid frame flags `{0:#06X}`")]
    InvalidFlags(u16),

    #[error("Invalid stream flags `{0:#06X}`")]
    InvalidStreamFlags(u16),

    #[error("`Stream Offset` must be zero on command `{command:#04X}`, got `{offset}`")]
    InvalidStreamOffset { command: u8, offset: u64 },

    #[error("`FIN` flag is not allowed on command `{0:#04X}`")]
    FinNotAllowed(u8),

    #[error("`COMPRESSED` flag is not allowed on command `{0:#04X}`")]
    CompressionNotAllowed(u8),

    #[error("`COMPRESSED` flag requires a non-empty payload")]
    CompressedEmptyPayload,

    #[error("`TcpData` with empty payload requires the `FIN` flag")]
    EmptyTcpDataWithoutFin,

    #[error("`FRAGMENTED` flag is not allowed in Profile S")]
    FragmentedNotAllowed,

    #[error("Frame of {size} bytes exceeds maximum of {max} bytes")]
    FrameTooLarge { size: usize, max: usize },

    #[error("Unexpected end of buffer, need at least {0} more byte(s)")]
    UnexpectedEof(usize),

    #[error("Payload of {size} bytes exceeds maximum of {max} bytes")]
    PayloadTooLarge { size: usize, max: usize },

    #[error("Padding of {size} bytes exceeds maximum of {max} bytes")]
    PaddingTooLarge { size: usize, max: usize },

    #[error("Padding generator returned {got} bytes, expected {expected}")]
    PaddingLengthMismatch { expected: usize, got: usize },

    #[error("{0} trailing byte(s) left in payload")]
    TrailingBytes(usize),

    #[error("Too many ACK ranges: {count} (maximum is {max})")]
    TooManyAckRanges { count: usize, max: usize },

    #[error("Invalid connection error code `{0:#04X}`")]
    InvalidConnError(u8),

    #[error("Invalid timestamp with milliseconds: {0}")]
    InvalidTimestamp(u64),

    #[error("Invalid address type `{0:#04X}`")]
    InvalidAddressType(u8),

    #[error("Invalid domain name")]
    InvalidDomain,

    #[error("Domain name of {0} bytes exceeds maximum of 255 bytes")]
    DomainTooLong(usize),
}

#[repr(u8)]
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ConnError {
    Timeout = 0x01,
    RemoteClosed = 0x02,
    NoRoute = 0x03,
    QuotaExceeded = 0x04,
    DnsFailure = 0x05,
    ConnectionRefused = 0x06,
    PermissionDenied = 0x07,
    InvalidAddress = 0x08,
    AuthFailed = 0x09,
    ProtocolError = 0x0A,
    Internal = 0x0B,
    StreamIdExhausted = 0x0C,
}

impl TryFrom<u8> for ConnError {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x01 => Ok(Self::Timeout),
            0x02 => Ok(Self::RemoteClosed),
            0x03 => Ok(Self::NoRoute),
            0x04 => Ok(Self::QuotaExceeded),
            0x05 => Ok(Self::DnsFailure),
            0x06 => Ok(Self::ConnectionRefused),
            0x07 => Ok(Self::PermissionDenied),
            0x08 => Ok(Self::InvalidAddress),
            0x09 => Ok(Self::AuthFailed),
            0x0A => Ok(Self::ProtocolError),
            0x0B => Ok(Self::Internal),
            0x0C => Ok(Self::StreamIdExhausted),

            byte => Err(ProtocolError::InvalidConnError(byte)),
        }
    }
}
