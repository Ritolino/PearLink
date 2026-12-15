use std::net::{IpAddr, SocketAddr};
use tokio::net::UdpSocket;

const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;

/// Builds an RFC 5389 Binding Success Response (`0x0101`) with `XOR-MAPPED-ADDRESS` (`0x0020`).
pub fn build_binding_response(req: &[u8], peer: SocketAddr) -> Option<Vec<u8>> {
    if req.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([req[0], req[1]]);
    let magic = &req[4..8];
    if msg_type != 0x0001 || magic != STUN_MAGIC_COOKIE.to_be_bytes() {
        return None;
    }
    let tx_id = &req[8..20];

    let attr = match peer.ip() {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let xport = peer.port() ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
            let mut out = Vec::with_capacity(12);
            out.extend_from_slice(&0x0020u16.to_be_bytes());
            out.extend_from_slice(&8u16.to_be_bytes());
            out.push(0x00);
            out.push(0x01); // IPv4
            out.extend_from_slice(&xport.to_be_bytes());
            out.push(octets[0] ^ magic[0]);
            out.push(octets[1] ^ magic[1]);
            out.push(octets[2] ^ magic[2]);
            out.push(octets[3] ^ magic[3]);
            out
        }
        IpAddr::V6(v6) => {
            let octets = v6.octets();
            let xport = peer.port() ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
            let mut mask = [0u8; 16];
            mask[0..4].copy_from_slice(magic);
            mask[4..16].copy_from_slice(tx_id);
            let mut out = Vec::with_capacity(24);
            out.extend_from_slice(&0x0020u16.to_be_bytes());
            out.extend_from_slice(&20u16.to_be_bytes());
            out.push(0x00);
            out.push(0x02); // IPv6
            out.extend_from_slice(&xport.to_be_bytes());
            for i in 0..16 {
                out.push(octets[i] ^ mask[i]);
            }
            out
        }
    };

    let mut resp = Vec::with_capacity(20 + attr.len());
    resp.extend_from_slice(&0x0101u16.to_be_bytes());
    resp.extend_from_slice(&(attr.len() as u16).to_be_bytes());
    resp.extend_from_slice(magic);
    resp.extend_from_slice(tx_id);
    resp.extend_from_slice(&attr);
    Some(resp)
}

pub async fn run_stun_responder(port: u16) -> std::io::Result<()> {
    let sock = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], port))).await?;
    let mut buf = [0u8; 512];
    loop {
        if let Ok((n, peer)) = sock.recv_from(&mut buf).await {
            if let Some(resp) = build_binding_response(&buf[..n], peer) {
                let _ = sock.send_to(&resp, peer).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn stun_binding_response_is_valid() {
        let mut req = [0u8; 20];
        req[0..2].copy_from_slice(&0x0001u16.to_be_bytes());
        req[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        req[8..20].copy_from_slice(b"PearLinkSTUN");

        let peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 42)), 54321);
        let resp = build_binding_response(&req, peer).unwrap();
        assert_eq!(&resp[0..2], &0x0101u16.to_be_bytes());
        assert_eq!(&resp[8..20], b"PearLinkSTUN");
        assert_eq!(resp.len(), 32);
        let port = u16::from_be_bytes([resp[26], resp[27]]) ^ 0x2112;
        assert_eq!(port, 54321);
        let ip = [
            resp[28] ^ resp[4],
            resp[29] ^ resp[5],
            resp[30] ^ resp[6],
            resp[31] ^ resp[7],
        ];
        assert_eq!(ip, [203, 0, 113, 42]);
    }
}
