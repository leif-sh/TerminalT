use std::{
    fs,
    path::{Path, PathBuf},
};

use russh::keys::{
    load_secret_key,
    ssh_key::{
        private::{KeypairData, RsaKeypair},
        Algorithm, HashAlg, LineEnding, PrivateKey, PublicKey,
    },
};
use zeroize::Zeroizing;

use crate::{
    error::AppError,
    models::{GenerateSshKeyRequest, GeneratedSshKeyInfo, SshKeyAlgorithm},
};

const MAX_PUBLIC_KEY_BYTES: u64 = 32 * 1024;

pub async fn generate_ssh_key(
    request: GenerateSshKeyRequest,
) -> Result<GeneratedSshKeyInfo, AppError> {
    tokio::task::spawn_blocking(move || generate_ssh_key_blocking(request))
        .await
        .map_err(|error| {
            AppError::ssh_key(
                "SSH-KEY-GENERATION-FAILED",
                "生成 SSH 密钥对失败",
                error.to_string(),
                true,
            )
        })?
}

fn generate_ssh_key_blocking(
    request: GenerateSshKeyRequest,
) -> Result<GeneratedSshKeyInfo, AppError> {
    let output_path = validate_output_path(&request.output_path)?;
    let comment = validate_comment(request.comment.as_deref())?;
    let passphrase = request
        .passphrase
        .map(Zeroizing::new)
        .filter(|value| !value.is_empty());
    let public_path = public_key_path(&output_path);

    if !request.overwrite && (output_path.exists() || public_path.exists()) {
        return Err(AppError::ssh_key(
            "SSH-KEY-INVALID",
            "目标密钥文件或公钥文件已存在，请更换路径或启用覆盖",
            format!("key file already exists at {}", output_path.display()),
            false,
        ));
    }

    let mut rng = rand::rng();
    let mut key = match request.algorithm {
        SshKeyAlgorithm::Ed25519 => PrivateKey::random(&mut rng, Algorithm::Ed25519)
            .map_err(|error| map_generation_error(error.to_string()))?,
        SshKeyAlgorithm::Rsa2048 => {
            let pair = RsaKeypair::random(&mut rng, 2048)
                .map_err(|error| map_generation_error(error.to_string()))?;
            PrivateKey::new(KeypairData::from(pair), "")
                .map_err(|error| map_generation_error(error.to_string()))?
        }
        SshKeyAlgorithm::Rsa4096 => {
            let pair = RsaKeypair::random(&mut rng, 4096)
                .map_err(|error| map_generation_error(error.to_string()))?;
            PrivateKey::new(KeypairData::from(pair), "")
                .map_err(|error| map_generation_error(error.to_string()))?
        }
    };

    if !comment.is_empty() {
        key.set_comment(comment);
    }

    let encrypted = passphrase.is_some();
    if let Some(secret) = passphrase.as_ref() {
        key = key
            .encrypt(&mut rng, secret.as_bytes())
            .map_err(|error| map_generation_error(error.to_string()))?;
    }

    let private_pem = key
        .to_openssh(LineEnding::LF)
        .map_err(|error| map_generation_error(error.to_string()))?;
    let public_openssh = key
        .public_key()
        .to_openssh()
        .map_err(|error| map_generation_error(error.to_string()))?;
    let fingerprint_sha256 = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let algorithm = key.algorithm().to_string();

    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            AppError::ssh_key(
                "SSH-KEY-GENERATION-FAILED",
                "无法创建密钥存储目录",
                error.to_string(),
                true,
            )
        })?;
    }

    write_file_atomically(&output_path, private_pem.as_bytes(), request.overwrite)?;
    let mut public_line = public_openssh.clone();
    public_line.push('\n');
    write_file_atomically(&public_path, public_line.as_bytes(), request.overwrite)?;

    Ok(GeneratedSshKeyInfo {
        private_key_path: output_path.display().to_string(),
        public_key_path: public_path.display().to_string(),
        algorithm,
        fingerprint_sha256,
        public_key_openssh: public_openssh,
        encrypted,
    })
}

pub fn load_and_validate_public_key(
    public_key_path: Option<&str>,
    public_key_openssh: Option<&str>,
) -> Result<(String, String), AppError> {
    let raw = if let Some(path_str) = public_key_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if path_str.contains('\0') {
            return Err(AppError::ssh_key(
                "SSH-KEY-INVALID",
                "公钥路径无效",
                "path contains NUL",
                false,
            ));
        }
        let path = Path::new(path_str);
        let metadata = fs::metadata(path).map_err(|error| {
            AppError::ssh_key(
                "SSH-KEY-INVALID",
                "无法读取公钥文件",
                error.to_string(),
                false,
            )
        })?;
        if !metadata.is_file() || metadata.len() > MAX_PUBLIC_KEY_BYTES {
            return Err(AppError::ssh_key(
                "SSH-KEY-INVALID",
                "公钥文件无效或体积超出限制",
                format!("size={}", metadata.len()),
                false,
            ));
        }
        fs::read_to_string(path).map_err(|error| {
            AppError::ssh_key(
                "SSH-KEY-INVALID",
                "无法读取公钥文件",
                error.to_string(),
                false,
            )
        })?
    } else if let Some(text) = public_key_openssh
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if text.len() as u64 > MAX_PUBLIC_KEY_BYTES {
            return Err(AppError::ssh_key(
                "SSH-KEY-INVALID",
                "公钥文本超出长度限制",
                "public key exceeds 32 KiB",
                false,
            ));
        }
        text.to_owned()
    } else {
        return Err(AppError::ssh_key(
            "SSH-KEY-INVALID",
            "请选择公钥文件或粘贴 OpenSSH 公钥",
            "neither public_key_path nor public_key_openssh was provided",
            false,
        ));
    };

    let line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .ok_or_else(|| {
            AppError::ssh_key(
                "SSH-KEY-INVALID",
                "未找到有效的 OpenSSH 公钥内容",
                "empty public key input",
                false,
            )
        })?;
    if line.contains(['\r', '\n', '\0']) {
        return Err(AppError::ssh_key(
            "SSH-KEY-INVALID",
            "公钥格式无效",
            "public key line contains control characters",
            false,
        ));
    }

    let parsed = PublicKey::from_openssh(line).map_err(|error| {
        AppError::ssh_key(
            "SSH-KEY-INVALID",
            "无法解析 OpenSSH 公钥，请检查格式",
            error.to_string(),
            false,
        )
    })?;
    let canonical = parsed.to_openssh().map_err(|error| {
        AppError::ssh_key(
            "SSH-KEY-INVALID",
            "无法标准化 OpenSSH 公钥",
            error.to_string(),
            false,
        )
    })?;
    let fingerprint = parsed.fingerprint(HashAlg::Sha256).to_string();
    Ok((canonical, fingerprint))
}

#[allow(dead_code)]
pub fn verify_private_key_passphrase(
    path: &Path,
    passphrase: Option<&str>,
) -> Result<(), AppError> {
    load_secret_key(path, passphrase)
        .map(|_| ())
        .map_err(|error| {
            AppError::ssh_key(
                "SSH-KEY-INVALID",
                "私钥无法解密或格式不受支持",
                error.to_string(),
                false,
            )
        })
}

fn validate_output_path(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 || trimmed.contains('\0') {
        return Err(AppError::ssh_key(
            "SSH-KEY-INVALID",
            "密钥输出路径无效",
            "invalid key output path",
            false,
        ));
    }
    Ok(PathBuf::from(trimmed))
}

fn validate_comment(raw: Option<&str>) -> Result<String, AppError> {
    let trimmed = raw.unwrap_or_default().trim();
    if trimmed.chars().count() > 128 || trimmed.contains(['\r', '\n', '\0']) {
        return Err(AppError::ssh_key(
            "SSH-KEY-INVALID",
            "密钥注释长度不能超过 128 个字符或包含换行",
            "invalid key comment",
            false,
        ));
    }
    Ok(trimmed.to_owned())
}

fn public_key_path(private_path: &Path) -> PathBuf {
    let mut os = private_path.as_os_str().to_os_string();
    os.push(".pub");
    PathBuf::from(os)
}

fn write_file_atomically(path: &Path, bytes: &[u8], overwrite: bool) -> Result<(), AppError> {
    if path.exists() && !overwrite {
        return Err(AppError::ssh_key(
            "SSH-KEY-INVALID",
            "目标密钥文件已存在",
            path.display().to_string(),
            false,
        ));
    }
    let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    fs::write(&temp, bytes).map_err(|error| {
        AppError::ssh_key(
            "SSH-KEY-GENERATION-FAILED",
            "写入临时密钥文件失败",
            error.to_string(),
            true,
        )
    })?;
    if path.exists() {
        if let Err(error) = fs::remove_file(path) {
            let _ = fs::remove_file(&temp);
            return Err(AppError::ssh_key(
                "SSH-KEY-GENERATION-FAILED",
                "无法覆盖已有密钥文件",
                error.to_string(),
                true,
            ));
        }
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(AppError::ssh_key(
            "SSH-KEY-GENERATION-FAILED",
            "保存密钥文件失败",
            error.to_string(),
            true,
        ));
    }
    Ok(())
}

fn map_generation_error(details: String) -> AppError {
    AppError::ssh_key(
        "SSH-KEY-GENERATION-FAILED",
        "生成 SSH 密钥对失败",
        details,
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::{generate_ssh_key, load_and_validate_public_key, verify_private_key_passphrase};
    use crate::models::{GenerateSshKeyRequest, SshKeyAlgorithm};

    #[tokio::test]
    async fn generates_ed25519_and_rsa2048_keys_with_optional_passphrase() {
        let dir = tempfile::tempdir().unwrap();
        let ed_path = dir.path().join("id_ed25519_test");
        let ed_info = generate_ssh_key(GenerateSshKeyRequest {
            algorithm: SshKeyAlgorithm::Ed25519,
            comment: Some("ops@terminalt".to_owned()),
            passphrase: None,
            output_path: ed_path.display().to_string(),
            overwrite: false,
        })
        .await
        .unwrap();

        assert!(!ed_info.encrypted);
        assert!(ed_path.exists());
        assert!(dir.path().join("id_ed25519_test.pub").exists());
        assert!(ed_info.fingerprint_sha256.starts_with("SHA256:"));
        verify_private_key_passphrase(&ed_path, None).unwrap();

        let (canonical, fp) =
            load_and_validate_public_key(Some(&ed_info.public_key_path), None).unwrap();
        assert_eq!(fp, ed_info.fingerprint_sha256);
        assert!(canonical.starts_with("ssh-ed25519 "));

        // Reject overwrite when disabled
        assert_eq!(
            generate_ssh_key(GenerateSshKeyRequest {
                algorithm: SshKeyAlgorithm::Ed25519,
                comment: None,
                passphrase: None,
                output_path: ed_path.display().to_string(),
                overwrite: false,
            })
            .await
            .unwrap_err()
            .code,
            "SSH-KEY-INVALID"
        );

        let rsa_path = dir.path().join("id_rsa_test");
        let protector = "unit-test-key-guard".to_owned();
        let rsa_info = generate_ssh_key(GenerateSshKeyRequest {
            algorithm: SshKeyAlgorithm::Rsa2048,
            comment: Some("rsa@terminalt".to_owned()),
            passphrase: Some(protector.clone()),
            output_path: rsa_path.display().to_string(),
            overwrite: false,
        })
        .await
        .unwrap();
        assert!(rsa_info.encrypted);
        assert!(verify_private_key_passphrase(&rsa_path, None).is_err());
        verify_private_key_passphrase(&rsa_path, Some(&protector)).unwrap();
        let raw_private = std::fs::read_to_string(&rsa_path).unwrap();
        assert!(!raw_private.contains(&protector));
    }

    #[test]
    fn invalid_public_key_is_rejected() {
        let err = load_and_validate_public_key(None, Some("not-a-valid-key")).unwrap_err();
        assert_eq!(err.code, "SSH-KEY-INVALID");
    }
}
