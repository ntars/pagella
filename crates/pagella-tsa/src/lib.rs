//! RFC 3161 time-stamp protocol structures (TimeStampReq / TimeStampResp /
//! TimeStampToken / TSTInfo) with pure-Rust DER encoding and parsing.
//!
//! This module implements the wire format of RFC 3161 so Pagella can request
//! and verify trusted timestamps (TSA) for PAdES-LTV and OFD signatures
//! without external tooling.

#![forbid(unsafe_code)]

const OID_SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02];
const OID_TST_INFO: &[u8] = &[
    0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x10, 0x01, 0x04,
];
const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];

/// Errors produced while parsing or encoding RFC 3161 structures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TsaError {
    /// DER decoding failed.
    Der(String),
    /// A required field is missing or has an unexpected type.
    Field(String),
}

impl core::fmt::Display for TsaError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Der(message) => write!(f, "DER error: {message}"),
            Self::Field(message) => write!(f, "RFC 3161 field error: {message}"),
        }
    }
}

impl std::error::Error for TsaError {}

/// `MessageImprint ::= SEQUENCE { hashAlgorithm, hashedMessage }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageImprint {
    /// DER contents of the hash algorithm OID (without tag/length).
    pub hash_algorithm_oid: Vec<u8>,
    /// Hashed message octets.
    pub hashed_message: Vec<u8>,
}

/// `TimeStampReq` (RFC 3161 §2.4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeStampReq {
    /// Request version (1).
    pub version: i64,
    /// Message imprint (hash algorithm and digest).
    pub message_imprint: MessageImprint,
    /// Optional requested policy OID contents.
    pub req_policy: Option<Vec<u8>>,
    /// Optional nonce integer content (big-endian, sign byte optional).
    pub nonce: Option<Vec<u8>>,
    /// Whether the client wants the TSA certificate in the response.
    pub cert_req: bool,
}

/// `TSTInfo` (RFC 3161 §2.4.2), extracted from a TimeStampToken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TstInfo {
    /// TSTInfo version (1).
    pub version: i64,
    /// Policy OID contents.
    pub policy_oid: Vec<u8>,
    /// Message imprint echoed by the TSA.
    pub message_imprint: MessageImprint,
    /// Serial number integer content.
    pub serial_number: Vec<u8>,
    /// GeneralizedTime string (e.g. `20261224120000Z`).
    pub gen_time: String,
    /// Optional nonce integer content.
    pub nonce: Option<Vec<u8>>,
    /// Optional `tsa [0]` content.
    pub tsa: Option<Vec<u8>>,
}

/// A parsed `TimeStampToken` (CMS ContentInfo wrapping a TSTInfo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeStampToken {
    /// Parsed TSTInfo.
    pub tst_info: TstInfo,
    /// Raw token DER bytes.
    pub raw: Vec<u8>,
}

/// `TimeStampResp` (RFC 3161 §2.4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeStampResp {
    /// `PKIStatus` integer (0 = granted, 1 = grantedWithMods, 2 = rejection, ...).
    pub status: i64,
    /// Optional `statusString` entries.
    pub status_text: Vec<String>,
    /// Optional `failInfo` BIT STRING content.
    pub fail_info: Option<Vec<u8>>,
    /// Optional time-stamp token.
    pub token: Option<TimeStampToken>,
}

impl TimeStampReq {
    /// Creates a SHA-256 request for `digest`.
    #[must_use]
    pub fn sha256(digest: [u8; 32], nonce: Option<Vec<u8>>, cert_req: bool) -> Self {
        Self {
            version: 1,
            message_imprint: MessageImprint {
                hash_algorithm_oid: OID_SHA256.to_vec(),
                hashed_message: digest.to_vec(),
            },
            req_policy: None,
            nonce,
            cert_req,
        }
    }

    /// Encodes the request to DER.
    #[must_use]
    pub fn to_der(&self) -> Vec<u8> {
        let algorithm = der_seq(&[
            der_oid(&self.message_imprint.hash_algorithm_oid),
            der_null(),
        ]);
        let imprint = der_seq(&[algorithm, der_octet(&self.message_imprint.hashed_message)]);
        let mut fields = vec![der_integer_i64(self.version), imprint];
        if let Some(policy) = &self.req_policy {
            fields.push(der_oid(policy));
        }
        if let Some(nonce) = &self.nonce {
            fields.push(der_integer_bytes(nonce));
        }
        if self.cert_req {
            fields.push(vec![0x01, 0x01, 0xff]);
        }
        der_seq(&fields)
    }

    /// Parses a DER-encoded `TimeStampReq`.
    pub fn from_der(data: &[u8]) -> Result<Self, TsaError> {
        let (tag, content) =
            read_tlv(data).ok_or(TsaError::Der("truncated time-stamp request".to_owned()))?;
        if tag != 0x30 {
            return Err(TsaError::Field("TimeStampReq is not a sequence".to_owned()));
        }
        let fields = children(content)?;
        if fields.len() < 2 {
            return Err(TsaError::Field("TimeStampReq too short".to_owned()));
        }
        let version = integer_value(&fields[0])?;
        let message_imprint = parse_message_imprint(&fields[1])?;
        let mut req_policy = None;
        let mut nonce = None;
        let mut cert_req = false;
        for field in &fields[2..] {
            match field.tag {
                0x06 => req_policy = Some(field.content.to_vec()),
                0x02 => nonce = Some(field.content.to_vec()),
                0x01 => cert_req = field.content.first().is_some_and(|byte| *byte != 0),
                0xa0 => {}
                _ => {}
            }
        }
        Ok(Self {
            version,
            message_imprint,
            req_policy,
            nonce,
            cert_req,
        })
    }
}

impl TimeStampResp {
    /// Parses a DER-encoded `TimeStampResp`.
    pub fn from_der(data: &[u8]) -> Result<Self, TsaError> {
        let (tag, content) =
            read_tlv(data).ok_or(TsaError::Der("truncated time-stamp response".to_owned()))?;
        if tag != 0x30 {
            return Err(TsaError::Field(
                "TimeStampResp is not a sequence".to_owned(),
            ));
        }
        let fields = children(content)?;
        if fields.is_empty() {
            return Err(TsaError::Field("TimeStampResp is empty".to_owned()));
        }
        let status_fields = children(fields[0].content)?;
        let status = status_fields
            .first()
            .ok_or(TsaError::Field("PKIStatusInfo is empty".to_owned()))
            .and_then(integer_value)?;
        let mut status_text = Vec::new();
        let mut fail_info = None;
        for field in status_fields.iter().skip(1) {
            if field.tag == 0x30 {
                for item in children(field.content)? {
                    if item.tag == 0x0c || item.tag == 0x13 || item.tag == 0x16 {
                        status_text.push(String::from_utf8_lossy(item.content).into_owned());
                    }
                }
            } else if field.tag == 0x03 {
                fail_info = Some(field.content.to_vec());
            }
        }
        let token = if fields.len() > 1 {
            Some(parse_token(fields[1].tag, fields[1].content, data)?)
        } else {
            None
        };
        Ok(Self {
            status,
            status_text,
            fail_info,
            token,
        })
    }

    /// Encodes a minimal granted response around `tst_info` (DER TSTInfo).
    /// This helper is used by tests and the local TSA implementation; it does
    /// not add a CMS signature.
    #[must_use]
    pub fn encode_granted(tst_info_der: &[u8]) -> Vec<u8> {
        let status_info = der_seq(&[der_integer_i64(0)]);
        let token = encode_token(tst_info_der);
        der_seq(&[status_info, token])
    }
}

/// Parses a `TSTInfo` DER structure.
pub fn parse_tst_info(data: &[u8]) -> Result<TstInfo, TsaError> {
    let (tag, content) = read_tlv(data).ok_or(TsaError::Der("truncated TSTInfo".to_owned()))?;
    if tag != 0x30 {
        return Err(TsaError::Field("TSTInfo is not a sequence".to_owned()));
    }
    let fields = children(content)?;
    if fields.len() < 5 {
        return Err(TsaError::Field("TSTInfo too short".to_owned()));
    }
    let version = integer_value(&fields[0])?;
    if fields[1].tag != 0x06 {
        return Err(TsaError::Field("policy is not an OID".to_owned()));
    }
    let policy_oid = fields[1].content.to_vec();
    let message_imprint = parse_message_imprint(&fields[2])?;
    if fields[3].tag != 0x02 {
        return Err(TsaError::Field("serialNumber is not an integer".to_owned()));
    }
    let serial_number = fields[3].content.to_vec();
    if fields[4].tag != 0x18 {
        return Err(TsaError::Field("genTime is not GeneralizedTime".to_owned()));
    }
    let gen_time = String::from_utf8_lossy(fields[4].content).into_owned();
    let mut nonce = None;
    let mut tsa = None;
    for field in fields.iter().skip(5) {
        match field.tag {
            0x02 => nonce = Some(field.content.to_vec()),
            0xa0 => tsa = Some(field.content.to_vec()),
            _ => {}
        }
    }
    Ok(TstInfo {
        version,
        policy_oid,
        message_imprint,
        serial_number,
        gen_time,
        nonce,
        tsa,
    })
}

/// Encodes `TSTInfo` to DER (used by the local TSA and tests).
#[must_use]
pub fn encode_tst_info(info: &TstInfo) -> Vec<u8> {
    let algorithm = der_seq(&[
        der_oid(&info.message_imprint.hash_algorithm_oid),
        der_null(),
    ]);
    let imprint = der_seq(&[algorithm, der_octet(&info.message_imprint.hashed_message)]);
    let mut fields = vec![
        der_integer_i64(info.version),
        der_oid(&info.policy_oid),
        imprint,
        der_integer_bytes(&info.serial_number),
        der_generalized_time(&info.gen_time),
    ];
    if let Some(nonce) = &info.nonce {
        fields.push(der_integer_bytes(nonce));
    }
    if let Some(tsa) = &info.tsa {
        fields.push(der_tlv(0xa0, tsa));
    }
    der_seq(&fields)
}

/// Parses a `TimeStampToken` (CMS ContentInfo → SignedData → encapContentInfo
/// → eContent → TSTInfo).
pub fn parse_time_stamp_token(data: &[u8]) -> Result<TimeStampToken, TsaError> {
    let (tag, content) = read_tlv(data).ok_or(TsaError::Der("truncated token".to_owned()))?;
    parse_token(tag, content, data)
}

fn parse_token(tag: u8, content: &[u8], raw: &[u8]) -> Result<TimeStampToken, TsaError> {
    if tag != 0x30 {
        return Err(TsaError::Field(
            "TimeStampToken is not a sequence".to_owned(),
        ));
    }
    let ci_fields = children(content)?;
    if ci_fields.len() < 2 || ci_fields[0].tag != 0x06 || ci_fields[0].content != OID_SIGNED_DATA {
        return Err(TsaError::Field(
            "token ContentInfo is not id-signedData".to_owned(),
        ));
    }
    if ci_fields[1].tag != 0xa0 {
        return Err(TsaError::Field("SignedData wrapper is not [0]".to_owned()));
    }
    let (sd_tag, sd_content) =
        read_tlv(ci_fields[1].content).ok_or(TsaError::Der("truncated SignedData".to_owned()))?;
    if sd_tag != 0x30 {
        return Err(TsaError::Field("SignedData is not a sequence".to_owned()));
    }
    let sd_fields = children(sd_content)?;
    if sd_fields.len() < 3 {
        return Err(TsaError::Field("SignedData too short".to_owned()));
    }
    let encap = &sd_fields[2];
    if encap.tag != 0x30 {
        return Err(TsaError::Field(
            "encapContentInfo is not a sequence".to_owned(),
        ));
    }
    let encap_fields = children(encap.content)?;
    if encap_fields.len() < 2 || encap_fields[0].tag != 0x06 {
        return Err(TsaError::Field(
            "encapContentInfo missing eContentType".to_owned(),
        ));
    }
    if encap_fields[0].content != OID_TST_INFO {
        return Err(TsaError::Field(
            "encapContentInfo is not id-ct-TSTInfo".to_owned(),
        ));
    }
    if encap_fields[1].tag != 0xa0 {
        return Err(TsaError::Field("eContent is not [0] EXPLICIT".to_owned()));
    }
    let (octet_tag, octet_content) =
        read_tlv(encap_fields[1].content).ok_or(TsaError::Der("truncated eContent".to_owned()))?;
    if octet_tag != 0x04 {
        return Err(TsaError::Field(
            "eContent is not an octet string".to_owned(),
        ));
    }
    let tst_info = parse_tst_info(octet_content)?;
    Ok(TimeStampToken {
        tst_info,
        raw: raw.to_vec(),
    })
}

/// Builds a minimal unsigned TimeStampToken wrapping `tst_info_der`.
#[must_use]
pub fn encode_token(tst_info_der: &[u8]) -> Vec<u8> {
    let encap = der_seq(&[
        der_oid(OID_TST_INFO),
        der_tlv(0xa0, &der_octet(tst_info_der)),
    ]);
    let signed_data = der_seq(&[der_integer_i64(1), der_set(&[]), encap, der_set(&[])]);
    der_seq(&[der_oid(OID_SIGNED_DATA), der_tlv(0xa0, &signed_data)])
}

fn parse_message_imprint(field: &Tlv) -> Result<MessageImprint, TsaError> {
    if field.tag != 0x30 {
        return Err(TsaError::Field(
            "MessageImprint is not a sequence".to_owned(),
        ));
    }
    let fields = children(field.content)?;
    if fields.len() < 2 || fields[0].tag != 0x30 || fields[1].tag != 0x04 {
        return Err(TsaError::Field("malformed MessageImprint".to_owned()));
    }
    let alg_fields = children(fields[0].content)?;
    let oid = alg_fields
        .first()
        .filter(|field| field.tag == 0x06)
        .ok_or(TsaError::Field("hashAlgorithm missing OID".to_owned()))?;
    Ok(MessageImprint {
        hash_algorithm_oid: oid.content.to_vec(),
        hashed_message: fields[1].content.to_vec(),
    })
}

struct Tlv<'a> {
    tag: u8,
    content: &'a [u8],
}

fn children(data: &[u8]) -> Result<Vec<Tlv<'_>>, TsaError> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let (tag, consumed, content) =
            read_tlv_with_len(rest).ok_or(TsaError::Der("truncated DER element".to_owned()))?;
        out.push(Tlv { tag, content });
        rest = &rest[consumed..];
    }
    Ok(out)
}

fn read_tlv(data: &[u8]) -> Option<(u8, &[u8])> {
    let (tag, _, content) = read_tlv_with_len(data)?;
    Some((tag, content))
}

fn read_tlv_with_len(data: &[u8]) -> Option<(u8, usize, &[u8])> {
    if data.len() < 2 {
        return None;
    }
    let tag = data[0];
    let mut offset = 2usize;
    let length = if data[1] & 0x80 == 0 {
        usize::from(data[1])
    } else {
        let count = usize::from(data[1] & 0x7f);
        if count == 0 || count > 4 || data.len() < 2 + count {
            return None;
        }
        let mut value = 0usize;
        for &byte in &data[2..2 + count] {
            value = (value << 8) | usize::from(byte);
        }
        offset = 2 + count;
        value
    };
    if data.len() < offset + length {
        return None;
    }
    let end = offset + length;
    Some((tag, end, &data[offset..end]))
}

fn integer_value(field: &Tlv<'_>) -> Result<i64, TsaError> {
    if field.tag != 0x02 || field.content.is_empty() || field.content.len() > 8 {
        return Err(TsaError::Field("invalid INTEGER".to_owned()));
    }
    let mut value: i64 = 0;
    for &byte in field.content {
        value = (value << 8) | i64::from(byte);
    }
    Ok(value)
}

fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length = content.len();
    if length < 128 {
        out.push(length as u8);
    } else if length < 256 {
        out.extend_from_slice(&[0x81, length as u8]);
    } else if length < 65_536 {
        out.extend_from_slice(&[0x82, (length >> 8) as u8, length as u8]);
    } else {
        out.extend_from_slice(&[
            0x83,
            (length >> 16) as u8,
            (length >> 8) as u8,
            length as u8,
        ]);
    }
    out.extend_from_slice(content);
    out
}

fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x30, &concat(parts))
}

fn der_set(parts: &[Vec<u8>]) -> Vec<u8> {
    der_tlv(0x31, &concat(parts))
}

fn der_oid(content: &[u8]) -> Vec<u8> {
    der_tlv(0x06, content)
}

fn der_octet(content: &[u8]) -> Vec<u8> {
    der_tlv(0x04, content)
}

fn der_null() -> Vec<u8> {
    vec![0x05, 0x00]
}

fn der_integer_i64(value: i64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let mut start = 0usize;
    while start < bytes.len() - 1 {
        let b = bytes[start];
        let next = bytes[start + 1];
        if (b == 0x00 && next & 0x80 == 0) || (b == 0xff && next & 0x80 != 0) {
            start += 1;
        } else {
            break;
        }
    }
    der_tlv(0x02, &bytes[start..])
}

fn der_integer_bytes(content: &[u8]) -> Vec<u8> {
    let mut bytes = content.to_vec();
    if bytes.first().is_some_and(|byte| byte & 0x80 != 0) {
        bytes.insert(0, 0x00);
    }
    der_tlv(0x02, &bytes)
}

fn der_generalized_time(text: &str) -> Vec<u8> {
    der_tlv(0x18, text.as_bytes())
}

fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("hex"))
            .collect()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn parses_openssl_timestamp_query() {
        // openssl ts -query -data "hello" -sha256 -cert -out tsq.der
        let der = unhex(
            "30430201013031300d0609608648016503040201050004202cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824020829f98411b8e6c9140101ff",
        );
        let request = TimeStampReq::from_der(&der).expect("parse query");
        assert_eq!(request.version, 1);
        assert_eq!(
            hex(&request.message_imprint.hash_algorithm_oid),
            "608648016503040201"
        );
        assert_eq!(
            hex(&request.message_imprint.hashed_message),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert_eq!(
            request.nonce.as_deref(),
            Some(&[0x29, 0xf9, 0x84, 0x11, 0xb8, 0xe6, 0xc9, 0x14][..])
        );
        assert!(request.cert_req);
        assert_eq!(request.to_der(), der);
    }

    #[test]
    fn encodes_and_parses_request() {
        let req = TimeStampReq::sha256([0xab; 32], Some(vec![1, 2, 3, 4]), true);
        let der = req.to_der();
        let parsed = TimeStampReq::from_der(&der).expect("parse");
        assert_eq!(parsed, req);
    }

    #[test]
    fn parses_granted_response_with_tst_info() {
        let info = TstInfo {
            version: 1,
            policy_oid: OID_SHA256.to_vec(),
            message_imprint: MessageImprint {
                hash_algorithm_oid: OID_SHA256.to_vec(),
                hashed_message: vec![0x11; 32],
            },
            serial_number: vec![0x01, 0x02],
            gen_time: "20261224120000Z".to_owned(),
            nonce: Some(vec![0x09]),
            tsa: None,
        };
        let tst_der = encode_tst_info(&info);
        let resp_der = TimeStampResp::encode_granted(&tst_der);
        let resp = TimeStampResp::from_der(&resp_der).expect("parse response");
        assert_eq!(resp.status, 0);
        let token = resp.token.expect("token");
        assert_eq!(token.tst_info, info);
    }

    #[test]
    fn rejects_empty_input() {
        assert!(TimeStampReq::from_der(b"").is_err());
        assert!(TimeStampResp::from_der(b"").is_err());
        assert!(parse_tst_info(b"").is_err());
    }
}
