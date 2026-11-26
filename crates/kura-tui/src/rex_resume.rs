//! Reports kura's resume command to the terminal with the Program Resume Protocol (OSC 7577),
//! allowing terminals such as Rex to reattach the TUI after a restart or crash.
//! Spec: https://www.superlogical.com/rex/docs/build/program-resume

use kura_core::Language;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const TOKEN_ENV: &str = "OSC7577_TOKEN";

/// Generates authenticated OSC 7577 register and clear sequences for the current TUI process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RexResume {
    token: String,
    pid: u32,
    argv: Vec<String>,
}

impl RexResume {
    /// Reads `OSC7577_TOKEN` from the environment and initializes resume reporting.
    /// Returns `None` in demo mode, when `OSC7577_TOKEN` is unset or empty, or when `argv` is empty.
    pub fn from_env(is_demo: bool, argv: Vec<String>) -> Option<Self> {
        let token = std::env::var(TOKEN_ENV).ok();
        Self::from_parts(is_demo, token.as_deref(), std::process::id(), argv)
    }

    pub(crate) fn from_parts(
        is_demo: bool,
        token: Option<&str>,
        pid: u32,
        argv: Vec<String>,
    ) -> Option<Self> {
        if is_demo || argv.is_empty() {
            return None;
        }
        let token = token.filter(|t| !t.is_empty())?;
        Some(Self {
            token: token.to_string(),
            pid,
            argv,
        })
    }

    /// Returns the OSC 7577 register sequence using the current Unix timestamp.
    pub fn register(&self) -> String {
        self.register_at(now_unix_secs())
    }

    /// Returns the OSC 7577 clear sequence using the current Unix timestamp.
    pub fn clear(&self) -> String {
        self.clear_at(now_unix_secs())
    }

    pub(crate) fn register_at(&self, unix_secs: u64) -> String {
        let encoded_argv = self
            .argv
            .iter()
            .map(|arg| base64_encode(arg.as_bytes()))
            .collect::<Vec<_>>()
            .join(",");
        let body = format!("pid={}:time={unix_secs}:argv={encoded_argv}", self.pid);
        self.signed_osc(&body)
    }

    pub(crate) fn clear_at(&self, unix_secs: u64) -> String {
        let body = format!("pid={}:time={unix_secs}:clear=1", self.pid);
        self.signed_osc(&body)
    }

    fn signed_osc(&self, body: &str) -> String {
        let mac = compute_mac(body, &self.token);
        format!("\x1b]7577;{body}:mac={mac}\x1b\\")
    }
}

/// Builds the `argv` vector for reattaching the current `kura` TUI binary with the active flags.
pub fn build_current_argv(config_path: Option<&Path>, lang: Option<Language>) -> Vec<String> {
    let program = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| std::env::args().next())
        .unwrap_or_else(|| "kura".to_string());
    build_argv(&program, config_path, lang)
}

pub(crate) fn build_argv(
    program: &str,
    config_path: Option<&Path>,
    lang: Option<Language>,
) -> Vec<String> {
    let mut argv = vec![program.to_string()];
    if let Some(path) = config_path {
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        argv.push("--config".to_string());
        argv.push(resolved.to_string_lossy().into_owned());
    }
    if let Some(lang) = lang {
        argv.push("--lang".to_string());
        argv.push(lang.code().to_string());
    }
    argv
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn compute_mac(body: &str, token: &str) -> String {
    let mut payload = Vec::with_capacity(body.len() + 1 + token.len());
    payload.extend_from_slice(body.as_bytes());
    payload.push(b':');
    payload.extend_from_slice(token.as_bytes());
    sha256_hex(&payload)
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[((n >> (18 - 6 * i)) & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// FIPS 180-4 SHA-256 returning a 64-character lowercase hexadecimal digest.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{word:08x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn sha256_matches_nist_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn base64_encodes_arguments() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"kura"), "a3VyYQ==");
        assert_eq!(base64_encode(b"--config"), "LS1jb25maWc=");
        assert_eq!(
            base64_encode(b"/tmp/my config/kura.toml"),
            "L3RtcC9teSBjb25maWcva3VyYS50b21s"
        );
    }

    #[test]
    fn disabled_in_demo_mode_or_without_token() {
        let argv = vec!["/usr/local/bin/kura".to_string()];
        assert!(RexResume::from_parts(true, Some("secret-token"), 1234, argv.clone()).is_none());
        assert!(RexResume::from_parts(false, None, 1234, argv.clone()).is_none());
        assert!(RexResume::from_parts(false, Some(""), 1234, argv.clone()).is_none());
        assert!(RexResume::from_parts(false, Some("secret-token"), 1234, vec![]).is_none());
        assert!(RexResume::from_parts(false, Some("secret-token"), 1234, argv).is_some());
    }

    #[test]
    fn register_sequence_matches_osc7577_spec_and_mac() {
        let token = "tok_test_123";
        let argv = vec![
            "/usr/local/bin/kura".to_string(),
            "--config".to_string(),
            "/home/user/.config/kura/config.toml".to_string(),
            "--lang".to_string(),
            "ja".to_string(),
        ];
        let resume = RexResume::from_parts(false, Some(token), 4242, argv.clone()).unwrap();
        let seq = resume.register_at(1_700_000_000);

        let expected_argv = argv
            .iter()
            .map(|a| base64_encode(a.as_bytes()))
            .collect::<Vec<_>>()
            .join(",");
        let expected_body = format!("pid=4242:time=1700000000:argv={expected_argv}");
        let expected_mac = sha256_hex(format!("{expected_body}:{token}").as_bytes());
        assert_eq!(expected_mac.len(), 64);
        assert_eq!(
            seq,
            format!("\x1b]7577;{expected_body}:mac={expected_mac}\x1b\\")
        );
    }

    #[test]
    fn clear_sequence_matches_osc7577_spec_and_mac() {
        let token = "tok_clear_456";
        let resume =
            RexResume::from_parts(false, Some(token), 9876, vec!["kura".to_string()]).unwrap();
        let seq = resume.clear_at(1_700_000_123);

        let expected_body = "pid=9876:time=1700000123:clear=1";
        let expected_mac = sha256_hex(format!("{expected_body}:{token}").as_bytes());
        assert_eq!(expected_mac.len(), 64);
        assert_eq!(
            seq,
            format!("\x1b]7577;{expected_body}:mac={expected_mac}\x1b\\")
        );
    }

    #[test]
    fn build_argv_includes_canonicalized_config_and_lang() {
        let temp_dir =
            std::env::temp_dir().join(format!("kura-osc7577-test-{}", std::process::id()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let cfg_file = temp_dir.join("config.toml");
        std::fs::write(&cfg_file, "").unwrap();

        let canonical = std::fs::canonicalize(&cfg_file).unwrap();
        let argv = build_argv("/bin/kura", Some(&cfg_file), Some(Language::Ja));
        assert_eq!(
            argv,
            vec![
                "/bin/kura".to_string(),
                "--config".to_string(),
                canonical.to_string_lossy().into_owned(),
                "--lang".to_string(),
                "ja".to_string(),
            ]
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn build_argv_falls_back_to_original_path_when_canonicalize_fails() {
        let nonexistent = PathBuf::from("relative/nonexistent/kura-config.toml");
        let argv = build_argv("/bin/kura", Some(&nonexistent), None);
        assert_eq!(
            argv,
            vec![
                "/bin/kura".to_string(),
                "--config".to_string(),
                "relative/nonexistent/kura-config.toml".to_string(),
            ]
        );

        let bare = build_argv("/bin/kura", None, Some(Language::En));
        assert_eq!(
            bare,
            vec![
                "/bin/kura".to_string(),
                "--lang".to_string(),
                "en".to_string()
            ]
        );
    }
}
