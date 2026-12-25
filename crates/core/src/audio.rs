//! Low-latency Windows WASAPI PCM player (48 kHz, 16-bit stereo) for Wi-Fi Android audio casting.
use std::ptr::copy_nonoverlapping;
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
pub const BITS_PER_SAMPLE: u16 = 16;

pub struct AudioPlayer {
    tx: Option<SyncSender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioPlayer {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(32);
        let thread = std::thread::Builder::new()
            .name(String::from("levroid-wasapi"))
            .spawn(move || {
                let _ = run_wasapi(rx);
            })
            .ok();
        Self { tx: Some(tx), thread }
    }

    pub fn push_pcm(&self, pcm_bytes: Vec<u8>) {
        if let Some(tx) = &self.tx {
            if let Err(TrySendError::Full(_)) = tx.try_send(pcm_bytes) {
                // Drop oldest/overflow packet cleanly instead of adding latency
            }
        }
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run_wasapi(rx: mpsc::Receiver<Vec<u8>>) -> Result<(), String> {
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = run_wasapi_inner(rx);
        if com_ok {
            CoUninitialize();
        }
        res
    }
}

unsafe fn run_wasapi_inner(rx: mpsc::Receiver<Vec<u8>>) -> Result<(), String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|e| e.to_string())?;

        let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);
        let fmt = WAVEFORMATEX {
            wFormatTag: 1, // WAVE_FORMAT_PCM
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * u32::from(block_align),
            nBlockAlign: block_align,
            wBitsPerSample: BITS_PER_SAMPLE,
            cbSize: 0,
        };

        // 80ms shared-mode buffer with automatic Windows resampling
        let buffer_duration: i64 = 800_000; // 80 ms in 100-ns units
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, buffer_duration, 0, &fmt, None)
            .map_err(|e| e.to_string())?;

        let buffer_frames = client.GetBufferSize().map_err(|e| e.to_string())?;
        let render: IAudioRenderClient = client.GetService().map_err(|e| e.to_string())?;
        client.Start().map_err(|e| e.to_string())?;

        let frame_bytes = usize::from(block_align);
        let mut pending: Vec<u8> = Vec::new();

        while let Ok(chunk) = rx.recv() {
            pending.extend_from_slice(&chunk);
            // Keep max queue <= ~120ms to guarantee crisp lip-sync
            let max_bytes = (SAMPLE_RATE as usize * frame_bytes * 120) / 1000;
            if pending.len() > max_bytes {
                let drop_n = ((pending.len() - max_bytes) / frame_bytes) * frame_bytes;
                pending.drain(..drop_n);
            }

            while pending.len() >= frame_bytes {
                let padding = client.GetCurrentPadding().unwrap_or(buffer_frames);
                let avail = buffer_frames.saturating_sub(padding) as usize;
                if avail == 0 {
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
                let want_frames = (pending.len() / frame_bytes).min(avail);
                if want_frames == 0 {
                    break;
                }
                if let Ok(dst) = render.GetBuffer(want_frames as u32) {
                    let bytes = want_frames * frame_bytes;
                    copy_nonoverlapping(pending.as_ptr(), dst, bytes);
                    let _ = render.ReleaseBuffer(want_frames as u32, 0);
                    pending.drain(..bytes);
                } else {
                    break;
                }
            }
        }
        let _ = client.Stop();
        Ok(())
    }
}
