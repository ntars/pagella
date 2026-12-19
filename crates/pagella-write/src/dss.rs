//! PAdES Document Security Store (DSS) validation data.
//!
//! Adds certificate, CRL and OCSP streams plus a `/VRI` entry for each
//! signature field so signature validation data survives incremental updates.

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, Object, Stream};

use crate::{ObjectUpdate, WriteError, next_object_number};

/// Validation material stored in a PAdES DSS dictionary.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ValidationData {
    /// DER-encoded X.509 certificates (`/Certs`).
    pub certificates: Vec<Vec<u8>>,
    /// DER-encoded CRLs (`/CRLs`).
    pub crls: Vec<Vec<u8>>,
    /// DER-encoded OCSP responses (`/OCSPs`).
    pub ocsp: Vec<Vec<u8>>,
}

fn catalog_of(document: &Document) -> Result<(u32, Dict), WriteError> {
    let reference = document
        .trailer
        .get("Root")
        .and_then(Object::as_ref)
        .ok_or_else(|| WriteError::Invalid("catalog /Root must be indirect".to_owned()))?;
    let dict = document
        .get_object(reference.0)
        .map_err(|error| WriteError::Invalid(error.to_string()))?
        .as_dict_like()
        .cloned()
        .ok_or_else(|| WriteError::Invalid("catalog is not a dictionary".to_owned()))?;
    Ok((reference.0, dict))
}

fn signature_names(document: &Document) -> Vec<String> {
    let fields = document
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get("AcroForm").map(|value| document.resolve(value)))
        .and_then(|object| object.as_dict_like().cloned())
        .and_then(|dict| dict.get("Fields").map(|value| document.resolve(value)))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default();
    fields
        .iter()
        .filter_map(|field| document.resolve(field).as_dict_like().cloned())
        .filter(|dict| dict.get_name("FT") == Some("Sig"))
        .filter_map(|dict| {
            dict.get("T")
                .and_then(Object::as_bytes)
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        })
        .collect()
}

/// Adds validation data to the catalog's DSS dictionary.
///
/// Existing DSS entries are replaced. `/VRI` maps every signature field name
/// to the first supplied certificate, which is enough to keep the certificate
/// available for later validation passes.
pub fn add_dss(
    document: &Document,
    data: &ValidationData,
) -> Result<(Vec<ObjectUpdate>, Dict), WriteError> {
    let (catalog_number, mut catalog) = catalog_of(document)?;
    let mut next = next_object_number(document);
    let mut updates = Vec::new();

    fn stream_array(
        items: &[Vec<u8>],
        subtype: &str,
        next: &mut u32,
        updates: &mut Vec<ObjectUpdate>,
    ) -> Vec<Object> {
        items
            .iter()
            .map(|bytes| {
                let number = *next;
                *next = next.saturating_add(1);
                let mut dict = Dict::new();
                dict.insert("Type", Object::Name("DSSData".to_owned()));
                dict.insert("Subtype", Object::Name(subtype.to_owned()));
                updates.push(ObjectUpdate {
                    number,
                    generation: 0,
                    object: Object::Stream(Stream {
                        dict,
                        data: bytes.clone(),
                    }),
                });
                Object::Reference((number, 0))
            })
            .collect()
    }

    let certs = stream_array(&data.certificates, "Cert", &mut next, &mut updates);
    let crls = stream_array(&data.crls, "CRL", &mut next, &mut updates);
    let ocsp = stream_array(&data.ocsp, "OCSP", &mut next, &mut updates);

    let mut vri = Dict::new();
    if let Some(cert) = certs.first() {
        for name in signature_names(document) {
            let mut entry = Dict::new();
            entry.insert("Cert", cert.clone());
            vri.insert(name, Object::Dict(entry));
        }
    }

    let dss_number = next;
    let mut dss = Dict::new();
    dss.insert("Type", Object::Name("DSS".to_owned()));
    dss.insert("Certs", Object::Array(certs));
    dss.insert("CRLs", Object::Array(crls));
    dss.insert("OCSPs", Object::Array(ocsp));
    dss.insert("VRI", Object::Dict(vri));

    catalog.insert("DSS", Object::Reference((dss_number, 0)));
    updates.push(ObjectUpdate {
        number: dss_number,
        generation: 0,
        object: Object::Dict(dss),
    });
    updates.push(ObjectUpdate {
        number: catalog_number,
        generation: 0,
        object: Object::Dict(catalog),
    });
    Ok((updates, Dict::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Signature1) /Rect [10 10 110 30] /V 5 0 R >>",
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 1 2 3] /Contents <00> >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn adds_dss_streams_and_vri_entry() {
        let document = Document::open(signed_pdf()).expect("open pdf");
        let data = ValidationData {
            certificates: vec![b"CERT1".to_vec(), b"CERT2".to_vec()],
            crls: vec![b"CRL1".to_vec()],
            ocsp: vec![b"OCSP1".to_vec()],
        };
        let (updates, _) = add_dss(&document, &data).expect("add dss");
        let saved = crate::incremental_save(&document, &updates, &Dict::new()).expect("save");
        let reopened = Document::open(saved).expect("reopen");
        let catalog = reopened.catalog().expect("catalog");
        let dss_ref = catalog
            .get("DSS")
            .and_then(Object::as_ref)
            .expect("dss ref");
        let dss = reopened.get_object(dss_ref.0).expect("dss object");
        let dss = dss.as_dict_like().expect("dss dict");
        assert_eq!(dss.get_name("Type"), Some("DSS"));
        assert_eq!(
            dss.get("Certs")
                .and_then(Object::as_array)
                .expect("certs")
                .len(),
            2
        );
        assert_eq!(
            dss.get("CRLs")
                .and_then(Object::as_array)
                .expect("crls")
                .len(),
            1
        );
        assert_eq!(
            dss.get("OCSPs")
                .and_then(Object::as_array)
                .expect("ocsp")
                .len(),
            1
        );
        let vri = dss.get("VRI").and_then(Object::as_dict).expect("vri");
        assert!(vri.get("Signature1").is_some());
    }
}
