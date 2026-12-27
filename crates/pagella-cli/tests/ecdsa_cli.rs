//! CLI test: `pagella sign --ecdsa` + `validate --profile signature` (W-12).

use std::process::{Command, Output};

use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer;
use p256::pkcs8::{EncodePrivateKey, EncodePublicKey};

fn pagella(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pagella"))
        .args(args)
        .output()
        .expect("pagella runs")
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if content.len() < 128 {
        out.push(content.len() as u8);
    } else {
        let mut len = content.len();
        let mut bytes = Vec::new();
        while len > 0 {
            bytes.insert(0, (len & 0xff) as u8);
            len >>= 8;
        }
        out.push(0x80 | bytes.len() as u8);
        out.extend_from_slice(&bytes);
    }
    out.extend_from_slice(content);
    out
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

fn set(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x31, &parts.concat())
}

fn oid(bytes: &[u8]) -> Vec<u8> {
    tlv(0x06, bytes)
}

fn name(cn: &str) -> Vec<u8> {
    seq(&[set(&[seq(&[
        oid(&[0x55, 0x04, 0x03]),
        tlv(0x0c, cn.as_bytes()),
    ])])])
}

fn self_signed_cert(key: &SigningKey) -> Vec<u8> {
    let spki = key
        .verifying_key()
        .to_public_key_der()
        .expect("spki")
        .as_bytes()
        .to_vec();
    let sig_alg = seq(&[oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);
    let n = name("Pagella CLI ECDSA");
    let tbs = seq(&[
        tlv(0xa0, &tlv(0x02, &[2])),
        tlv(0x02, &[7]),
        sig_alg.clone(),
        n.clone(),
        seq(&[tlv(0x17, b"260101000000Z"), tlv(0x17, b"300101000000Z")]),
        n,
        spki,
    ]);
    let signature: p256::ecdsa::Signature = key.sign(&tbs);
    let mut bits = vec![0u8];
    bits.extend_from_slice(signature.to_der().as_bytes());
    seq(&[tbs, sig_alg, tlv(0x03, &bits)])
}

fn sample_pdf() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>",
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    pdf
}

#[test]
fn cli_sign_ecdsa_and_validate() {
    let dir = std::env::temp_dir().join(format!("pagella-cli-ecdsa--{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut rng = rand::thread_rng();
    let mut seed = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rng, &mut seed);
    let key = SigningKey::from_slice(&seed).expect("valid p-256 scalar");
    let cert_path = dir.join("cert.der");
    let key_path = dir.join("key.der");
    let in_pdf = dir.join("in.pdf");
    let out_pdf = dir.join("signed.pdf");
    std::fs::write(&cert_path, self_signed_cert(&key)).expect("cert");
    std::fs::write(&key_path, key.to_pkcs8_der().expect("der").as_bytes()).expect("key");
    std::fs::write(&in_pdf, sample_pdf()).expect("pdf");

    let sign = pagella(&[
        "sign",
        in_pdf.to_str().expect("in"),
        "--cert",
        cert_path.to_str().expect("cert"),
        "--key",
        key_path.to_str().expect("key"),
        "--ecdsa",
        "-o",
        out_pdf.to_str().expect("out"),
    ]);
    assert_eq!(
        sign.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&sign.stderr)
    );
    let validate = pagella(&[
        "validate",
        out_pdf.to_str().expect("out"),
        "--profile",
        "signature",
        "--json",
    ]);
    assert_eq!(
        validate.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&validate.stdout)
    );
    let value: serde_json::Value = serde_json::from_slice(&validate.stdout).expect("validate json");
    assert_eq!(value["valid"], true, "{value}");
    let _ = std::fs::remove_dir_all(dir);
}
