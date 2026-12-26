//! Chinese electronic license/certificate field extraction (K-04).
//!
//! Extracts common fields from electronic license XML or OFD text content:
//! license kind, holder name, holder ID (fake in samples), address, issuing
//! authority and validity period.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

/// Extracted license fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LicenseFields {
    /// 证照类型（营业执照 / 身份证 等）
    pub kind: String,
    /// 名称（单位名称或姓名）
    pub name: String,
    /// 统一社会信用代码 / 身份证号（合成样本为虚构）
    pub id_number: String,
    /// 住所 / 住址
    pub address: String,
    /// 发证机关
    pub authority: String,
    /// 有效期
    pub validity: String,
}

impl LicenseFields {
    /// Serializes fields as stable JSON.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "schema": "pagella.license/v1",
            "kind": self.kind,
            "name": self.name,
            "id_number": self.id_number,
            "address": self.address,
            "authority": self.authority,
            "validity": self.validity,
        })
    }
}

/// Errors returned while extracting license fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseError {
    /// Invalid XML.
    Xml(String),
    /// Invalid OFD package.
    Ofd(String),
}

impl core::fmt::Display for LicenseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Xml(message) => write!(f, "license XML error: {message}"),
            Self::Ofd(message) => write!(f, "license OFD error: {message}"),
        }
    }
}

impl std::error::Error for LicenseError {}

fn xml_field(doc: &roxmltree::Document<'_>, names: &[&str]) -> Option<String> {
    doc.descendants()
        .find(|node| node.is_element() && names.contains(&node.tag_name().name()))
        .map(|node| node.text().unwrap_or("").trim().to_owned())
}

/// Extracts license fields from a license XML document.
pub fn extract_from_xml(bytes: &[u8]) -> Result<LicenseFields, LicenseError> {
    let text = std::str::from_utf8(bytes).map_err(|e| LicenseError::Xml(e.to_string()))?;
    let doc = roxmltree::Document::parse(text).map_err(|e| LicenseError::Xml(e.to_string()))?;
    Ok(LicenseFields {
        kind: xml_field(&doc, &["Kind", "证照类型", "LicenseType"]).unwrap_or_default(),
        name: xml_field(&doc, &["Name", "名称", "HolderName", "姓名"]).unwrap_or_default(),
        id_number: xml_field(&doc, &["IdNumber", "证件号码", "UnifiedSocialCreditCode"])
            .unwrap_or_default(),
        address: xml_field(&doc, &["Address", "住址", "住所"]).unwrap_or_default(),
        authority: xml_field(&doc, &["Authority", "发证机关", "IssuingAuthority"])
            .unwrap_or_default(),
        validity: xml_field(&doc, &["Validity", "有效期"]).unwrap_or_default(),
    })
}

fn find_label_value(text: &str, labels: &[&str]) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        for label in labels {
            if let Some(rest) = trimmed.strip_prefix(label) {
                let value = rest
                    .trim_start_matches([':', '：', ' ', '\t'])
                    .trim()
                    .to_owned();
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }
    None
}

/// Extracts license fields from OFD text content.
pub fn extract_from_ofd(bytes: &[u8]) -> Result<LicenseFields, LicenseError> {
    let ir = pagella_ofd::ofd_to_ir(bytes).map_err(|e| LicenseError::Ofd(e.to_string()))?;
    let mut text = String::new();
    for page in &ir.pages {
        for block in &page.blocks {
            if let pagella_ir::BlockKind::Text(value) = &block.kind {
                text.push_str(value);
                text.push('\n');
            }
        }
    }
    let mut map: BTreeMap<&str, String> = BTreeMap::new();
    let pairs: [(&str, &[&str]); 6] = [
        ("kind", &["证照类型", "证照类型:"]),
        ("name", &["名称", "名称:", "姓名"]),
        ("id_number", &["证件号码", "证件号码:", "统一社会信用代码"]),
        ("address", &["住址", "住址:", "住所"]),
        ("authority", &["发证机关", "发证机关:"]),
        ("validity", &["有效期", "有效期:"]),
    ];
    for (key, labels) in pairs {
        if let Some(value) = find_label_value(&text, labels) {
            map.insert(key, value);
        }
    }
    Ok(LicenseFields {
        kind: map.remove("kind").unwrap_or_default(),
        name: map.remove("name").unwrap_or_default(),
        id_number: map.remove("id_number").unwrap_or_default(),
        address: map.remove("address").unwrap_or_default(),
        authority: map.remove("authority").unwrap_or_default(),
        validity: map.remove("validity").unwrap_or_default(),
    })
}

/// Auto-detects XML vs OFD and extracts license fields.
pub fn extract(bytes: &[u8]) -> Result<LicenseFields, LicenseError> {
    if bytes.starts_with(b"PK\x03\x04") {
        extract_from_ofd(bytes)
    } else {
        extract_from_xml(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_XML: &str = r#"<?xml version="1.0"?>
<License>
  <Kind>营业执照</Kind>
  <Name>示例测试有限公司</Name>
  <IdNumber>91000000MA0000000X</IdNumber>
  <Address>示例市示例区示例路1号</Address>
  <Authority>示例市市场监督管理局</Authority>
  <Validity>2026-01-01 至 2046-01-01</Validity>
</License>"#;

    #[test]
    fn extracts_xml_fields() {
        let fields = extract_from_xml(SAMPLE_XML.as_bytes()).expect("xml");
        assert_eq!(fields.kind, "营业执照");
        assert_eq!(fields.name, "示例测试有限公司");
        assert_eq!(fields.id_number, "91000000MA0000000X");
        assert_eq!(fields.address, "示例市示例区示例路1号");
        assert_eq!(fields.authority, "示例市市场监督管理局");
        assert_eq!(fields.validity, "2026-01-01 至 2046-01-01");
        assert_eq!(fields.to_json()["schema"], "pagella.license/v1");
    }

    #[test]
    fn extracts_labels_from_text() {
        let text = "证照类型：营业执照\n名称：示例\n有效期：长期\n";
        assert_eq!(
            find_label_value(text, &["证照类型", "证照类型:"]),
            Some("营业执照".to_owned())
        );
        assert_eq!(
            find_label_value(text, &["名称", "名称:"]),
            Some("示例".to_owned())
        );
        assert_eq!(find_label_value(text, &["发证机关", "发证机关:"]), None);
    }

    #[test]
    fn malformed_xml_errors() {
        assert!(extract_from_xml(b"<License>").is_err());
    }
}
