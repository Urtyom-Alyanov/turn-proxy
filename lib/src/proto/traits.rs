use bytes::{Buf, BytesMut};

use crate::proto::error::ProtocolError;

pub trait ProtocolDecode: Sized {
    fn decode(buf: &mut impl Buf) -> Result<Self, ProtocolError>;
}

pub trait ProtocolEncode {
    fn encode(&self, buf: &mut BytesMut) -> Result<(), ProtocolError>;
}

/// Read a fixed-size array of bytes from `buf` without panicking.
pub(crate) fn take<const N: usize>(buf: &mut impl Buf) -> Result<[u8; N], ProtocolError> {
    if buf.remaining() < N {
        return Err(ProtocolError::UnexpectedEof(N - buf.remaining()));
    }

    let mut arr = [0u8; N];
    buf.copy_to_slice(&mut arr);
    Ok(arr)
}

pub(crate) fn read_u8(buf: &mut impl Buf) -> Result<u8, ProtocolError> {
    Ok(u8::from_be_bytes(take::<1>(buf)?))
}

pub(crate) fn read_u16(buf: &mut impl Buf) -> Result<u16, ProtocolError> {
    Ok(u16::from_be_bytes(take::<2>(buf)?))
}

pub(crate) fn read_u64(buf: &mut impl Buf) -> Result<u64, ProtocolError> {
    Ok(u64::from_be_bytes(take::<8>(buf)?))
}
