use crate::proto::error::ProtocolError;

#[repr(u8)]
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Command {
    // Service commands
    Ping = 0x00,
    Pong = 0x01,
    Authorize = 0x02,
    WindowUpdate = 0x03,
    AuthOk = 0x04,
    AuthErr = 0x05,
    GoAway = 0x06,
    /// Reserved for the future reliable transport profile (Profile D).
    Ack = 0x07,

    // TCP commands
    TcpOpen = 0x10,
    TcpOpenResult = 0x11,
    TcpData = 0x12,
    TcpClose = 0x13,
    TcpReset = 0x14,

    // UDP commands
    UdpAssociate = 0x20,
    UdpAssociateResult = 0x21,
    UdpData = 0x22,
    UdpTerminate = 0x23,
}

impl Command {
    /// Returns `true` for service commands (class `0x0X`).
    pub fn is_service(self) -> bool {
        matches!(
            self,
            Self::Ping
                | Self::Pong
                | Self::Authorize
                | Self::WindowUpdate
                | Self::AuthOk
                | Self::AuthErr
                | Self::GoAway
                | Self::Ack
        )
    }

    /// Returns `true` for commands that are only valid on the control stream
    /// (`Stream ID = 0`). `WindowUpdate` is excluded because it is also valid
    /// on data streams for per-stream flow control.
    pub fn is_control_only(self) -> bool {
        matches!(
            self,
            Self::Ping
                | Self::Pong
                | Self::Authorize
                | Self::AuthOk
                | Self::AuthErr
                | Self::GoAway
                | Self::Ack
        )
    }

    /// Returns `true` if the `FIN` flag is allowed on this command.
    /// `FIN` is only valid on `TcpData` (including empty payload).
    pub fn allows_fin(self) -> bool {
        matches!(self, Self::TcpData)
    }

    /// Returns `true` if the `COMPRESSED` flag is allowed on this command.
    /// Compression is only meaningful on data commands.
    pub fn allows_compressed(self) -> bool {
        matches!(self, Self::TcpData | Self::UdpData)
    }

    /// Returns `true` if a non-zero `Stream Offset` is meaningful on this
    /// command. Control, open/result and UDP frames must carry zero.
    pub fn allows_stream_offset(self) -> bool {
        matches!(self, Self::TcpData | Self::TcpClose | Self::TcpReset)
    }
}

impl TryFrom<u8> for Command {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x00 => Ok(Self::Ping),
            0x01 => Ok(Self::Pong),
            0x02 => Ok(Self::Authorize),
            0x03 => Ok(Self::WindowUpdate),
            0x04 => Ok(Self::AuthOk),
            0x05 => Ok(Self::AuthErr),
            0x06 => Ok(Self::GoAway),
            0x07 => Ok(Self::Ack),

            0x10 => Ok(Self::TcpOpen),
            0x11 => Ok(Self::TcpOpenResult),
            0x12 => Ok(Self::TcpData),
            0x13 => Ok(Self::TcpClose),
            0x14 => Ok(Self::TcpReset),

            0x20 => Ok(Self::UdpAssociate),
            0x21 => Ok(Self::UdpAssociateResult),
            0x22 => Ok(Self::UdpData),
            0x23 => Ok(Self::UdpTerminate),

            cmd => Err(ProtocolError::UnknownCommand(cmd)),
        }
    }
}
