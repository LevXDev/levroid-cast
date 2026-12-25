//! Native Wi-Fi Cast TCP server for the Levroid Cast Android Companion App.
use crate::audio::AudioPlayer;
use crate::net::{DEFAULT_CAST_PORT, DiscoveryBeacon, local_lan_ip};
use crate::protocol::{KIND_AUDIO_PCM, KIND_HEARTBEAT, KIND_ORIENTATION, KIND_VIDEO_H264, read_hello, read_packet, write_ack};
use crate::video::{H264Decoder, MirrorWindow};
use std::io::BufReader;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum ReceiverEvent {
    Listening { ip: String, port: u16 },
    Connected { device_name: String, width: u16, height: u16, fps: u8 },
    Stats { width: u32, height: u32, fps: u32 },
    Disconnected,
    Error(String),
}

pub struct WifiReceiver {
    stop: Arc<AtomicBool>,
    _beacon: Option<DiscoveryBeacon>,
    thread: Option<JoinHandle<()>>,
}

impl WifiReceiver {
    pub fn start<F>(pc_name: String, on_event: F) -> Self
    where
        F: Fn(ReceiverEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        let ip = local_lan_ip();
        let mut bound = None;
        for port in [DEFAULT_CAST_PORT, DEFAULT_CAST_PORT + 2, 0] {
            if let Ok(listener) = TcpListener::bind(("0.0.0.0", port)) {
                bound = Some(listener);
                break;
            }
        }
        let Some(listener) = bound else {
            on_event(ReceiverEvent::Error(String::from("Could not bind Wi-Fi receiver port")));
            return Self { stop, _beacon: None, thread: None };
        };

        let port = listener.local_addr().map(|a| a.port()).unwrap_or(DEFAULT_CAST_PORT);
        let _ = listener.set_nonblocking(true);
        let beacon = DiscoveryBeacon::start(pc_name, ip.clone(), port);
        on_event(ReceiverEvent::Listening { ip, port });

        let thread = std::thread::Builder::new()
            .name(String::from("levroid-wifi-rx"))
            .spawn(move || {
                while !stop_flag.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            serve_client(stream, &stop_flag, &on_event);
                            on_event(ReceiverEvent::Disconnected);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(60));
                        }
                        Err(_) => {
                            std::thread::sleep(Duration::from_millis(150));
                        }
                    }
                }
            })
            .ok();

        Self { stop, _beacon: Some(beacon), thread }
    }
}

impl Drop for WifiReceiver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn serve_client<F: Fn(ReceiverEvent)>(mut stream: TcpStream, stop: &AtomicBool, on_event: &F) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(6)));

    let Ok(hello) = read_hello(&mut stream) else {
        return;
    };
    if write_ack(&mut stream).is_err() {
        return;
    }

    on_event(ReceiverEvent::Connected {
        device_name: hello.device_name.clone(),
        width: hello.width,
        height: hello.height,
        fps: hello.fps,
    });

    let mut decoder = match H264Decoder::new(u32::from(hello.width), u32::from(hello.height)) {
        Ok(d) => d,
        Err(e) => {
            on_event(ReceiverEvent::Error(e));
            return;
        }
    };

    let window = MirrorWindow::open(
        format!("Levroid Cast — {}", hello.device_name),
        u32::from(hello.width),
        u32::from(hello.height),
    );
    let audio = if hello.audio_enabled { Some(AudioPlayer::start()) } else { None };
    let mut reader = BufReader::with_capacity(256 * 1024, stream);

    let mut frame_count = 0u32;
    let mut stat_tick = Instant::now();
    let mut last_w = u32::from(hello.width);
    let mut last_h = u32::from(hello.height);

    while !stop.load(Ordering::Acquire) && !window.is_closed() {
        let pkt = match read_packet(&mut reader) {
            Ok(p) => p,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => continue,
            Err(_) => break,
        };
        match pkt.kind {
            KIND_VIDEO_H264 => {
                if let Ok(frames) = decoder.decode(&pkt.payload, pkt.pts_us) {
                    for f in frames {
                        last_w = f.width;
                        last_h = f.height;
                        frame_count += 1;
                        window.present(f);
                    }
                }
                if stat_tick.elapsed() >= Duration::from_secs(1) {
                    on_event(ReceiverEvent::Stats { width: last_w, height: last_h, fps: frame_count });
                    frame_count = 0;
                    stat_tick = Instant::now();
                }
            }
            KIND_AUDIO_PCM => {
                if let Some(player) = &audio {
                    player.push_pcm(pkt.payload);
                }
            }
            KIND_ORIENTATION if pkt.payload.len() >= 4 => {
                last_w = u32::from(u16::from_be_bytes([pkt.payload[0], pkt.payload[1]]));
                last_h = u32::from(u16::from_be_bytes([pkt.payload[2], pkt.payload[3]]));
            }
            KIND_HEARTBEAT => {}
            _ => {}
        }
    }
}
