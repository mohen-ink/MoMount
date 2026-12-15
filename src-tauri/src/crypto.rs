use aes::cipher::{KeyIvInit, StreamCipher};
use anyhow::Context;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::Sha256;
#[cfg(target_os = "windows")]
use windows_sys::Win32::Foundation::LocalFree;
#[cfg(target_os = "windows")]
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

type Aes256Ctr = ctr::Ctr128BE<aes::Aes256>;
type HmacSha256 = Hmac<Sha256>;

/// Official Rclone password obscuring AES-256 key (`fs/config/obscure`).
const RCLONE_CRYPT_KEY: [u8; 32] = [
    0x9c, 0x93, 0x5b, 0x48, 0x73, 0x0a, 0x55, 0x4d, 0x6b, 0xfd, 0x7c, 0x63, 0xc8, 0x86, 0xa9, 0x2b,
    0xd3, 0x90, 0x19, 0x8e, 0xb8, 0x12, 0x8a, 0xfb, 0xf4, 0xde, 0x16, 0x2b, 0x8b, 0x95, 0xf6, 0x38,
];

#[cfg(target_os = "windows")]
/// Encrypts a UTF-8 string using Windows DPAPI (`CryptProtectData`) and encodes as standard base64.
pub fn dpapi_encrypt(plain: &str) -> anyhow::Result<String> {
    let bytes = plain.as_bytes();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).context("plaintext too large for DPAPI")?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    // SAFETY: `in_blob` points to valid immutable bytes for the duration of the synchronous Win32
    // call, and `out_blob` receives a Windows-allocated buffer released with `LocalFree` below.
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("CryptProtectData failed");
    }

    // SAFETY: `out_blob.pbData` is valid for `out_blob.cbData` bytes until `LocalFree`.
    let encoded = unsafe {
        let slice = if out_blob.cbData == 0 || out_blob.pbData.is_null() {
            &[][..]
        } else {
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize)
        };
        let encoded = STANDARD.encode(slice);
        if !out_blob.pbData.is_null() {
            LocalFree(out_blob.pbData.cast());
        }
        encoded
    };

    Ok(encoded)
}

#[cfg(target_os = "windows")]
/// Decrypts a base64-encoded Windows DPAPI payload using `CryptUnprotectData`.
pub fn dpapi_decrypt(cipher_b64: &str) -> anyhow::Result<String> {
    let cipher_bytes = STANDARD
        .decode(cipher_b64.trim())
        .context("invalid base64 in DPAPI payload")?;

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(cipher_bytes.len()).context("DPAPI ciphertext too large")?,
        pbData: cipher_bytes.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    // SAFETY: `in_blob` points to valid decoded bytes for the call duration, and `out_blob`
    // receives a Windows-allocated buffer released with `LocalFree` below.
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("CryptUnprotectData failed");
    }

    // SAFETY: `out_blob.pbData` is valid for `out_blob.cbData` bytes until `LocalFree`.
    let plain_bytes = unsafe {
        let vec = if out_blob.cbData == 0 || out_blob.pbData.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec()
        };
        if !out_blob.pbData.is_null() {
            LocalFree(out_blob.pbData.cast());
        }
        vec
    };

    String::from_utf8(plain_bytes).context("DPAPI decrypted bytes are not valid UTF-8")
}

#[cfg(target_os = "macos")]
mod local_key {
    use super::{Engine, STANDARD};
    use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
    use anyhow::Context;

    use std::fs::{self, OpenOptions, Permissions};
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    fn read_master_key(path: &Path) -> std::io::Result<[u8; 32]> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let meta = file.metadata()?;
        if meta.permissions().mode() & 0o7777 != 0o600 {
            file.set_permissions(Permissions::from_mode(0o600))?;
        }
        if meta.len() != 32 {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                "invalid master key length",
            ));
        }
        let mut key = [0; 32];
        file.read_exact(&mut key)?;
        Ok(key)
    }

    fn load_or_create_master_key(path: &Path) -> anyhow::Result<[u8; 32]> {
        match read_master_key(path) {
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            result => return Ok(result?),
        }

        fs::create_dir_all(path.parent().context("missing master key directory")?)?;
        let temp = path.with_file_name(format!(".master.{}.tmp", uuid::Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let key = rand::random::<[u8; 32]>();
        // Publish only a complete key, without overwriting a concurrent creator.
        let result = file
            .write_all(&key)
            .and_then(|_| file.sync_all())
            .and_then(|_| fs::hard_link(&temp, path));
        fs::remove_file(&temp)?;
        match result {
            Ok(()) => Ok(key),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(read_master_key(path)?),
            Err(err) => Err(err.into()),
        }
    }

    #[cfg(not(test))]
    fn master_key() -> anyhow::Result<&'static [u8; 32]> {
        use std::sync::{Mutex, OnceLock};

        static KEY: OnceLock<[u8; 32]> = OnceLock::new();
        static INIT: Mutex<()> = Mutex::new(());

        if let Some(key) = KEY.get() {
            return Ok(key);
        }
        let _guard = INIT.lock().unwrap();
        if let Some(key) = KEY.get() {
            return Ok(key);
        }
        let key = load_or_create_master_key(&crate::config::app_data_dir().join(".master.key"))?;
        Ok(KEY.get_or_init(|| key))
    }

    #[cfg(test)]
    fn master_key() -> anyhow::Result<&'static [u8; 32]> {
        Ok(&[42; 32])
    }

    fn encrypt_with_key(key: &[u8; 32], plain: &str) -> anyhow::Result<String> {
        let nonce = rand::random::<[u8; 12]>();
        let cipher = Aes256Gcm::new(key.into())
            .encrypt(Nonce::from_slice(&nonce), plain.as_bytes())
            .map_err(|_| anyhow::anyhow!("AES-GCM encryption failed"))?;
        let mut payload = nonce.to_vec();
        payload.extend_from_slice(&cipher);
        Ok(format!("kc1:{}", STANDARD.encode(payload)))
    }

    fn decrypt_with_key(key: &[u8; 32], cipher: &str) -> anyhow::Result<String> {
        let encoded = cipher
            .strip_prefix("kc1:")
            .context("unknown ciphertext format")?;
        let payload = STANDARD.decode(encoded)?;
        anyhow::ensure!(payload.len() >= 12 + 16, "truncated AES-GCM payload");
        let (nonce, ciphertext) = payload.split_at(12);
        let plain = Aes256Gcm::new(key.into())
            .decrypt(Nonce::from_slice(nonce), ciphertext)
            .map_err(|_| anyhow::anyhow!("AES-GCM authentication failed"))?;
        Ok(String::from_utf8(plain)?)
    }

    pub fn dpapi_encrypt(plain: &str) -> anyhow::Result<String> {
        encrypt_with_key(master_key()?, plain)
    }

    pub fn dpapi_decrypt(cipher: &str) -> anyhow::Result<String> {
        decrypt_with_key(master_key()?, cipher)
    }

    #[test]
    fn master_key_permissions_reuse_and_invalid_length() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = dir.join(".master.key");
        let key = load_or_create_master_key(&path)?;
        let meta = fs::metadata(&path)?;
        assert_eq!(meta.permissions().mode() & 0o7777, 0o600);
        assert_eq!(meta.len(), 32);
        fs::set_permissions(&path, Permissions::from_mode(0o644))?;
        assert_eq!(load_or_create_master_key(&path)?, key);
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o7777, 0o600);
        for len in [31, 33] {
            fs::write(&path, vec![0; len])?;
            assert!(load_or_create_master_key(&path).is_err());
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn aes_gcm_roundtrip_and_tamper_detection() {
        let key = [7; 32];
        for plain in ["", "password", "密码🔐"] {
            let cipher = encrypt_with_key(&key, plain).unwrap();
            assert_ne!(cipher, encrypt_with_key(&key, plain).unwrap());
            assert_eq!(decrypt_with_key(&key, &cipher).unwrap(), plain);
            assert!(decrypt_with_key(&[8; 32], &cipher).is_err());
            let payload = STANDARD
                .decode(cipher.strip_prefix("kc1:").unwrap())
                .unwrap();
            assert_eq!(payload.len(), 12 + plain.len() + 16);
            for i in [0, 12, payload.len() - 1] {
                let mut changed = payload.clone();
                changed[i] ^= 1;
                let altered = format!("kc1:{}", STANDARD.encode(changed));
                assert!(decrypt_with_key(&key, &altered).is_err());
            }
        }
        for invalid in ["kc2:AAAA", "kc1:!", "kc1:AAAA"] {
            assert!(decrypt_with_key(&key, invalid).is_err());
        }
    }
}

#[cfg(target_os = "macos")]
pub use local_key::{dpapi_decrypt, dpapi_encrypt};

/// Obscures a password using Rclone's standard AES-256-CTR algorithm and URL-safe base64 without padding.
pub fn rclone_obscure(plain: &str) -> anyhow::Result<String> {
    let mut iv = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut iv);

    let plain_bytes = plain.as_bytes();
    let mut out = Vec::with_capacity(16 + plain_bytes.len());
    out.extend_from_slice(&iv);
    out.extend_from_slice(plain_bytes);

    let mut cipher = Aes256Ctr::new(&RCLONE_CRYPT_KEY.into(), &iv.into());
    cipher.apply_keystream(&mut out[16..]);

    Ok(URL_SAFE_NO_PAD.encode(&out))
}

/// Reveals an Rclone-obscured password back to plaintext UTF-8.
pub fn rclone_reveal(obscured: &str) -> anyhow::Result<String> {
    let buf = URL_SAFE_NO_PAD
        .decode(obscured.trim())
        .context("invalid URL-safe base64 in rclone obscured value")?;
    anyhow::ensure!(buf.len() >= 16, "rclone obscured value missing 16-byte IV");

    let (iv_slice, ct) = buf.split_at(16);
    let iv: [u8; 16] = iv_slice.try_into().expect("16-byte IV slice");

    let mut plain = ct.to_vec();
    let mut cipher = Aes256Ctr::new(&RCLONE_CRYPT_KEY.into(), &iv.into());
    cipher.apply_keystream(&mut plain);

    String::from_utf8(plain).context("revealed password is not valid UTF-8")
}

/// Computes lowercase hex HMAC-SHA256 over `"{nonce}:{share_id}"` keyed by `password`.
pub fn compute_auth_hmac(password: &str, nonce: &str, share_id: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(password.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(format!("{nonce}:{share_id}").as_bytes());
    let digest = mac.finalize().into_bytes();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Verifies a hex-encoded HMAC-SHA256 over `"{nonce}:{share_id}"` in constant time.
pub fn verify_auth_hmac(password: &str, nonce: &str, share_id: &str, expected_hex: &str) -> bool {
    let Some(expected_bytes) = decode_hex_32(expected_hex.trim()) else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(password.as_bytes()) else {
        return false;
    };
    mac.update(format!("{nonce}:{share_id}").as_bytes());
    mac.verify_slice(&expected_bytes).is_ok()
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (idx, chunk) in hex.as_bytes().chunks_exact(2).enumerate() {
        let s = std::str::from_utf8(chunk).ok()?;
        out[idx] = u8::from_str_radix(s, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_ascii_and_unicode() {
        for sample in ["", "s3cr3t-pass!", "密码测试-MoMount-🔐"] {
            let cipher = dpapi_encrypt(sample).expect("dpapi_encrypt");
            let decrypted = dpapi_decrypt(&cipher).expect("dpapi_decrypt");
            assert_eq!(decrypted, sample);
        }
    }

    #[test]
    fn rclone_obscure_reveal_roundtrip_and_random_iv() {
        let plain = "MoMount_SFTP_Pass_123!";
        let ob1 = rclone_obscure(plain).expect("obscure 1");
        let ob2 = rclone_obscure(plain).expect("obscure 2");
        assert_ne!(ob1, ob2, "random IV should produce distinct outputs");
        assert!(!ob1.contains('='), "rclone uses unpadded base64");
        assert_eq!(rclone_reveal(&ob1).expect("reveal 1"), plain);
        assert_eq!(rclone_reveal(&ob2).expect("reveal 2"), plain);

        let empty = rclone_obscure("").expect("obscure empty");
        assert_eq!(rclone_reveal(&empty).expect("reveal empty"), "");

        // Test vector generated by official rclone v1.76.0 `rclone obscure "MoMount_SFTP_Pass_123!"`
        assert_eq!(
            rclone_reveal("yPSsA90HvKtfd1rE6TxkaATDDgZ60gmv0AN4y4TjEHBJngrq7c8")
                .expect("reveal official rclone vector"),
            "MoMount_SFTP_Pass_123!"
        );
    }

    #[test]
    fn hmac_verify_pass_and_fail() {
        let mac = compute_auth_hmac("correct-horse", "nonce-abc", "share-42");
        assert_eq!(mac.len(), 64);
        assert!(verify_auth_hmac("correct-horse", "nonce-abc", "share-42", &mac));
        assert!(!verify_auth_hmac("wrong-horse", "nonce-abc", "share-42", &mac));
        assert!(!verify_auth_hmac("correct-horse", "other-nonce", "share-42", &mac));
        assert!(!verify_auth_hmac("correct-horse", "nonce-abc", "share-99", &mac));
        assert!(!verify_auth_hmac("correct-horse", "nonce-abc", "share-42", "not-hex"));
    }
}
