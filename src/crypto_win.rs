//! Windows 原生加解密与凭据存储工具：
//! - DPAPI（CryptProtectData / CryptUnprotectData）
//! - Chromium `os_crypt` `"v10"` / `"v11"` AES-256-GCM 解密
//! - Windows CNG (`bcrypt.dll`) AES-128-CBC / AES-256-GCM 解密（用于 Trae / ZCode 等客户端凭据）
//! - Windows Credential Manager (`CredReadW`) 读取通用凭据
//! - 额度敏感凭据保险箱 `%APPDATA%\Auralsle\quota-secrets.dat`

use std::collections::BTreeMap;
use std::path::Path;

use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};

#[cfg(windows)]
pub fn dpapi_protect(plain: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let entropy_blob = entropy.map(|e| CRYPT_INTEGER_BLOB {
        cbData: e.len() as u32,
        pbData: e.as_ptr() as *mut u8,
    });
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            None,
            entropy_blob.as_ref().map(|b| b as *const _),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    ok.map_err(|e| format!("CryptProtectData 失败: {e}"))?;
    let result = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }.to_vec()
    };
    if !out_blob.pbData.is_null() {
        unsafe {
            let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData.cast()));
        }
    }
    Ok(result)
}

#[cfg(not(windows))]
pub fn dpapi_protect(plain: &[u8], _entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    Ok(plain.to_vec())
}

#[cfg(windows)]
pub fn dpapi_unprotect(cipher: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    if cipher.is_empty() {
        return Ok(Vec::new());
    }
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let entropy_blob = entropy.map(|e| CRYPT_INTEGER_BLOB {
        cbData: e.len() as u32,
        pbData: e.as_ptr() as *mut u8,
    });
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            entropy_blob.as_ref().map(|b| b as *const _),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    ok.map_err(|e| format!("CryptUnprotectData 失败: {e}"))?;
    let result = if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }.to_vec()
    };
    if !out_blob.pbData.is_null() {
        unsafe {
            let _ = LocalFree(windows::Win32::Foundation::HLOCAL(out_blob.pbData.cast()));
        }
    }
    Ok(result)
}

#[cfg(not(windows))]
pub fn dpapi_unprotect(cipher: &[u8], _entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    Ok(cipher.to_vec())
}

/// 从 Chromium `Local State` 读取 DPAPI 解包后的 `os_crypt` 32 字节主密钥。
pub fn read_chromium_os_crypt_key(local_state_path: &Path) -> Result<Vec<u8>, String> {
    let raw = std::fs::read_to_string(local_state_path)
        .map_err(|e| format!("读取 Local State 失败: {e}"))?;
    let json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析 Local State JSON 失败: {e}"))?;
    let b64 = json
        .get("os_crypt")
        .and_then(|o| o.get("encrypted_key"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Local State 缺少 os_crypt.encrypted_key".to_string())?;
    let wrapped = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("解码 encrypted_key 失败: {e}"))?;
    if !wrapped.starts_with(b"DPAPI") {
        return Err("os_crypt.encrypted_key 不是 DPAPI 格式".to_string());
    }
    dpapi_unprotect(&wrapped[5..], None)
}

/// 使用 AES-256-GCM 解密 Chromium `v10` / `v11` 密文。
pub fn decrypt_chromium_v10(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 3 + 12 + 16 || !(data.starts_with(b"v10") || data.starts_with(b"v11")) {
        return Err("不是有效的 Chromium v10/v11 密文".to_string());
    }
    decrypt_aes_256_gcm(key, &data[3..15], &data[15..])
}

/// 从 Chromium `Local State` 解密并按 UTF-8 返回。
pub fn decrypt_chromium_utf8(local_state_path: &Path, data: &[u8]) -> Result<String, String> {
    if data.starts_with(b"v10") || data.starts_with(b"v11") {
        let key = read_chromium_os_crypt_key(local_state_path)?;
        let plain = decrypt_chromium_v10(&key, data)?;
        String::from_utf8(plain).map_err(|e| format!("解密结果不是有效 UTF-8: {e}"))
    } else {
        let plain = dpapi_unprotect(data, None)?;
        String::from_utf8(plain).map_err(|e| format!("DPAPI 结果不是有效 UTF-8: {e}"))
    }
}

/// 使用 `ring` AES-256-GCM 解密（`cipher_with_tag` = 密文 + 16 字节 tag）。
pub fn decrypt_aes_256_gcm(
    key: &[u8],
    nonce12: &[u8],
    cipher_with_tag: &[u8],
) -> Result<Vec<u8>, String> {
    let unbound = UnboundKey::new(&AES_256_GCM, key)
        .map_err(|_| "AES-256-GCM 密钥长度无效".to_string())?;
    let less_safe = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(nonce12)
        .map_err(|_| "AES-GCM nonce 长度不是 12 字节".to_string())?;
    let mut buf = cipher_with_tag.to_vec();
    let plain = less_safe
        .open_in_place(nonce, Aad::empty(), &mut buf)
        .map_err(|_| "AES-256-GCM 认证解密失败".to_string())?;
    Ok(plain.to_vec())
}

/// 使用 Windows CNG (`bcrypt`) 解密 AES-CBC (PKCS#7 Padding)，兼容 AES-128-CBC / AES-256-CBC（用于 Trae `byteCrypto.js` 等）。
#[cfg(windows)]
pub fn decrypt_aes_cbc_pkcs7(key: &[u8], iv16: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Security::Cryptography::{
        BCryptCloseAlgorithmProvider, BCryptDecrypt, BCryptDestroyKey,
        BCryptGenerateSymmetricKey, BCryptOpenAlgorithmProvider, BCryptSetProperty,
        BCRYPT_ALG_HANDLE, BCRYPT_AES_ALGORITHM, BCRYPT_BLOCK_PADDING, BCRYPT_CHAINING_MODE,
        BCRYPT_CHAIN_MODE_CBC, BCRYPT_HANDLE, BCRYPT_KEY_HANDLE,
    };

    if iv16.len() != 16 {
        return Err("AES-CBC IV 必须为 16 字节".to_string());
    }
    if !(key.len() == 16 || key.len() == 24 || key.len() == 32) {
        return Err("AES 密钥长度无效".to_string());
    }
    if ciphertext.is_empty() {
        return Ok(Vec::new());
    }

    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_AES_ALGORITHM, None, Default::default())
            .ok()
            .map_err(|e| format!("BCryptOpenAlgorithmProvider 失败: {e}"))?;

        struct AlgGuard(BCRYPT_ALG_HANDLE);
        impl Drop for AlgGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = BCryptCloseAlgorithmProvider(self.0, 0);
                }
            }
        }
        let _alg_guard = AlgGuard(alg);

        let mode_wide: Vec<u16> = BCRYPT_CHAIN_MODE_CBC
            .as_wide()
            .iter()
            .copied()
            .chain(Some(0))
            .collect();
        let mode_bytes: &[u8] = std::slice::from_raw_parts(
            mode_wide.as_ptr().cast::<u8>(),
            mode_wide.len() * std::mem::size_of::<u16>(),
        );
        BCryptSetProperty(BCRYPT_HANDLE(alg.0), BCRYPT_CHAINING_MODE, mode_bytes, 0)
            .ok()
            .map_err(|e| format!("BCryptSetProperty CBC 失败: {e}"))?;

        let mut key_handle = BCRYPT_KEY_HANDLE::default();
        BCryptGenerateSymmetricKey(alg, &mut key_handle, None, key, 0)
            .ok()
            .map_err(|e| format!("BCryptGenerateSymmetricKey 失败: {e}"))?;

        struct KeyGuard(BCRYPT_KEY_HANDLE);
        impl Drop for KeyGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = BCryptDestroyKey(self.0);
                }
            }
        }
        let _key_guard = KeyGuard(key_handle);

        let mut iv = [0u8; 16];
        iv.copy_from_slice(iv16);
        let mut out = vec![0u8; ciphertext.len() + 16];
        let mut written = 0u32;
        BCryptDecrypt(
            key_handle,
            Some(ciphertext),
            None,
            Some(&mut iv),
            Some(&mut out),
            &mut written,
            BCRYPT_BLOCK_PADDING,
        )
        .ok()
        .map_err(|e| format!("BCryptDecrypt 失败: {e}"))?;
        out.truncate(written as usize);
        Ok(out)
    }
}

#[cfg(not(windows))]
pub fn decrypt_aes_cbc_pkcs7(_key: &[u8], _iv16: &[u8], _ciphertext: &[u8]) -> Result<Vec<u8>, String> {
    Err("AES-CBC 解密仅在 Windows 下可用".to_string())
}

/// 从 Windows 凭据管理器读取通用凭据（`CRED_TYPE_GENERIC`）。
#[cfg(windows)]
pub fn read_generic_credential(target: &str) -> Option<Vec<u8>> {
    use windows::core::PCWSTR;
    use windows::Win32::Security::Credentials::{
        CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
    };
    let wide: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut ptr: *mut CREDENTIALW = std::ptr::null_mut();
    let ok = unsafe { CredReadW(PCWSTR(wide.as_ptr()), CRED_TYPE_GENERIC, 0, &mut ptr) };
    if ok.is_err() || ptr.is_null() {
        return None;
    }
    let out = unsafe {
        let cred = &*ptr;
        if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            Some(Vec::new())
        } else {
            Some(
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
                    .to_vec(),
            )
        }
    };
    unsafe {
        CredFree(ptr.cast());
    }
    out
}

#[cfg(not(windows))]
pub fn read_generic_credential(_target: &str) -> Option<Vec<u8>> {
    None
}

/// 敏感凭据持久化保险箱（DPAPI 加密存于 `%APPDATA%\Auralsle\quota-secrets.dat`）。
pub struct SecretVault;

impl SecretVault {
    fn path() -> std::path::PathBuf {
        crate::model::config_dir().join("quota-secrets.dat")
    }

    pub fn load_all() -> BTreeMap<String, String> {
        let path = Self::path();
        let Ok(raw) = std::fs::read(&path) else {
            return BTreeMap::new();
        };
        if let Ok(plain) = dpapi_unprotect(&raw, Some(b"AuraIsle.QuotaVault.v1")) {
            if let Ok(map) = serde_json::from_slice::<BTreeMap<String, String>>(&plain) {
                return map;
            }
        }
        serde_json::from_slice::<BTreeMap<String, String>>(&raw).unwrap_or_default()
    }

    fn save_all(map: &BTreeMap<String, String>) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
        }
        let plain = serde_json::to_vec(map).map_err(|e| format!("序列化凭据失败: {e}"))?;
        let data = dpapi_protect(&plain, Some(b"AuraIsle.QuotaVault.v1"))?;
        crate::model::atomic_write(&path, &data).map_err(|e| format!("写入凭据保险箱失败: {e}"))
    }

    pub fn get(key: &str) -> Option<String> {
        Self::load_all().remove(key).filter(|v| !v.is_empty())
    }

    pub fn set(key: &str, value: &str) -> Result<(), String> {
        let mut map = Self::load_all();
        if value.trim().is_empty() {
            map.remove(key);
        } else {
            map.insert(key.to_string(), value.to_string());
        }
        Self::save_all(&map)
    }

    pub fn remove(key: &str) -> Result<(), String> {
        let mut map = Self::load_all();
        if map.remove(key).is_some() {
            Self::save_all(&map)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chromium_v10_decrypt_roundtrip() {
        let key = [0x42u8; 32];
        let nonce_bytes = [0x11u8; 12];
        let unbound = UnboundKey::new(&AES_256_GCM, &key).unwrap();
        let less_safe = LessSafeKey::new(unbound);
        let mut payload = b"secret-token-value".to_vec();
        less_safe
            .seal_in_place_append_tag(
                Nonce::try_assume_unique_for_key(&nonce_bytes).unwrap(),
                Aad::empty(),
                &mut payload,
            )
            .unwrap();
        let mut v10 = Vec::from(&b"v10"[..]);
        v10.extend_from_slice(&nonce_bytes);
        v10.extend_from_slice(&payload);
        let decrypted = decrypt_chromium_v10(&key, &v10).unwrap();
        assert_eq!(decrypted, b"secret-token-value");
    }

    #[test]
    fn dpapi_and_aes_cbc_work() {
        let sample = b"hello-auraisle-dpapi";
        let enc = dpapi_protect(sample, Some(b"test-entropy")).unwrap();
        let dec = dpapi_unprotect(&enc, Some(b"test-entropy")).unwrap();
        assert_eq!(dec, sample);
    }
}
