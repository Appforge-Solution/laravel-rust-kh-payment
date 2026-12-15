//! RSA PKCS#1 v1.5 with SHA-256 over the pipe-delimited `TEXT_TO_SIGN`.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
use rsa::pkcs8::DecodePrivateKey;
use rsa::pkcs8::spki::DecodePublicKey;
use rsa::sha2::Sha256;
use rsa::{PrivateKey, PublicKey};

use crate::error::{Result, config};
use crate::secret::Secret;

/// Joins already ordered values with `|`. Callers pass only present values, so
/// absent optional items leave no empty slot and no trailing delimiter.
#[must_use]
pub fn text_to_sign<S: AsRef<str>>(values: &[S]) -> String {
    values.iter().map(AsRef::as_ref).collect::<Vec<_>>().join("|")
}

pub(crate) fn sign(text: &str, key: &PrivateKey) -> Result<String> {
    let signature = key
        .pkcs1v15_sign::<Sha256>(text.as_bytes())
        .map_err(|_| config("signing failed; check the merchant private key"))?;
    Ok(STANDARD.encode(signature))
}

pub(crate) fn verify(text: &str, signature: &str, key: &PublicKey) -> bool {
    // "+" in an unencoded query string arrives as a space after form decoding.
    let Ok(raw) = STANDARD.decode(signature.replace(' ', "+")) else {
        return false;
    };
    !raw.is_empty() && key.pkcs1v15_verify::<Sha256>(text.as_bytes(), &raw).is_ok()
}

struct Pem {
    label: String,
    encrypted: bool,
    der: Vec<u8>,
}

/// Accepts PEM text, PEM with literal `\n` escapes (single-line environment
/// variables) or a file path. Errors never include the value.
fn read_pem(value: &str, what: &str) -> Result<Pem> {
    let mut text = value.trim().to_owned();
    if !text.contains("-----BEGIN") {
        if text.is_empty() {
            return Err(config(format!("the {what} is empty")));
        }
        text = std::fs::read_to_string(&text)
            .map_err(|_| config(format!("the {what} must be PEM text or a readable file path")))?;
    } else if !text.contains('\n') {
        text = text.replace("\\n", "\n");
    }
    let invalid = || config(format!("the {what} is not valid PEM"));
    let start = text.find("-----BEGIN ").ok_or_else(invalid)?;
    let rest = &text[start + 11..];
    let label_end = rest.find("-----").ok_or_else(invalid)?;
    let label = rest[..label_end].trim().to_owned();
    let body_start = label_end + 5;
    let end_marker = format!("-----END {label}-----");
    let body_end = rest.find(&end_marker).ok_or_else(invalid)?;
    let body = &rest[body_start..body_end];
    let encrypted = body.contains("Proc-Type:") || label == "ENCRYPTED PRIVATE KEY";
    let base64: String = body
        .lines()
        .filter(|line| !line.contains(':'))
        .flat_map(|line| line.chars().filter(|c| !c.is_whitespace()))
        .collect();
    let der = STANDARD.decode(base64).map_err(|_| invalid())?;
    Ok(Pem { label, encrypted, der })
}

/// Parses an unencrypted RSA private key (PKCS#1 `RSA PRIVATE KEY` or PKCS#8
/// `PRIVATE KEY`) from PEM text or a file path.
///
/// # Errors
///
/// [`Error::Config`](crate::Error::Config) when the key cannot be read or is not RSA.
pub fn parse_private_key(value: &Secret) -> Result<PrivateKey> {
    const WHAT: &str = "merchant private key";
    let pem = read_pem(value.expose(), WHAT)?;
    if pem.encrypted {
        return Err(config(format!(
            "the {WHAT} is encrypted; store it decrypted in a secret store"
        )));
    }
    match pem.label.as_str() {
        "RSA PRIVATE KEY" => PrivateKey::from_pkcs1_der(&pem.der)
            .map_err(|_| config(format!("the {WHAT} is not a valid PKCS#1 RSA key"))),
        "PRIVATE KEY" => PrivateKey::from_pkcs8_der(&pem.der)
            .map_err(|_| config(format!("the {WHAT} is not a valid PKCS#8 RSA key"))),
        _ => Err(config(format!("the {WHAT} has an unsupported PEM type"))),
    }
}

/// Parses an RSA public key (`PUBLIC KEY` or `RSA PUBLIC KEY`) from PEM text or a file path.
///
/// # Errors
///
/// [`Error::Config`](crate::Error::Config) when the key cannot be read or is not RSA.
pub fn parse_public_key(value: &str) -> Result<PublicKey> {
    const WHAT: &str = "gateway public key";
    let pem = read_pem(value, WHAT)?;
    match pem.label.as_str() {
        "PUBLIC KEY" => PublicKey::from_public_key_der(&pem.der)
            .map_err(|_| config(format!("the {WHAT} is not a valid RSA public key"))),
        "RSA PUBLIC KEY" => PublicKey::from_pkcs1_der(&pem.der)
            .map_err(|_| config(format!("the {WHAT} is not a valid PKCS#1 public key"))),
        _ => Err(config(format!("the {WHAT} has an unsupported PEM type"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_without_trailing_delimiter() {
        assert_eq!(
            text_to_sign(&["M1MIPS0000", "7624c5e60252@HA", "20220125131615"]),
            "M1MIPS0000|7624c5e60252@HA|20220125131615"
        );
        assert_eq!(text_to_sign::<&str>(&[]), "");
    }

    #[test]
    fn rejects_garbage_without_echoing_it() {
        let error = parse_private_key(&Secret::new("not-a-key-and-not-a-file"))
            .unwrap_err()
            .to_string();
        assert!(!error.contains("not-a-key"), "{error}");
        let encrypted = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,00\n\nAAAA\n-----END RSA PRIVATE KEY-----\n";
        assert!(
            parse_private_key(&Secret::new(encrypted))
                .unwrap_err()
                .to_string()
                .contains("encrypted")
        );
    }
}
