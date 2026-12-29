//! Keys and signatures. A server says in its settings which keys it trusts.
use crate::ToolError;
use ed25519_dalek::{Signer, SigningKey};
use pumpkin_mod_loader::package::VerifiedPackage;
use std::fmt::Write as _;

/// Makes a new secret key, and the public key that belongs to it.
#[must_use]
pub fn new_key() -> ([u8; 32], String) {
    let secret = rand::random();
    (secret, public_key(&secret))
}

/// The public key as hexadecimal digits, like in the settings of a server.
#[must_use]
pub fn public_key(secret: &[u8; 32]) -> String {
    let key = SigningKey::from_bytes(secret).verifying_key();
    key.as_bytes().iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[must_use]
pub fn sign(package: &VerifiedPackage, secret: &[u8; 32]) -> [u8; 64] {
    let key = SigningKey::from_bytes(secret);
    key.sign(&package.signature_payload()).to_bytes()
}

/// Checks that the owner of the public key signed the package.
pub fn check(
    package: &VerifiedPackage,
    signature: &[u8; 64],
    public_key: &str,
) -> Result<(), ToolError> {
    let key = read_key(public_key.trim()).ok_or(ToolError::PublicKey)?;
    Ok(package.verify_signature(&key, signature)?)
}

fn read_key(digits: &str) -> Option<[u8; 32]> {
    if digits.len() != 64 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(digits.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(key)
}
