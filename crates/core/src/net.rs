//! Local LAN IP detection and lightweight UDP Wi-Fi discovery beacon for Android companion app.
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_CAST_PORT: u16 = 27183;
pub const DISCOVERY_UDP_PORT: u16 = 27184;
pub const DISCOVER_PROBE: &[u8] = b"LEVROID_DISCOVER";

/// Finds the active local LAN IPv4 address without sending any external packets.
pub fn local_lan_ip() -> String {
    for target in ["1.1.1.1:80", "192.168.1.1:80", "10.0.0.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect(target).is_ok()
            && let Ok(SocketAddr::V4(v4)) = sock.local_addr()
            && !v4.ip().is_loopback()
            && *v4.ip() != Ipv4Addr::UNSPECIFIED
        {
            return v4.ip().to_string();
        }
    }
    String::from("127.0.0.1")
}

pub fn format_beacon_reply(pc_name: &str, ip: &str, tcp_port: u16) -> String {
    let clean = pc_name.replace('|', " ").trim().to_owned();
    let label = if clean.is_empty() { String::from("Levroid PC") } else { clean };
    format!("LEVROID_HOST|{label}|{ip}|{tcp_port}|1080p|60")
}

pub struct DiscoveryBeacon {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DiscoveryBeacon {
    pub fn start(pc_name: String, ip: String, tcp_port: u16) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let payload = format_beacon_reply(&pc_name, &ip, tcp_port).into_bytes();

        let thread = std::thread::Builder::new()
            .name(String::from("levroid-discovery"))
            .spawn(move || {
                let Ok(sock) = UdpSocket::bind(("0.0.0.0", DISCOVERY_UDP_PORT)) else {
                    return;
                };
                let _ = sock.set_broadcast(true);
                let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
                let mut buf = [0u8; 256];
                let mut last_announce = Instant::now() - Duration::from_secs(10);

                while !stop_flag.load(Ordering::Acquire) {
                    if last_announce.elapsed() >= Duration::from_secs(2) {
                        let _ = sock.send_to(&payload, ("255.255.255.255", DISCOVERY_UDP_PORT));
                        last_announce = Instant::now();
                    }
                    if let Ok((n, from)) = sock.recv_from(&mut buf)
                        && buf[..n].starts_with(DISCOVER_PROBE)
                    {
                        let _ = sock.send_to(&payload, from);
                    }
                }
            })
            .ok();

        Self { stop, thread }
    }
}

impl Drop for DiscoveryBeacon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_reply_escapes_delimiters() {
        let msg = format_beacon_reply("My|PC", "192.168.1.40", 27183);
        assert_eq!(msg, "LEVROID_HOST|My PC|192.168.1.40|27183|1080p|60");
    }
}
