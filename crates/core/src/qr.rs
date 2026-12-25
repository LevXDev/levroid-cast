//! Scannable QR Code matrix generator for instant Android Wi-Fi pairing.
use qrcode::{Color, EcLevel, QrCode};

#[derive(Debug, Clone)]
pub struct QrMatrix {
    pub size: usize,
    pub dark: Vec<bool>,
}

impl QrMatrix {
    pub fn generate(payload: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M).ok()?;
        let size = code.width();
        let mut dark = Vec::with_capacity(size * size);
        for y in 0..size {
            for x in 0..size {
                dark.push(code[(x, y)] == Color::Dark);
            }
        }
        Some(Self { size, dark })
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark[y * self.size + x]
    }
}

pub fn pairing_uri(ip: &str, port: u16, pc_name: &str) -> String {
    let clean: String = pc_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' '))
        .take(28)
        .collect();
    let encoded = clean.trim().replace(' ', "%20");
    let host_label = if encoded.is_empty() { String::from("LevroidPC") } else { encoded };
    format!("levroid://{ip}:{port}?name={host_label}&res=1080p&fps=60")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_square_qr_matrix() {
        let uri = pairing_uri("192.168.1.38", 27183, "Gaming PC");
        assert_eq!(uri, "levroid://192.168.1.38:27183?name=Gaming%20PC&res=1080p&fps=60");
        let qr = QrMatrix::generate(&uri).expect("QR generation should succeed");
        assert!(qr.size >= 21);
        assert_eq!(qr.dark.len(), qr.size * qr.size);
        assert!(qr.is_dark(0, 0)); // Top-left finder corner is always dark
    }
}
