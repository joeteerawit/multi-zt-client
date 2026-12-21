//! Checks a release's updater package the way the app does before it installs one: the
//! signature against the public key in `tauri.conf.json`, and the version it was signed for.
//! `make release` and `make publish` run it.
//!
//! cargo run --example verify_update -- <package.app.tar.gz> <package.app.tar.gz.sig> <version>

use std::process::ExitCode;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [package, signature, version] = &args[..] else {
        eprintln!("usage: verify_update <package> <signature file> <version>");
        return ExitCode::from(2);
    };
    match verify(package, signature, version) {
        Ok(()) => {
            println!("{package}: signed for {version} with the key in tauri.conf.json");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{package}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn verify(package: &str, signature: &str, version: &str) -> Result<(), String> {
    let config = concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json");
    let config: serde_json::Value = std::fs::read(config)
        .map_err(|e| e.to_string())
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
        .map_err(|error| format!("cannot read tauri.conf.json: {error}"))?;
    let public_key = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .ok_or("tauri.conf.json has no updater public key")?;
    let public_key = PublicKey::decode(&decoded(public_key)?)
        .map_err(|error| format!("the public key does not decode: {error}"))?;
    let signature = std::fs::read_to_string(signature)
        .map_err(|error| format!("cannot read the signature: {error}"))?;
    let signature = Signature::decode(&decoded(signature.trim())?)
        .map_err(|error| format!("the signature does not decode: {error}"))?;
    let bytes = std::fs::read(package).map_err(|error| format!("cannot read it: {error}"))?;
    public_key
        .verify(&bytes, &signature, false)
        .map_err(|error| format!("the signature does not match: {error}"))?;
    let signed = signature
        .trusted_comment()
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"));
    match signed {
        Some(signed) if signed == version => Ok(()),
        Some(signed) => Err(format!("it was signed for version {signed}, not {version}")),
        None => Err("its signature names no version".to_string()),
    }
}

/// The key and the signature are base64 of minisign's text format.
fn decoded(text: &str) -> Result<String, String> {
    STANDARD
        .decode(text)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| "it is not base64 text".to_string())
}
