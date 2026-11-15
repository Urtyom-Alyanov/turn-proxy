use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use bytes::{Buf, BufMut, BytesMut};

use crate::proto::{
    error::ProtocolError,
    traits::{ProtocolDecode, ProtocolEncode, read_u8, read_u16, take},
};

/// Represents a destination/source address, e.g. `0.0.0.0:0`, `[::]:0` or
/// `example.com:0`.
///
/// ```shell
/// +---------------+---------------------------------------+-----------+
/// | Address Type  |               Address                 |   Port    |
/// |   (1 byte)    |   (4 byte or 16 byte or 1 + L bytes)  | (2 bytes) |
/// +---------------+---------------------------------------+-----------+
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetAddress {
    Ip(SocketAddr),
    Domain(String, u16),
}

impl ProtocolEncode for TargetAddress {
    fn encode(&self, buf: &mut BytesMut) -> Result<(), ProtocolError> {
        match self {
            Self::Ip(SocketAddr::V4(addr)) => {
                buf.put_u8(0x01);
                buf.put_slice(&addr.ip().octets());
                buf.put_u16(addr.port());
            }
            Self::Ip(SocketAddr::V6(addr)) => {
                buf.put_u8(0x02);
                buf.put_slice(&addr.ip().octets());
                buf.put_u16(addr.port());
            }
            Self::Domain(domain, port) => {
                let bytes = domain.as_bytes();

                if bytes.is_empty() {
                    return Err(ProtocolError::InvalidDomain);
                }

                if bytes.len() > u8::MAX as usize {
                    return Err(ProtocolError::DomainTooLong(bytes.len()));
                }

                buf.put_u8(0x03);
                buf.put_u8(bytes.len() as u8);
                buf.put_slice(bytes);
                buf.put_u16(*port);
            }
        }

        Ok(())
    }
}

impl ProtocolDecode for TargetAddress {
    fn decode(buf: &mut impl Buf) -> Result<Self, ProtocolError> {
        match read_u8(buf)? {
            0x01 => {
                let octets = take::<4>(buf)?;
                let port = read_u16(buf)?;
                Ok(Self::Ip(SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::from_octets(octets)),
                    port,
                )))
            }
            0x02 => {
                let octets = take::<16>(buf)?;
                let port = read_u16(buf)?;
                Ok(Self::Ip(SocketAddr::new(
                    IpAddr::V6(Ipv6Addr::from_octets(octets)),
                    port,
                )))
            }
            0x03 => {
                let len = read_u8(buf)? as usize;

                if len == 0 {
                    return Err(ProtocolError::InvalidDomain);
                }

                if buf.remaining() < len + 2 {
                    return Err(ProtocolError::UnexpectedEof(len + 2 - buf.remaining()));
                }

                let mut domain_bytes = vec![0u8; len];
                buf.copy_to_slice(&mut domain_bytes);
                let port = read_u16(buf)?;

                let domain =
                    String::from_utf8(domain_bytes).map_err(|_| ProtocolError::InvalidDomain)?;

                Ok(Self::Domain(domain, port))
            }
            other => Err(ProtocolError::InvalidAddressType(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(addr: TargetAddress) {
        let mut buf = BytesMut::new();
        addr.encode(&mut buf).unwrap();

        let mut src = buf.freeze();
        let decoded = TargetAddress::decode(&mut src).unwrap();

        assert_eq!(decoded, addr);
        assert!(!src.has_remaining());
    }

    #[test]
    fn ipv4_roundtrip() {
        roundtrip(TargetAddress::Ip("127.0.0.1:8080".parse().unwrap()));
    }

    #[test]
    fn ipv6_roundtrip() {
        roundtrip(TargetAddress::Ip("[::1]:443".parse().unwrap()));
    }

    #[test]
    fn domain_roundtrip() {
        roundtrip(TargetAddress::Domain("example.com".to_string(), 443));
    }

    #[test]
    fn empty_domain_is_rejected() {
        let addr = TargetAddress::Domain(String::new(), 80);
        let mut buf = BytesMut::new();
        assert_eq!(addr.encode(&mut buf), Err(ProtocolError::InvalidDomain));
    }

    #[test]
    fn too_long_domain_is_rejected() {
        let addr = TargetAddress::Domain("a".repeat(256), 80);
        let mut buf = BytesMut::new();
        assert_eq!(
            addr.encode(&mut buf),
            Err(ProtocolError::DomainTooLong(256))
        );
    }

    #[test]
    fn invalid_address_type() {
        let mut src = &[0xFFu8, 0, 0][..];
        assert_eq!(
            TargetAddress::decode(&mut src),
            Err(ProtocolError::InvalidAddressType(0xFF))
        );
    }
}
