//! Chinese electronic invoice field extraction (K-04).
//!
//! Supports two input shapes:
//!   * an invoice XML document (`<Invoice><InvoiceNumber>…`);
//!   * an OFD package whose `TextObject`/`TextCode` text carries label/value
//!     pairs such as `发票号码：12345678`.
//!
//! The extracted fields cover the standard VAT e-invoice fields used by
//! 数电票/增值税电子发票: invoice number, code, issue date, buyer, seller,
//! amount, tax, total and check code.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

/// Extracted invoice fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvoiceFields {
    /// 发票号码
    pub number: String,
    /// 发票代码
    pub code: String,
    /// 开票日期
    pub date: String,
    /// 购买方名称
    pub buyer: String,
    /// 销售方名称
    pub seller: String,
    /// 金额（不含税）
    pub amount: String,
    /// 税额
    pub tax: String,
    /// 价税合计
    pub total: String,
    /// 校验码
    pub check_code: String,
}

impl InvoiceFields {
    /// Serializes fields as stable JSON.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "schema": "pagella.invoice/v1",
            "number": self.number,
            "code": self.code,
            "date": self.date,
            "buyer": self.buyer,
            "seller": self.seller,
            "amount": self.amount,
            "tax": self.tax,
            "total": self.total,
            "check_code": self.check_code,
        })
    }
}

/// Errors returned while extracting invoice fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvoiceError {
    /// The XML part is invalid.
    Xml(String),
    /// The OFD package could not be read.
    Ofd(String),
    /// A required field is missing.
    MissingField(String),
}

impl core::fmt::Display for InvoiceError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Xml(message) => write!(f, "invoice XML error: {message}"),
            Self::Ofd(message) => write!(f, "invoice OFD error: {message}"),
            Self::MissingField(field) => write!(f, "invoice field missing: {field}"),
        }
    }
}

impl std::error::Error for InvoiceError {}

fn xml_field(doc: &roxmltree::Document<'_>, names: &[&str]) -> Option<String> {
    doc.descendants()
        .find(|node| node.is_element() && names.contains(&node.tag_name().name()))
        .map(|node| node.text().unwrap_or("").trim().to_owned())
}

/// Extracts invoice fields from an invoice XML document.
pub fn extract_from_xml(bytes: &[u8]) -> Result<InvoiceFields, InvoiceError> {
    let text = std::str::from_utf8(bytes).map_err(|e| InvoiceError::Xml(e.to_string()))?;
    let doc = roxmltree::Document::parse(text).map_err(|e| InvoiceError::Xml(e.to_string()))?;
    let fields = InvoiceFields {
        number: xml_field(&doc, &["InvoiceNumber", "发票号码", "Fphm"]).unwrap_or_default(),
        code: xml_field(&doc, &["InvoiceCode", "发票代码", "Fpdm"]).unwrap_or_default(),
        date: xml_field(&doc, &["IssueDate", "开票日期", "Kprq"]).unwrap_or_default(),
        buyer: xml_field(&doc, &["BuyerName", "购买方名称", "Gmfmc"]).unwrap_or_default(),
        seller: xml_field(&doc, &["SellerName", "销售方名称", "Xsfmc"]).unwrap_or_default(),
        amount: xml_field(&doc, &["Amount", "金额", "Hjje"]).unwrap_or_default(),
        tax: xml_field(&doc, &["Tax", "税额", "Hjse"]).unwrap_or_default(),
        total: xml_field(&doc, &["Total", "价税合计", "Jshj"]).unwrap_or_default(),
        check_code: xml_field(&doc, &["CheckCode", "校验码", "Jym"]).unwrap_or_default(),
    };
    Ok(fields)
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

/// Extracts invoice fields from an OFD package's text content.
pub fn extract_from_ofd(bytes: &[u8]) -> Result<InvoiceFields, InvoiceError> {
    let ir = pagella_ofd::ofd_to_ir(bytes).map_err(|e| InvoiceError::Ofd(e.to_string()))?;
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
    let pairs: [(&str, &[&str]); 9] = [
        ("number", &["发票号码", "发票号码:"]),
        ("code", &["发票代码", "发票代码:"]),
        ("date", &["开票日期", "开票日期:"]),
        ("buyer", &["购买方名称", "购买方名称:"]),
        ("seller", &["销售方名称", "销售方名称:"]),
        ("amount", &["合计金额", "金额"]),
        ("tax", &["合计税额", "税额"]),
        ("total", &["价税合计", "价税合计:"]),
        ("check_code", &["校验码", "校验码:"]),
    ];
    for (key, labels) in pairs {
        if let Some(value) = find_label_value(&text, labels) {
            map.insert(key, value);
        }
    }
    Ok(InvoiceFields {
        number: map.remove("number").unwrap_or_default(),
        code: map.remove("code").unwrap_or_default(),
        date: map.remove("date").unwrap_or_default(),
        buyer: map.remove("buyer").unwrap_or_default(),
        seller: map.remove("seller").unwrap_or_default(),
        amount: map.remove("amount").unwrap_or_default(),
        tax: map.remove("tax").unwrap_or_default(),
        total: map.remove("total").unwrap_or_default(),
        check_code: map.remove("check_code").unwrap_or_default(),
    })
}

/// Extracts invoice fields from plain OCR/printed text containing
/// `label：value` lines (K-07 scanned invoice path).
#[must_use]
pub fn extract_from_text(text: &str) -> InvoiceFields {
    let pairs: [(&str, &[&str]); 9] = [
        ("number", &["发票号码", "发票号码:"]),
        ("code", &["发票代码", "发票代码:"]),
        ("date", &["开票日期", "开票日期:"]),
        ("buyer", &["购买方名称", "购买方名称:"]),
        ("seller", &["销售方名称", "销售方名称:"]),
        ("amount", &["合计金额", "金额"]),
        ("tax", &["合计税额", "税额"]),
        ("total", &["价税合计", "价税合计:"]),
        ("check_code", &["校验码", "校验码:"]),
    ];
    let mut map: BTreeMap<&str, String> = BTreeMap::new();
    for (key, labels) in pairs {
        if let Some(value) = find_label_value(text, labels) {
            map.insert(key, value);
        }
    }
    InvoiceFields {
        number: map.remove("number").unwrap_or_default(),
        code: map.remove("code").unwrap_or_default(),
        date: map.remove("date").unwrap_or_default(),
        buyer: map.remove("buyer").unwrap_or_default(),
        seller: map.remove("seller").unwrap_or_default(),
        amount: map.remove("amount").unwrap_or_default(),
        tax: map.remove("tax").unwrap_or_default(),
        total: map.remove("total").unwrap_or_default(),
        check_code: map.remove("check_code").unwrap_or_default(),
    }
}

/// Extracts invoice fields from XML or OFD bytes (auto-detected).
pub fn extract(bytes: &[u8]) -> Result<InvoiceFields, InvoiceError> {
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
<Invoice>
  <InvoiceNumber>25112000000012345678</InvoiceNumber>
  <InvoiceCode>011002400111</InvoiceCode>
  <IssueDate>2026-12-01</IssueDate>
  <BuyerName>示例购买方</BuyerName>
  <SellerName>示例销售方</SellerName>
  <Amount>100.00</Amount>
  <Tax>13.00</Tax>
  <Total>113.00</Total>
  <CheckCode>123456</CheckCode>
</Invoice>"#;

    #[test]
    fn extracts_xml_fields() {
        let fields = extract_from_xml(SAMPLE_XML.as_bytes()).expect("xml");
        assert_eq!(fields.number, "25112000000012345678");
        assert_eq!(fields.code, "011002400111");
        assert_eq!(fields.date, "2026-12-01");
        assert_eq!(fields.buyer, "示例购买方");
        assert_eq!(fields.seller, "示例销售方");
        assert_eq!(fields.amount, "100.00");
        assert_eq!(fields.tax, "13.00");
        assert_eq!(fields.total, "113.00");
        assert_eq!(fields.check_code, "123456");
        let json = fields.to_json();
        assert_eq!(json["schema"], "pagella.invoice/v1");
        assert_eq!(json["number"], "25112000000012345678");
    }

    #[test]
    fn extracts_fields_from_ocr_style_text() {
        let text = "发票号码：25112000000012345678\n发票代码：011002400111\n开票日期：2026-12-01\n购买方名称：示例购买方\n销售方名称：示例销售方\n金额：100.00\n税额：13.00\n价税合计：113.00\n校验码：123456\n";
        let fields = extract_from_text(text);
        assert_eq!(fields.number, "25112000000012345678");
        assert_eq!(fields.buyer, "示例购买方");
        assert_eq!(fields.total, "113.00");
        assert_eq!(fields.check_code, "123456");
    }

    #[test]
    fn extracts_label_pairs_from_text() {
        let text = "发票号码：12345678\n开票日期：2026-12-01\n购买方名称：甲方\n销售方名称：乙方\n价税合计：113.00\n";
        assert_eq!(
            find_label_value(text, &["发票号码", "发票号码:"]),
            Some("12345678".to_owned())
        );
        assert_eq!(
            find_label_value(text, &["购买方名称", "购买方名称:"]),
            Some("甲方".to_owned())
        );
        assert_eq!(find_label_value(text, &["校验码", "校验码:"]), None);
    }

    #[test]
    fn malformed_xml_errors() {
        assert!(extract_from_xml(b"<Invoice>").is_err());
    }
}
