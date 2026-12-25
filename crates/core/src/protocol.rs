//! Levroid Wire Protocol v1 — Low-latency TCP framing for 1080p @ 60 FPS Android H.264 + PCM streaming.
use std::io::{self, Read, Write};

pub const MAGIC_HELLO: [u8; 4] = *b"LVRD";
pub const MAGIC_ACK: [u8; 4] = *b"LVOK";
pub const PROTOCOL_VERSION: u8 = 1;
pub const MAX_PAYLOAD_LEN: usize = 8 * 1024 * 1024; // 8 MiB safety cap per frame

pub const KIND_VIDEO_H264: u8 = 1;
pub const KIND_AUDIO_PCM: u8 = 2;
pub const KIND_HEARTBEAT: u8 = 3;
pub const KIND_ORIENTATION: u8 = 4;

pub const FLAG_CONFIG: u8 = 0x01;
pub const FLAG_KEYFRAME: u8 = 0x02;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientHello {
    pub width: u16,
    pub height: u16,
    pub fps: u8,
    pub audio_enabled: bool,
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub kind: u8,
    pub flags: u8,
    pub pts_us: u64,
    pub payload: Vec<u8>,
}

pub fn write_hello(w: &mut impl Write, hello: &ClientHello) -> io::Result<()> {
    let name_bytes = hello.device_name.as_bytes();
    let name_len = name_bytes.len().min(200);
    let mut hdr = [0u8; 12];
    hdr[0..4].copy_from_slice(&MAGIC_HELLO);
    hdr[4] = PROTOCOL_VERSION;
    hdr[5..7].copy_from_slice(&hello.width.to_be_bytes());
    hdr[7..9].copy_from_slice(&hello.height.to_be_bytes());
    hdr[9] = hello.fps;
    hdr[10] = u8::from(hello.audio_enabled);
    hdr[11] = name_len as u8;
    w.write_all(&hdr)?;
    w.write_all(&name_bytes[..name_len])?;
    w.flush()
}

pub fn read_hello(r: &mut impl Read) -> io::Result<ClientHello> {
    let mut hdr = [0u8; 12];
    r.read_exact(&mut hdr)?;
    if hdr[0..4] != MAGIC_HELLO {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid Levroid handshake magic"));
    }
    if hdr[4] != PROTOCOL_VERSION {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported Levroid protocol version"));
    }
    let width = u16::from_be_bytes([hdr[5], hdr[6]]).max(16);
    let height = u16::from_be_bytes([hdr[7], hdr[8]]).max(16);
    let fps = hdr[9].clamp(15, 120);
    let audio_enabled = hdr[10] != 0;
    let name_len = hdr[11] as usize;
    let mut name_buf = vec![0u8; name_len];
    if name_len > 0 {
        r.read_exact(&mut name_buf)?;
    }
    let raw_name = String::from_utf8_lossy(&name_buf).trim().to_owned();
    let device_name = if raw_name.is_empty() { String::from("Android Device") } else { raw_name };
    Ok(ClientHello { width, height, fps, audio_enabled, device_name })
}

pub fn write_ack(w: &mut impl Write) -> io::Result<()> {
    let ack = [MAGIC_ACK[0], MAGIC_ACK[1], MAGIC_ACK[2], MAGIC_ACK[3], PROTOCOL_VERSION, 0];
    w.write_all(&ack)?;
    w.flush()
}

pub fn read_ack(r: &mut impl Read) -> io::Result<()> {
    let mut ack = [0u8; 6];
    r.read_exact(&mut ack)?;
    if ack[0..4] != MAGIC_ACK || ack[4] != PROTOCOL_VERSION || ack[5] != 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid Levroid server ACK"));
    }
    Ok(())
}

pub fn write_packet(w: &mut impl Write, pkt: &Packet) -> io::Result<()> {
    if pkt.payload.len() > MAX_PAYLOAD_LEN {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "packet exceeds max payload size"));
    }
    let mut hdr = [0u8; 14];
    hdr[0] = pkt.kind;
    hdr[1] = pkt.flags;
    hdr[2..10].copy_from_slice(&pkt.pts_us.to_be_bytes());
    hdr[10..14].copy_from_slice(&(pkt.payload.len() as u32).to_be_bytes());
    w.write_all(&hdr)?;
    if !pkt.payload.is_empty() {
        w.write_all(&pkt.payload)?;
    }
    Ok(())
}

pub fn read_packet(r: &mut impl Read) -> io::Result<Packet> {
    let mut hdr = [0u8; 14];
    r.read_exact(&mut hdr)?;
    let kind = hdr[0];
    let flags = hdr[1];
    let pts_us = u64::from_be_bytes(hdr[2..10].try_into().unwrap());
    let len = u32::from_be_bytes(hdr[10..14].try_into().unwrap()) as usize;
    if len > MAX_PAYLOAD_LEN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "oversized packet payload"));
    }
    let mut payload = vec![0u8; len];
    if len > 0 {
        r.read_exact(&mut payload)?;
    }
    Ok(Packet { kind, flags, pts_us, payload })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn handshake_and_packets_roundtrip() {
        let hello = ClientHello {
            width: 1920,
            height: 1080,
            fps: 60,
            audio_enabled: true,
            device_name: String::from("Galaxy S24"),
        };
        let mut buf = Vec::new();
        write_hello(&mut buf, &hello).unwrap();
        write_ack(&mut buf).unwrap();
        let pkt = Packet {
            kind: KIND_VIDEO_H264,
            flags: FLAG_KEYFRAME,
            pts_us: 16_666,
            payload: vec![0, 0, 0, 1, 0x65, 0x88, 0x84],
        };
        write_packet(&mut buf, &pkt).unwrap();

        let mut cur = Cursor::new(buf);
        assert_eq!(read_hello(&mut cur).unwrap(), hello);
        read_ack(&mut cur).unwrap();
        assert_eq!(read_packet(&mut cur).unwrap(), pkt);
    }

    #[test]
    fn rejects_invalid_magic_and_oversized_packet() {
        let mut bad = Cursor::new(b"NOPE\x01\x07\x80\x04\x38\x3c\x01\x00".to_vec());
        assert!(read_hello(&mut bad).is_err());

        let mut huge = [0u8; 14];
        huge[0] = KIND_VIDEO_H264;
        huge[10..14].copy_from_slice(&((MAX_PAYLOAD_LEN as u32) + 1).to_be_bytes());
        assert!(read_packet(&mut Cursor::new(huge.to_vec())).is_err());
    }
}
