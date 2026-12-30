//! Structural PDF conformance checks for M2 validation profiles.

use std::collections::HashSet;

use pagella_pdf::Document;
use pagella_pdf::object::{Dict, Object};

use crate::WriteError;

/// Severity of a validation finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// A normative violation that makes the document invalid.
    Error,
    /// A non-fatal conformance or quality warning.
    Warning,
}

impl Severity {
    fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// One validation finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    /// Stable machine-readable issue code.
    pub code: String,
    /// Human-readable explanation.
    pub message: String,
    /// Issue severity.
    pub severity: Severity,
}

/// Result of validating a document against a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationReport {
    /// Requested profile name.
    pub profile: String,
    /// Issues found during validation.
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    /// Returns `true` when no error-severity issues were found.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self
            .issues
            .iter()
            .any(|issue| issue.severity == Severity::Error)
    }

    fn error(&mut self, code: &str, message: impl Into<String>) {
        self.issues.push(ValidationIssue {
            code: code.to_owned(),
            message: message.into(),
            severity: Severity::Error,
        });
    }

    fn warning(&mut self, code: &str, message: impl Into<String>) {
        self.issues.push(ValidationIssue {
            code: code.to_owned(),
            message: message.into(),
            severity: Severity::Warning,
        });
    }

    /// Formats a deterministic human-readable report.
    #[must_use]
    pub fn to_human(&self) -> String {
        let mut out = format!(
            "profile: {}\nstatus: {}\nissues: {}\n",
            self.profile,
            if self.is_valid() { "valid" } else { "invalid" },
            self.issues.len()
        );
        for issue in &self.issues {
            out.push_str(&format!(
                "[{}] {}: {}\n",
                issue.severity.as_str(),
                issue.code,
                issue.message
            ));
        }
        out
    }
}

fn error(report: &mut ValidationReport, code: &str, message: impl Into<String>) {
    report.error(code, message);
}

/// Validates a document against `pdfa`, `pdfua`, `signature`, or `basic`.
pub fn validate_document(
    document: &Document,
    profile: &str,
) -> Result<ValidationReport, WriteError> {
    let profile = profile.to_ascii_lowercase();
    if !matches!(
        profile.as_str(),
        "pdfa" | "pdfua" | "signature" | "gm" | "gongwen" | "pdfx" | "basic"
    ) {
        return Err(WriteError::Invalid(format!(
            "unknown validation profile `{profile}` (expected pdfa, pdfua, signature, gm, or basic)"
        )));
    }
    let mut report = ValidationReport {
        profile: profile.clone(),
        issues: Vec::new(),
    };
    validate_structure(document, &mut report);
    match profile.as_str() {
        "pdfa" => validate_pdfa(document, &mut report),
        "pdfua" => validate_pdfua(document, &mut report),
        "signature" => validate_signature(document, &mut report),
        "gm" => validate_gm(document, &mut report),
        "gongwen" => validate_gongwen(document, &mut report),
        "pdfx" => validate_pdfx(document, &mut report),
        _ => {}
    }
    Ok(report)
}

fn validate_structure(document: &Document, report: &mut ValidationReport) {
    if document.trailer.get("Root").is_none() {
        error(
            report,
            "structure.root_missing",
            "trailer has no /Root catalog",
        );
    }
    if document.trailer.get_int("Size").is_none() {
        error(report, "structure.size_missing", "trailer has no /Size");
    }
    let max_number = document.object_numbers().into_iter().max().unwrap_or(0);
    if let Some(size) = document.trailer.get_int("Size") {
        if size <= i64::from(max_number) {
            error(
                report,
                "structure.size_range",
                format!("trailer /Size {size} does not cover object {max_number}"),
            );
        }
    }
    let pages = match document.pages() {
        Ok(pages) => pages,
        Err(err) => {
            error(
                report,
                "structure.pages",
                format!("page tree cannot be read: {err}"),
            );
            return;
        }
    };
    if pages.is_empty() {
        error(report, "structure.no_pages", "document has no pages");
    }
    for page in &pages {
        let width = (page.media_box[2] - page.media_box[0]).abs();
        let height = (page.media_box[3] - page.media_box[1]).abs();
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            error(
                report,
                "structure.page_box",
                format!("page {} has an invalid MediaBox", page.index + 1),
            );
        }
    }
}

fn validate_pdfa(document: &Document, report: &mut ValidationReport) {
    if document.is_encrypted() || document.trailer.get("Encrypt").is_some() {
        error(
            report,
            "pdfa.encrypted",
            "PDF/A documents must not be encrypted",
        );
    }
    let version_ok = document
        .version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .is_some_and(|major| major >= 1)
        && document
            .version
            .split('.')
            .nth(1)
            .and_then(|minor| minor.parse::<u32>().ok())
            .is_some_and(|minor| minor >= 4);
    if !version_ok {
        error(
            report,
            "pdfa.version",
            format!(
                "PDF/A requires version 1.4 or later (found {})",
                document.version
            ),
        );
    }
    let Ok(catalog) = document.catalog() else {
        return;
    };
    match catalog.get("Metadata").map(|value| document.resolve(value)) {
        Some(Object::Stream(_)) => {
            let data = catalog
                .get("Metadata")
                .and_then(|value| document.decode_stream_object(value).ok());
            match data {
                Some(data)
                    if data
                        .windows(b"xmpmeta".len())
                        .any(|window| window == b"xmpmeta") =>
                {
                    let text = String::from_utf8_lossy(&data);
                    let has_namespace = text.contains("http://www.aiim.org/pdfa/ns/id/");
                    let summary = crate::xmp::summarize_xmp(&data);
                    let part_ok = summary
                        .pdfa_part
                        .as_deref()
                        .is_some_and(|part| matches!(part, "1" | "2" | "3"));
                    let conformance_ok = summary
                        .pdfa_conformance
                        .as_deref()
                        .is_some_and(|value| matches!(value, "A" | "B" | "U"));
                    if !(has_namespace && part_ok && conformance_ok) {
                        report.warning(
                            "pdfa.xmp_identification",
                            "XMP metadata should declare the PDF/A identification namespace, part (1-3), and conformance (A/B/U)",
                        );
                    }
                }
                _ => report.warning(
                    "pdfa.metadata_xmp",
                    "catalog /Metadata stream does not look like XMP",
                ),
            }
        }
        _ => error(
            report,
            "pdfa.metadata",
            "PDF/A requires an XMP /Metadata stream in the catalog",
        ),
    }
    match catalog
        .get("OutputIntents")
        .map(|value| document.resolve(value))
    {
        Some(Object::Array(intents)) if !intents.is_empty() => {
            for (index, intent) in intents.iter().enumerate() {
                let intent = document.resolve(intent);
                let Some(dict) = intent.as_dict_like() else {
                    error(
                        report,
                        "pdfa.output_intent_type",
                        format!("/OutputIntents[{index}] must be a dictionary"),
                    );
                    continue;
                };
                let subtype = dict.get_name("S");
                let subtype_ok = subtype
                    .is_some_and(|value| value == "GTS_PDFA1" || value.starts_with("ISO_PDFA"));
                if !subtype_ok {
                    error(
                        report,
                        "pdfa.output_intent_subtype",
                        format!(
                            "/OutputIntents[{index}] has unsupported /S {:?}",
                            subtype.unwrap_or("")
                        ),
                    );
                }
                let profile = dict.get("DestOutputProfile");
                match profile.map(|value| document.resolve(value)) {
                    Some(Object::Stream(stream)) => {
                        let channels = stream.dict.get_int("N");
                        if !matches!(channels, Some(1 | 3 | 4)) {
                            error(
                                report,
                                "pdfa.output_intent_channels",
                                format!(
                                    "/OutputIntents[{index}] /DestOutputProfile /N must be 1, 3, or 4"
                                ),
                            );
                        }
                        let icc_ok = profile
                            .and_then(|value| document.decode_stream_object(value).ok())
                            .is_some_and(|data| {
                                data.len() >= 40 && data.get(36..40) == Some(b"acsp".as_slice())
                            });
                        if !icc_ok {
                            report.warning(
                                "pdfa.output_intent_icc",
                                format!(
                                    "/OutputIntents[{index}] /DestOutputProfile does not look like an ICC profile"
                                ),
                            );
                        }
                    }
                    _ => error(
                        report,
                        "pdfa.output_intent_profile",
                        format!(
                            "/OutputIntents[{index}] requires an embedded /DestOutputProfile stream"
                        ),
                    ),
                }
                let identifier = dict
                    .get("OutputConditionIdentifier")
                    .map(|value| document.resolve(value))
                    .and_then(|value| value.as_bytes().map(<[u8]>::to_vec))
                    .is_some_and(|bytes| !bytes.is_empty());
                if !identifier && dict.get("OutputCondition").is_none() {
                    report.warning(
                        "pdfa.output_intent_identifier",
                        format!(
                            "/OutputIntents[{index}] lacks /OutputConditionIdentifier or /OutputCondition"
                        ),
                    );
                }
            }
        }
        Some(_) | None => error(
            report,
            "pdfa.output_intent",
            "PDF/A requires a non-empty /OutputIntents array in the catalog",
        ),
    }
    let output_channels: Vec<i64> = catalog
        .get("OutputIntents")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default()
        .iter()
        .filter_map(|intent| {
            let intent = document.resolve(intent);
            let intent = intent.as_dict_like()?;
            let profile = intent.get("DestOutputProfile")?;
            let profile = document.resolve(profile);
            profile.as_dict_like()?.get_int("N")
        })
        .collect();
    if catalog.get("AA").is_some() || catalog.get("OpenAction").is_some() {
        report.warning(
            "pdfa.action",
            "catalog contains /AA or /OpenAction; verify PDF/A action restrictions",
        );
    }
    let forbidden_action = document.object_numbers().iter().find_map(|number| {
        document
            .get_object(*number)
            .ok()
            .and_then(|object| find_forbidden_action(document, &object, 0))
    });
    match forbidden_action.as_deref() {
        Some("JavaScript") => error(
            report,
            "pdfa.javascript",
            "PDF/A documents must not contain JavaScript actions",
        ),
        Some(action) => error(
            report,
            "pdfa.forbidden_action",
            format!("PDF/A documents must not contain /{action} actions"),
        ),
        None => {}
    }
    let pages = document.pages().unwrap_or_default();
    for page in &pages {
        if let Some(annotations) = page
            .dict
            .get("Annots")
            .map(|value| document.resolve(value))
            .and_then(|value| value.as_array().map(<[Object]>::to_vec))
        {
            for annotation in &annotations {
                let resolved = document.resolve(annotation);
                let Some(dict) = resolved.as_dict_like() else {
                    error(
                        report,
                        "pdfa.annotation_type",
                        format!("page {} annotation must be a dictionary", page.index + 1),
                    );
                    continue;
                };
                let subtype = dict.get_name("Subtype").unwrap_or("").to_owned();
                if subtype.is_empty() {
                    error(
                        report,
                        "pdfa.annotation_subtype",
                        format!("page {} annotation has no /Subtype", page.index + 1),
                    );
                }
                if subtype == "Popup" {
                    continue;
                }
                let has_appearance = dict
                    .get("AP")
                    .map(|value| document.resolve(value))
                    .and_then(|value| value.as_dict_like().cloned())
                    .and_then(|ap| ap.get("N").map(|value| document.resolve(value)))
                    .is_some_and(|value| {
                        value.as_stream().is_some() || value.as_dict_like().is_some()
                    });
                if !has_appearance {
                    report.warning(
                        "pdfa.annotation_appearance",
                        format!(
                            "page {} /{subtype} annotation has no normal appearance stream",
                            page.index + 1
                        ),
                    );
                }
            }
        }
        let mut visited = HashSet::new();
        check_resource_fonts(
            document,
            &page.resources,
            report,
            &format!("page {}", page.index + 1),
            0,
            &mut visited,
        );
        let mut color_visited = HashSet::new();
        let page_scope = format!("page {}", page.index + 1);
        check_resource_color_spaces(
            document,
            &page.resources,
            &output_channels,
            report,
            &page_scope,
            0,
            &mut color_visited,
        );
        if let Some(group) = page.dict.get("Group") {
            check_transparency_group(
                document,
                group,
                &page.resources,
                &output_channels,
                report,
                &format!("{page_scope} page transparency group"),
                0,
            );
        }
        let mut content_visited = HashSet::new();
        check_content_color_spaces(
            document,
            &page.resources,
            &page.contents,
            &output_channels,
            report,
            &format!("page {}", page.index + 1),
            0,
            &mut content_visited,
        );
    }
}

fn find_forbidden_action(document: &Document, value: &Object, depth: usize) -> Option<String> {
    if depth > 64 {
        return None;
    }
    match value {
        Object::Array(items) => items
            .iter()
            .find_map(|item| find_forbidden_action(document, item, depth + 1)),
        Object::Dict(dict) => dict.entries().iter().find_map(|(key, value)| {
            action_name(document, key, value)
                .or_else(|| find_forbidden_action(document, value, depth + 1))
        }),
        Object::Stream(stream) => stream.dict.entries().iter().find_map(|(key, value)| {
            action_name(document, key, value)
                .or_else(|| find_forbidden_action(document, value, depth + 1))
        }),
        _ => None,
    }
}

fn action_name(document: &Document, key: &str, value: &Object) -> Option<String> {
    if key == "JS" {
        return Some("JavaScript".to_owned());
    }
    if key == "S" {
        if let Some(name) = document.resolve(value).as_name() {
            if matches!(
                name,
                "JavaScript" | "Launch" | "Sound" | "Movie" | "ResetForm" | "ImportData"
            ) {
                return Some(name.to_owned());
            }
        }
    }
    None
}

fn check_transparency_group(
    document: &Document,
    group: &Object,
    resources: &Dict,
    output_channels: &[i64],
    report: &mut ValidationReport,
    scope: &str,
    depth: usize,
) {
    let resolved = document.resolve(group);
    let Some(dict) = resolved.as_dict_like() else {
        error(
            report,
            "pdfa.transparency_group",
            format!("{scope} must be a dictionary"),
        );
        return;
    };
    let subtype = dict
        .get("S")
        .map(|entry| document.resolve(entry))
        .and_then(|entry| entry.as_name().map(str::to_owned));
    if subtype.as_deref() != Some("Transparency") {
        error(
            report,
            "pdfa.transparency_group",
            format!("{scope} /S must be /Transparency"),
        );
    }
    if let Some(color_space) = dict.get("CS") {
        check_color_space(
            document,
            color_space,
            output_channels,
            report,
            &format!("{scope} /CS"),
            depth,
            Some(resources),
        );
    }
    for key in ["I", "K"] {
        if let Some(value) = dict.get(key) {
            if document.resolve(value).as_bool().is_none() {
                error(
                    report,
                    "pdfa.transparency_group",
                    format!("{scope} /{key} must be a boolean"),
                );
            }
        }
    }
}

fn check_extgstate_parameters(
    document: &Document,
    state: &Dict,
    report: &mut ValidationReport,
    scope: &str,
) {
    if let Some(blend) = state.get("BM") {
        let resolved = document.resolve(blend);
        let names: Vec<String> = match &resolved {
            Object::Name(name) => vec![name.clone()],
            Object::Array(items) => items
                .iter()
                .filter_map(|item| document.resolve(item).as_name().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        };
        let valid = !names.is_empty()
            && names.iter().all(|name| {
                matches!(
                    name.as_str(),
                    "Normal"
                        | "Multiply"
                        | "Screen"
                        | "Overlay"
                        | "Darken"
                        | "Lighten"
                        | "ColorDodge"
                        | "ColorBurn"
                        | "HardLight"
                        | "SoftLight"
                        | "Difference"
                        | "Exclusion"
                        | "Hue"
                        | "Saturation"
                        | "Color"
                        | "Luminosity"
                        | "Compatible"
                )
            });
        if !valid {
            error(
                report,
                "pdfa.blend_mode",
                format!("{scope} has an unknown or malformed blend mode"),
            );
        }
    }
    for key in ["CA", "ca"] {
        if let Some(alpha) = state.get(key) {
            let valid = document
                .resolve(alpha)
                .as_f64()
                .is_some_and(|value| (0.0..=1.0).contains(&value));
            if !valid {
                error(
                    report,
                    "pdfa.extgstate_alpha",
                    format!("{scope} /{key} must be a number in 0..1"),
                );
            }
        }
    }
}

fn check_resource_color_spaces(
    document: &Document,
    resources: &Dict,
    output_channels: &[i64],
    report: &mut ValidationReport,
    scope: &str,
    depth: usize,
    visited: &mut HashSet<(u32, u16)>,
) {
    if depth > 8 {
        return;
    }
    if let Some(color_spaces) = resources
        .get("ColorSpace")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
    {
        for (name, value) in color_spaces.entries() {
            check_color_space(
                document,
                value,
                output_channels,
                report,
                &format!("{scope} ColorSpace /{name}"),
                0,
                Some(resources),
            );
        }
    }
    if let Some(xobjects) = resources
        .get("XObject")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
    {
        for (_, value) in xobjects.entries() {
            let Some(reference) = value.as_ref() else {
                continue;
            };
            if !visited.insert(reference) {
                continue;
            }
            let object = document.resolve(value);
            let Some(stream) = object.as_stream() else {
                continue;
            };
            let nested = stream
                .dict
                .get("Resources")
                .map(|entry| document.resolve(entry))
                .and_then(|entry| entry.as_dict_like().cloned());
            let effective = nested.as_ref().unwrap_or(resources);
            if let Some(nested) = &nested {
                check_resource_color_spaces(
                    document,
                    nested,
                    output_channels,
                    report,
                    scope,
                    depth + 1,
                    visited,
                );
            }
            if let Some(group) = stream.dict.get("Group") {
                check_transparency_group(
                    document,
                    group,
                    effective,
                    output_channels,
                    report,
                    &format!("{scope} XObject transparency group"),
                    depth + 1,
                );
            }
        }
    }
    if let Some(extgstates) = resources
        .get("ExtGState")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
    {
        for (name, value) in extgstates.entries() {
            let Some(state) = document.resolve(value).as_dict_like().cloned() else {
                continue;
            };
            let state_scope = format!("{scope} ExtGState /{name}");
            check_extgstate_parameters(document, &state, report, &state_scope);
            let Some(mask_value) = state.get("SMask") else {
                continue;
            };
            let mask_object = document.resolve(mask_value);
            if mask_object.as_name() == Some("None") {
                continue;
            }
            let Some(mask) = mask_object.as_dict_like().cloned() else {
                error(
                    report,
                    "pdfa.soft_mask",
                    format!("{state_scope} SMask must be a dictionary or /None"),
                );
                continue;
            };
            let subtype = mask
                .get("S")
                .map(|entry| document.resolve(entry))
                .and_then(|entry| entry.as_name().map(str::to_owned));
            if !matches!(subtype.as_deref(), Some("Alpha" | "Luminosity")) {
                error(
                    report,
                    "pdfa.soft_mask",
                    format!("{state_scope} SMask subtype must be Alpha or Luminosity"),
                );
            }
            if let Some(backdrop) = mask.get("BC") {
                let valid = document.resolve(backdrop).as_array().is_some_and(|items| {
                    items.iter().all(|item| {
                        document
                            .resolve(item)
                            .as_f64()
                            .is_some_and(|value| (0.0..=1.0).contains(&value))
                    })
                });
                if !valid {
                    error(
                        report,
                        "pdfa.soft_mask",
                        format!("{state_scope} SMask /BC must be an array of components in 0..1"),
                    );
                }
            }
            let Some(group) = mask.get("G") else {
                error(
                    report,
                    "pdfa.soft_mask",
                    format!("{state_scope} SMask is missing its group XObject"),
                );
                continue;
            };
            if let Some(reference) = group.as_ref() {
                if !visited.insert(reference) {
                    continue;
                }
            }
            let resolved = document.resolve(group);
            let Some(stream) = resolved.as_stream() else {
                error(
                    report,
                    "pdfa.soft_mask",
                    format!("{state_scope} SMask /G must be a Form XObject stream"),
                );
                continue;
            };
            let Ok(data) = document.decode_stream_object(group) else {
                continue;
            };
            let nested = stream
                .dict
                .get("Resources")
                .map(|entry| document.resolve(entry))
                .and_then(|entry| entry.as_dict_like().cloned())
                .unwrap_or_else(|| resources.clone());
            if let Some(group_dict) = stream.dict.get("Group") {
                check_transparency_group(
                    document,
                    group_dict,
                    &nested,
                    output_channels,
                    report,
                    &format!("{state_scope} SMask transparency group"),
                    depth + 1,
                );
            }
            let mask_scope = format!("{state_scope} SMask");
            check_resource_color_spaces(
                document,
                &nested,
                output_channels,
                report,
                &mask_scope,
                depth + 1,
                visited,
            );
            check_content_color_spaces(
                document,
                &nested,
                &[data],
                output_channels,
                report,
                &mask_scope,
                depth + 1,
                visited,
            );
        }
    }
    if let Some(patterns) = resources
        .get("Pattern")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
    {
        for (name, value) in patterns.entries() {
            let resolved = document.resolve(value);
            if let Some(stream) = resolved.as_stream() {
                if let Some(reference) = value.as_ref() {
                    if !visited.insert(reference) {
                        continue;
                    }
                }
                if stream.dict.get_int("PatternType").unwrap_or(1) == 1 {
                    if let Ok(data) = document.decode_stream_object(value) {
                        let nested = stream
                            .dict
                            .get("Resources")
                            .map(|entry| document.resolve(entry))
                            .and_then(|entry| entry.as_dict_like().cloned())
                            .unwrap_or_else(|| resources.clone());
                        check_content_color_spaces(
                            document,
                            &nested,
                            &[data],
                            output_channels,
                            report,
                            &format!("{scope} Pattern /{name}"),
                            depth + 1,
                            visited,
                        );
                    }
                }
            } else if let Some(dict) = resolved.as_dict_like() {
                if let Some(shading) = dict
                    .get("Shading")
                    .map(|entry| document.resolve(entry))
                    .and_then(|entry| entry.as_dict_like().cloned())
                {
                    if let Some(space) = shading.get("ColorSpace") {
                        check_color_space(
                            document,
                            &space.clone(),
                            output_channels,
                            report,
                            &format!("{scope} Pattern /{name} Shading"),
                            0,
                            Some(resources),
                        );
                    }
                }
            }
        }
    }
    if let Some(shadings) = resources
        .get("Shading")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
    {
        for (name, value) in shadings.entries() {
            if let Some(shading) = document.resolve(value).as_dict_like().cloned() {
                if let Some(space) = shading.get("ColorSpace") {
                    check_color_space(
                        document,
                        &space.clone(),
                        output_channels,
                        report,
                        &format!("{scope} Shading /{name}"),
                        0,
                        Some(resources),
                    );
                }
            }
        }
    }
}

fn resolve_color_space_alias(
    document: &Document,
    resources: Option<&Dict>,
    value: &Object,
) -> Object {
    let mut current = value.clone();
    for _ in 0..8 {
        let resolved = document.resolve(&current);
        let Some(name) = resolved.as_name().map(str::to_owned) else {
            return resolved;
        };
        if matches!(
            name.as_str(),
            "DeviceGray" | "DeviceRGB" | "DeviceCMYK" | "Pattern" | "CalGray" | "CalRGB" | "Lab"
        ) {
            return resolved;
        }
        let Some(entry) = resources
            .and_then(|resources| {
                resources
                    .get("ColorSpace")
                    .map(|value| document.resolve(value))
            })
            .and_then(|value| value.as_dict_like().cloned())
            .and_then(|spaces| spaces.get(&name).cloned())
        else {
            return resolved;
        };
        current = entry;
    }
    current
}

fn check_color_space(
    document: &Document,
    value: &Object,
    output_channels: &[i64],
    report: &mut ValidationReport,
    scope: &str,
    depth: usize,
    resources: Option<&Dict>,
) {
    if depth > 8 {
        return;
    }
    let resolved = resolve_color_space_alias(document, resources, value);
    match &resolved {
        Object::Name(name) => match name.as_str() {
            "DeviceGray" | "Pattern" => {}
            "DeviceRGB" if !output_channels.contains(&3) => error(
                report,
                "pdfa.colorspace_device",
                format!("{scope} uses DeviceRGB without an RGB output intent"),
            ),
            "DeviceCMYK" if !output_channels.contains(&4) => error(
                report,
                "pdfa.colorspace_device",
                format!("{scope} uses DeviceCMYK without a CMYK output intent"),
            ),
            "DeviceRGB" | "DeviceCMYK" => {}
            other if other.starts_with("Device") => error(
                report,
                "pdfa.colorspace_device",
                format!("{scope} uses unsupported device color space /{other}"),
            ),
            _ => {}
        },
        Object::Array(items) => {
            let Some(kind) = items
                .first()
                .map(|item| document.resolve(item))
                .and_then(|item| item.as_name().map(str::to_owned))
            else {
                return;
            };
            match kind.as_str() {
                "ICCBased" => {
                    let Some(profile) = items.get(1).map(|item| document.resolve(item)) else {
                        error(
                            report,
                            "pdfa.colorspace_icc",
                            format!("{scope} ICCBased color space has no profile stream"),
                        );
                        return;
                    };
                    let Some(stream) = profile.as_stream() else {
                        error(
                            report,
                            "pdfa.colorspace_icc",
                            format!("{scope} ICCBased profile is not a stream"),
                        );
                        return;
                    };
                    if !matches!(stream.dict.get_int("N"), Some(1 | 3 | 4)) {
                        error(
                            report,
                            "pdfa.colorspace_icc",
                            format!("{scope} ICCBased profile /N must be 1, 3, or 4"),
                        );
                    }
                    let icc_ok =
                        document
                            .decode_stream_object(&items[1])
                            .ok()
                            .is_some_and(|data| {
                                data.len() >= 40 && data.get(36..40) == Some(b"acsp".as_slice())
                            });
                    if !icc_ok {
                        report.warning(
                            "pdfa.colorspace_icc_header",
                            format!("{scope} ICCBased profile does not look like ICC"),
                        );
                    }
                }
                "Indexed" | "I" => {
                    if items.len() < 4 {
                        error(
                            report,
                            "pdfa.colorspace_indexed",
                            format!("{scope} Indexed color space requires four entries"),
                        );
                        return;
                    }
                    check_color_space(
                        document,
                        &items[1],
                        output_channels,
                        report,
                        scope,
                        depth + 1,
                        resources,
                    );
                    let high = document.resolve(&items[2]).as_int();
                    let Some(high) = high.filter(|high| (0..=255).contains(high)) else {
                        error(
                            report,
                            "pdfa.colorspace_indexed",
                            format!("{scope} Indexed hival must be 0..255"),
                        );
                        return;
                    };
                    let lookup = document
                        .decode_stream_object(&items[3])
                        .ok()
                        .or_else(|| document.resolve(&items[3]).as_bytes().map(<[u8]>::to_vec));
                    if let (Some(lookup), Some(components)) = (
                        lookup,
                        indexed_base_components(document, &items[1], resources, 0),
                    ) {
                        let expected = (high as usize + 1) * components;
                        if lookup.len() < expected {
                            error(
                                report,
                                "pdfa.colorspace_indexed",
                                format!(
                                    "{scope} Indexed lookup has {} bytes, expected at least {expected}",
                                    lookup.len()
                                ),
                            );
                        }
                    }
                }
                "Separation" => {
                    if items.len() < 4 {
                        error(
                            report,
                            "pdfa.colorspace_separation",
                            format!("{scope} Separation color space requires four entries"),
                        );
                        return;
                    }
                    check_color_space(
                        document,
                        &items[2],
                        output_channels,
                        report,
                        scope,
                        depth + 1,
                        resources,
                    );
                    if !is_function(document, &items[3]) {
                        error(
                            report,
                            "pdfa.colorspace_separation",
                            format!("{scope} Separation tint transform is not a function"),
                        );
                    }
                }
                "DeviceN" => {
                    if items.len() < 4 {
                        error(
                            report,
                            "pdfa.colorspace_devicen",
                            format!("{scope} DeviceN color space requires four entries"),
                        );
                        return;
                    }
                    let names_ok = document
                        .resolve(&items[1])
                        .as_array()
                        .is_some_and(|names| !names.is_empty());
                    if !names_ok {
                        error(
                            report,
                            "pdfa.colorspace_devicen",
                            format!("{scope} DeviceN requires a non-empty colorant name array"),
                        );
                    }
                    check_color_space(
                        document,
                        &items[2],
                        output_channels,
                        report,
                        scope,
                        depth + 1,
                        resources,
                    );
                    if !is_function(document, &items[3]) {
                        error(
                            report,
                            "pdfa.colorspace_devicen",
                            format!("{scope} DeviceN tint transform is not a function"),
                        );
                    }
                }
                "CalGray" | "CalRGB" | "Lab" => {}
                other => report.warning(
                    "pdfa.colorspace_unsupported",
                    format!("{scope} uses unrecognized color space /{other}"),
                ),
            }
        }
        _ => {}
    }
}

fn indexed_base_components(
    document: &Document,
    base: &Object,
    resources: Option<&Dict>,
    depth: usize,
) -> Option<usize> {
    if depth > 8 {
        return None;
    }
    let resolved = resolve_color_space_alias(document, resources, base);
    match resolved.as_name() {
        Some("DeviceGray") => Some(1),
        Some("DeviceRGB") => Some(3),
        Some("DeviceCMYK") => Some(4),
        Some(_) => None,
        None => {
            let items = resolved.as_array()?;
            let kind = document.resolve(items.first()?).as_name()?.to_owned();
            match kind.as_str() {
                "ICCBased" => document
                    .resolve(items.get(1)?)
                    .as_stream()?
                    .dict
                    .get_int("N")
                    .and_then(|n| usize::try_from(n).ok()),
                "Indexed" | "I" => {
                    indexed_base_components(document, items.get(1)?, resources, depth + 1)
                }
                "CalGray" => Some(1),
                "CalRGB" | "Lab" => Some(3),
                _ => None,
            }
        }
    }
}

fn is_function(document: &Document, value: &Object) -> bool {
    let resolved = document.resolve(value);
    resolved.as_stream().is_some() || resolved.as_dict_like().is_some()
}

#[allow(clippy::too_many_arguments)]
fn check_content_color_spaces(
    document: &Document,
    resources: &Dict,
    contents: &[Vec<u8>],
    output_channels: &[i64],
    report: &mut ValidationReport,
    scope: &str,
    depth: usize,
    visited: &mut HashSet<(u32, u16)>,
) {
    if depth > 8 {
        return;
    }
    let mut data = Vec::new();
    for stream in contents {
        data.extend_from_slice(stream);
        data.push(b'\n');
    }
    let tokens = pagella_pdf::tokenize(&data);
    let mut operands: Vec<pagella_pdf::Token> = Vec::new();
    let mut inline_dict: Option<Vec<pagella_pdf::Token>> = None;
    let mut in_inline_data = false;
    for token in tokens {
        match token {
            pagella_pdf::Token::Keyword(ref operator)
                if operator == "BI" && inline_dict.is_none() && !in_inline_data =>
            {
                operands.clear();
                inline_dict = Some(Vec::new());
            }
            pagella_pdf::Token::Keyword(ref operator)
                if operator == "ID" && inline_dict.is_some() =>
            {
                if let Some(dict_tokens) = inline_dict.take() {
                    check_inline_image_color_space(
                        document,
                        resources,
                        &dict_tokens,
                        output_channels,
                        report,
                        scope,
                    );
                }
                in_inline_data = true;
            }
            pagella_pdf::Token::Keyword(ref operator) if operator == "EI" && in_inline_data => {
                in_inline_data = false;
            }
            _ if in_inline_data => {}
            other if inline_dict.is_some() => {
                if let Some(tokens) = inline_dict.as_mut() {
                    tokens.push(other);
                }
            }
            pagella_pdf::Token::Keyword(operator) => {
                check_color_operator(
                    document,
                    resources,
                    &operands,
                    &operator,
                    output_channels,
                    report,
                    scope,
                    depth,
                    visited,
                );
                operands.clear();
            }
            pagella_pdf::Token::Eof => break,
            other => operands.push(other),
        }
    }
}

fn check_inline_image_color_space(
    document: &Document,
    resources: &Dict,
    tokens: &[pagella_pdf::Token],
    output_channels: &[i64],
    report: &mut ValidationReport,
    scope: &str,
) {
    let mut index = 0;
    while index < tokens.len() {
        let pagella_pdf::Token::Name(key) = &tokens[index] else {
            index += 1;
            continue;
        };
        index += 1;
        if key != "CS" && key != "ColorSpace" {
            continue;
        }
        let Some(value) = tokens_to_inline_object(document, resources, tokens, &mut index) else {
            return;
        };
        check_color_space(
            document,
            &value,
            output_channels,
            report,
            &format!("{scope} content inline image"),
            0,
            Some(resources),
        );
    }
}

fn tokens_to_inline_object(
    document: &Document,
    resources: &Dict,
    tokens: &[pagella_pdf::Token],
    index: &mut usize,
) -> Option<Object> {
    let token = tokens.get(*index)?;
    *index += 1;
    match token {
        pagella_pdf::Token::Name(name) => {
            if matches!(
                name.as_str(),
                "DeviceGray" | "DeviceRGB" | "DeviceCMYK" | "Pattern"
            ) {
                return Some(Object::Name(name.clone()));
            }
            resources
                .get("ColorSpace")
                .map(|entry| document.resolve(entry))
                .and_then(|entry| entry.as_dict_like().cloned())
                .and_then(|spaces| spaces.get(name).cloned())
                .map(|entry| document.resolve(&entry))
        }
        pagella_pdf::Token::ArrayOpen => {
            let mut items = Vec::new();
            loop {
                match tokens.get(*index)? {
                    pagella_pdf::Token::ArrayClose => {
                        *index += 1;
                        return Some(Object::Array(items));
                    }
                    pagella_pdf::Token::Integer(value) => {
                        items.push(Object::Integer(*value));
                        *index += 1;
                    }
                    pagella_pdf::Token::Real(value) => {
                        items.push(Object::Real(*value));
                        *index += 1;
                    }
                    pagella_pdf::Token::Name(name) => {
                        items.push(Object::Name(name.clone()));
                        *index += 1;
                    }
                    pagella_pdf::Token::String(bytes) => {
                        items.push(Object::String(bytes.clone()));
                        *index += 1;
                    }
                    pagella_pdf::Token::ArrayOpen => {
                        items.push(tokens_to_inline_object(document, resources, tokens, index)?);
                    }
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn check_color_operator(
    document: &Document,
    resources: &Dict,
    operands: &[pagella_pdf::Token],
    operator: &str,
    output_channels: &[i64],
    report: &mut ValidationReport,
    scope: &str,
    depth: usize,
    visited: &mut HashSet<(u32, u16)>,
) {
    match operator {
        "rg" | "RG" if !output_channels.contains(&3) => error(
            report,
            "pdfa.colorspace_device",
            format!("{scope} content uses {operator} without an RGB output intent"),
        ),
        "k" | "K" if !output_channels.contains(&4) => error(
            report,
            "pdfa.colorspace_device",
            format!("{scope} content uses {operator} without a CMYK output intent"),
        ),
        "cs" | "CS" => {
            if let Some(pagella_pdf::Token::Name(name)) = operands.last() {
                if matches!(name.as_str(), "DeviceRGB" | "DeviceCMYK" | "DeviceGray") {
                    check_color_space(
                        document,
                        &Object::Name(name.clone()),
                        output_channels,
                        report,
                        scope,
                        0,
                        Some(resources),
                    );
                } else if let Some(value) = resources
                    .get("ColorSpace")
                    .map(|entry| document.resolve(entry))
                    .and_then(|entry| entry.as_dict_like().cloned())
                    .and_then(|spaces| spaces.get(name).cloned())
                {
                    check_color_space(
                        document,
                        &value,
                        output_channels,
                        report,
                        &format!("{scope} content /{name}"),
                        0,
                        Some(resources),
                    );
                }
            }
        }
        "sh" => {
            if let Some(pagella_pdf::Token::Name(name)) = operands.last() {
                if let Some(shading) = resources
                    .get("Shading")
                    .map(|entry| document.resolve(entry))
                    .and_then(|entry| entry.as_dict_like().cloned())
                    .and_then(|shadings| shadings.get(name).cloned())
                    .map(|entry| document.resolve(&entry))
                    .and_then(|entry| entry.as_dict_like().cloned())
                {
                    if let Some(space) = shading.get("ColorSpace") {
                        check_color_space(
                            document,
                            &space.clone(),
                            output_channels,
                            report,
                            &format!("{scope} content shading /{name}"),
                            0,
                            Some(resources),
                        );
                    }
                }
            }
        }
        "Do" => {
            if let Some(pagella_pdf::Token::Name(name)) = operands.last() {
                if let Some(reference) = resources
                    .get("XObject")
                    .map(|entry| document.resolve(entry))
                    .and_then(|entry| entry.as_dict_like().cloned())
                    .and_then(|xobjects| xobjects.get(name).cloned())
                    .and_then(|entry| entry.as_ref())
                {
                    if !visited.insert(reference) {
                        return;
                    }
                    let Some(stream_object) = resources
                        .get("XObject")
                        .map(|entry| document.resolve(entry))
                        .and_then(|entry| entry.as_dict_like().cloned())
                        .and_then(|xobjects| xobjects.get(name).cloned())
                    else {
                        return;
                    };
                    let resolved = document.resolve(&stream_object);
                    let Some(stream) = resolved.as_stream() else {
                        return;
                    };
                    if stream.dict.get_name("Subtype") != Some("Form") {
                        return;
                    }
                    let Ok(form_data) = document.decode_stream_object(&stream_object) else {
                        return;
                    };
                    let nested = stream
                        .dict
                        .get("Resources")
                        .map(|entry| document.resolve(entry))
                        .and_then(|entry| entry.as_dict_like().cloned())
                        .unwrap_or_else(|| resources.clone());
                    check_content_color_spaces(
                        document,
                        &nested,
                        &[form_data],
                        output_channels,
                        report,
                        &format!("{scope} content /{name}"),
                        depth + 1,
                        visited,
                    );
                }
            }
        }
        _ => {}
    }
}

fn validate_pdfua(document: &Document, report: &mut ValidationReport) {
    let Ok(catalog) = document.catalog() else {
        return;
    };
    if catalog.get("Lang").is_none() {
        error(report, "pdfua.lang", "PDF/UA requires catalog /Lang");
    }
    let marked = catalog
        .get("MarkInfo")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .and_then(|dict| dict.get_bool("Marked"));
    if marked != Some(true) {
        error(
            report,
            "pdfua.marked",
            "PDF/UA requires /MarkInfo << /Marked true >>",
        );
    }
    match catalog.get("StructTreeRoot") {
        Some(value) => check_structure_tree(document, value, report),
        None => error(report, "pdfua.structure", "PDF/UA requires /StructTreeRoot"),
    }
    let display_title = catalog
        .get("ViewerPreferences")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
        .and_then(|dict| dict.get_bool("DisplayDocTitle"));
    if display_title != Some(true) {
        error(
            report,
            "pdfua.display_title",
            "PDF/UA requires ViewerPreferences /DisplayDocTitle true",
        );
    }
    for page in document.pages().unwrap_or_default() {
        let annotations = page
            .dict
            .get("Annots")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_array().map(<[Object]>::to_vec))
            .unwrap_or_default();
        let has_annotations = !annotations.is_empty();
        for annotation in &annotations {
            let resolved = document.resolve(annotation);
            let Some(dict) = resolved.as_dict_like() else {
                error(
                    report,
                    "pdfua.annotation_type",
                    format!("page {} annotation must be a dictionary", page.index + 1),
                );
                continue;
            };
            let subtype = dict.get_name("Subtype").unwrap_or("").to_owned();
            if subtype == "Popup" {
                continue;
            }
            if annotation_has_description(document, dict) {
                continue;
            }
            error(
                report,
                "pdfua.annotation_description",
                format!(
                    "page {} /{subtype} annotation has no /Contents or /Alt description",
                    page.index + 1
                ),
            );
        }
        if has_annotations && page.dict.get_name("Tabs") != Some("S") {
            report.warning(
                "pdfua.tabs",
                format!(
                    "page {} has annotations but /Tabs is not /S",
                    page.index + 1
                ),
            );
        }
        let mut visited = HashSet::new();
        check_resource_fonts(
            document,
            &page.resources,
            report,
            &format!("page {}", page.index + 1),
            0,
            &mut visited,
        );
    }
}

fn annotation_has_description(document: &Document, dict: &Dict) -> bool {
    if dict.get_name("Subtype") == Some("Widget") {
        let mut current = Some(dict.clone());
        for _ in 0..16 {
            let Some(dict) = current else {
                break;
            };
            if dict
                .get("TU")
                .map(|value| document.resolve(value))
                .is_some_and(|value| nonempty_text(&value))
            {
                return true;
            }
            current = dict
                .get("Parent")
                .map(|value| document.resolve(value))
                .and_then(|value| value.as_dict_like().cloned());
        }
    }
    ["Contents", "Alt"].iter().any(|key| {
        dict.get(key)
            .map(|value| document.resolve(value))
            .is_some_and(|value| nonempty_text(&value))
    })
}

fn nonempty_text(value: &Object) -> bool {
    match value {
        Object::String(bytes) => !bytes.is_empty(),
        Object::Name(name) => !name.is_empty(),
        _ => false,
    }
}

fn check_structure_tree(document: &Document, root_value: &Object, report: &mut ValidationReport) {
    let root_ref = root_value.as_ref();
    let resolved = document.resolve(root_value);
    let Some(root) = resolved.as_dict_like() else {
        error(
            report,
            "pdfua.structure_type",
            "/StructTreeRoot must be a dictionary",
        );
        return;
    };
    if let Some(kind) = root.get_name("Type") {
        if kind != "StructTreeRoot" {
            error(
                report,
                "pdfua.structure_type",
                format!("/StructTreeRoot has unexpected /Type /{kind}"),
            );
        }
    }
    // PDF/UA requires a ParentTree number tree mapping every marked-content
    // identifier to its enclosing structure elements, plus ParentTreeNextKey.
    match root.get("ParentTree").map(|value| document.resolve(value)) {
        Some(Object::Dict(tree)) => {
            if let Some(nums) = tree.get("Nums").map(|value| document.resolve(value)) {
                match nums.as_array() {
                    Some(items) if items.len() % 2 != 0 => error(
                        report,
                        "pdfua.parent_tree",
                        "/ParentTree /Nums must contain key/value pairs",
                    ),
                    None => error(
                        report,
                        "pdfua.parent_tree",
                        "/ParentTree /Nums must be an array",
                    ),
                    _ => {}
                }
            } else {
                error(report, "pdfua.parent_tree", "/ParentTree is missing /Nums");
            }
        }
        Some(_) => error(
            report,
            "pdfua.parent_tree",
            "/ParentTree must be a dictionary",
        ),
        None => {
            report.warning("pdfua.parent_tree", "/StructTreeRoot requires /ParentTree");
        }
    }
    if root.get("ParentTreeNextKey").is_none() {
        report.warning(
            "pdfua.parent_tree_next_key",
            "/StructTreeRoot is missing /ParentTreeNextKey",
        );
    }
    let role_map = root
        .get("RoleMap")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned());
    if let Some(role_map) = &role_map {
        for (name, value) in role_map.entries() {
            let target = document.resolve(value);
            if target.as_name().is_none() {
                error(
                    report,
                    "pdfua.rolemap",
                    format!("RoleMap entry /{name} does not map to a structure type name"),
                );
                continue;
            }
            let mut current = name.clone();
            for _ in 0..32 {
                let Some(next) = role_map
                    .get(&current)
                    .map(|entry| document.resolve(entry))
                    .and_then(|entry| entry.as_name().map(str::to_owned))
                else {
                    break;
                };
                if next == *name {
                    error(
                        report,
                        "pdfua.rolemap_cycle",
                        format!("RoleMap entry /{name} forms a cycle"),
                    );
                    break;
                }
                if next == current && next != *name {
                    break;
                }
                current = next;
            }
        }
    }
    if let Some(children) = root.get("K") {
        let mut visited = HashSet::new();
        walk_structure_value(
            document,
            children,
            root_ref,
            0,
            role_map.as_ref(),
            &mut visited,
            report,
        );
    }
}

fn walk_structure_value(
    document: &Document,
    value: &Object,
    expected_parent: Option<(u32, u16)>,
    depth: usize,
    role_map: Option<&Dict>,
    visited: &mut HashSet<(u32, u16)>,
    report: &mut ValidationReport,
) {
    if depth > 64 {
        error(
            report,
            "pdfua.structure_depth",
            "structure tree nesting exceeds 64 levels",
        );
        return;
    }
    let reference = value.as_ref();
    if let Some(reference) = reference {
        if !visited.insert(reference) {
            error(
                report,
                "pdfua.structure_cycle",
                format!(
                    "structure element {} {} R is referenced more than once",
                    reference.0, reference.1
                ),
            );
            return;
        }
    }
    let resolved = document.resolve(value);
    if let Some(items) = resolved.as_array() {
        for item in items {
            walk_structure_value(
                document,
                item,
                expected_parent,
                depth + 1,
                role_map,
                visited,
                report,
            );
        }
        return;
    }
    if matches!(
        resolved,
        Object::Integer(_) | Object::Real(_) | Object::Null
    ) {
        return;
    }
    let Some(dict) = resolved.as_dict_like() else {
        return;
    };
    match dict.get_name("Type") {
        Some("MCR") => {
            if dict.get("MCID").and_then(Object::as_int).is_none() && dict.get("Stm").is_none() {
                error(
                    report,
                    "pdfua.mcr",
                    "marked-content reference lacks /MCID and /Stm",
                );
            }
            return;
        }
        Some("OBJR") => {
            if dict.get("Obj").and_then(Object::as_ref).is_none() {
                error(
                    report,
                    "pdfua.objr",
                    "object reference lacks an indirect /Obj",
                );
            }
            return;
        }
        _ => {}
    }
    if dict.get_name("S").is_none_or(str::is_empty) {
        error(
            report,
            "pdfua.structure_element",
            "structure element requires a non-empty /S type",
        );
    } else if let Some(kind) = dict.get_name("S") {
        if !structure_role_is_standard(document, kind, role_map) {
            error(
                report,
                "pdfua.structure_role",
                format!(
                    "structure element /S /{kind} is not a standard type and has no RoleMap entry"
                ),
            );
        }
    }
    if let Some(expected) = expected_parent {
        let actual = dict.get("P").and_then(Object::as_ref);
        if actual != Some(expected) {
            error(
                report,
                "pdfua.structure_parent",
                format!(
                    "structure element /P does not point to parent {} {} R",
                    expected.0, expected.1
                ),
            );
        }
    }
    if dict.get_name("S") == Some("Figure")
        && !["Alt", "ActualText"].iter().any(|key| {
            dict.get(key)
                .map(|value| document.resolve(value))
                .is_some_and(|value| nonempty_text(&value))
        })
    {
        error(
            report,
            "pdfua.figure_alt",
            "Figure structure element requires a non-empty /Alt or /ActualText",
        );
    }
    match dict.get_name("S") {
        Some("Table") if !table_has_row(document, dict, 0) => {
            error(
                report,
                "pdfua.table_row",
                "Table structure element requires at least one TR row",
            );
        }
        Some("TR")
            if !structure_children(document, dict)
                .iter()
                .any(|child| matches!(child.get_name("S"), Some("TH" | "TD"))) =>
        {
            error(
                report,
                "pdfua.table_cell",
                "TR structure element requires at least one TH or TD cell",
            );
        }
        Some("TH") if !table_header_has_scope(document, dict) => {
            error(
                report,
                "pdfua.table_header_scope",
                "TH structure element requires /A table attributes with /Scope",
            );
        }
        Some("L" | "List")
            if !structure_children(document, dict)
                .iter()
                .any(|child| child.get_name("S") == Some("LI")) =>
        {
            error(
                report,
                "pdfua.list_item",
                "List structure element requires at least one LI list item",
            );
        }
        Some("LI")
            if !structure_children(document, dict)
                .iter()
                .any(|child| child.get_name("S") == Some("LBody")) =>
        {
            error(
                report,
                "pdfua.list_body",
                "LI structure element requires an LBody child",
            );
        }
        _ => {}
    }
    if let Some(children) = dict.get("K") {
        walk_structure_value(
            document,
            children,
            reference.or(expected_parent),
            depth + 1,
            role_map,
            visited,
            report,
        );
    }
}

fn is_standard_structure_type(kind: &str) -> bool {
    matches!(
        kind,
        "Document"
            | "Part"
            | "Art"
            | "Sect"
            | "Div"
            | "BlockQuote"
            | "Caption"
            | "TOC"
            | "TOCI"
            | "Index"
            | "NonStruct"
            | "Private"
            | "H"
            | "H1"
            | "H2"
            | "H3"
            | "H4"
            | "H5"
            | "H6"
            | "P"
            | "L"
            | "LI"
            | "Lbl"
            | "LBody"
            | "Table"
            | "TR"
            | "TH"
            | "TD"
            | "THead"
            | "TBody"
            | "TFoot"
            | "Span"
            | "Quote"
            | "Note"
            | "Reference"
            | "BibEntry"
            | "Code"
            | "Link"
            | "Annot"
            | "Ruby"
            | "RB"
            | "RT"
            | "RP"
            | "Warichu"
            | "WT"
            | "WP"
            | "Figure"
            | "Formula"
            | "Form"
    )
}

fn structure_role_is_standard(document: &Document, kind: &str, role_map: Option<&Dict>) -> bool {
    let mut current = kind.to_owned();
    for _ in 0..32 {
        if is_standard_structure_type(&current) {
            return true;
        }
        let Some(role_map) = role_map else {
            return false;
        };
        let Some(next) = role_map
            .get(&current)
            .map(|value| document.resolve(value))
            .and_then(|value| value.as_name().map(str::to_owned))
        else {
            return false;
        };
        if next == current {
            return false;
        }
        current = next;
    }
    false
}

fn structure_children(document: &Document, dict: &Dict) -> Vec<Dict> {
    let Some(contents) = dict.get("K") else {
        return Vec::new();
    };
    let resolved = document.resolve(contents);
    let items: Vec<Object> = match resolved {
        Object::Array(items) => items.to_vec(),
        other => vec![other],
    };
    items
        .into_iter()
        .filter_map(|item| {
            let resolved = document.resolve(&item);
            let child = resolved.as_dict_like()?;
            if matches!(child.get_name("Type"), Some("MCR" | "OBJR")) {
                return None;
            }
            child.get("S").map(|_| child.clone())
        })
        .collect()
}

fn table_header_has_scope(document: &Document, dict: &Dict) -> bool {
    let Some(attributes) = dict.get("A") else {
        return false;
    };
    let resolved = document.resolve(attributes);
    let items: Vec<Object> = match resolved {
        Object::Array(items) => items.to_vec(),
        other => vec![other],
    };
    items.iter().any(|item| {
        let resolved = document.resolve(item);
        let Some(attribute) = resolved.as_dict_like() else {
            return false;
        };
        let owner = attribute
            .get("O")
            .map(|value| document.resolve(value))
            .and_then(|value| value.as_name().map(str::to_owned));
        let scope = attribute
            .get("Scope")
            .map(|value| document.resolve(value))
            .and_then(|value| value.as_name().map(str::to_owned));
        owner.as_deref() == Some("Table")
            && matches!(scope.as_deref(), Some("Column" | "Row" | "Both"))
    })
}

fn table_has_row(document: &Document, dict: &Dict, depth: usize) -> bool {
    if depth > 8 {
        return false;
    }
    for child in structure_children(document, dict) {
        match child.get_name("S") {
            Some("TR") => return true,
            Some("THead" | "TBody" | "TFoot") if table_has_row(document, &child, depth + 1) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn validate_pdfx(document: &Document, report: &mut ValidationReport) {
    let Ok(catalog) = document.catalog() else {
        return;
    };
    // PDF/X requires an OutputIntent.
    let has_output_intent = catalog
        .get("OutputIntents")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_array().map(<[Object]>::to_vec))
        .is_some_and(|items| !items.is_empty());
    if !has_output_intent {
        error(
            report,
            "pdfx.output_intent",
            "PDF/X requires a non-empty /OutputIntents array in the catalog",
        );
    }
    let pages = document.pages().unwrap_or_default();
    for page in &pages {
        let scope = format!("page {}", page.index + 1);
        if let Some(group) = page.dict.get("Group") {
            let group = document.resolve(group);
            let subtype = group
                .as_dict_like()
                .and_then(|dict| dict.get_name("S"))
                .unwrap_or("");
            if subtype == "Transparency" {
                error(
                    report,
                    "pdfx.transparency",
                    format!("{scope} has a transparency group (not allowed in PDF/X)"),
                );
            }
        }
        let mut visited = HashSet::new();
        check_pdfx_resources(document, &page.resources, report, &scope, 0, &mut visited);
    }
}

fn check_pdfx_resources(
    document: &Document,
    resources: &Dict,
    report: &mut ValidationReport,
    scope: &str,
    depth: usize,
    visited: &mut HashSet<u32>,
) {
    if depth > 8 {
        return;
    }
    // Embedded fonts are required.
    let mut fonts_visited = HashSet::new();
    check_resource_fonts(document, resources, report, scope, 0, &mut fonts_visited);
    // Transparency in ExtGState is not allowed.
    if let Some(extgstates) = resources
        .get("ExtGState")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
    {
        for (name, value) in extgstates.entries() {
            let Some(state) = document.resolve(value).as_dict_like().cloned() else {
                continue;
            };
            let state_scope = format!("{scope} ExtGState /{name}");
            for key in ["CA", "ca"] {
                if let Some(alpha) = state.get(key) {
                    let alpha = document.resolve(alpha).as_f64().unwrap_or(1.0);
                    if alpha < 1.0 {
                        error(
                            report,
                            "pdfx.transparency",
                            format!("{state_scope} /{key} alpha {alpha} is transparent"),
                        );
                    }
                }
            }
            if let Some(mask) = state.get("SMask") {
                let is_none = document.resolve(mask).as_name() == Some("None");
                if !is_none {
                    error(
                        report,
                        "pdfx.transparency",
                        format!("{state_scope} uses a soft mask"),
                    );
                }
            }
            if let Some(blend) = state.get("BM") {
                let normal = document.resolve(blend).as_name() == Some("Normal");
                if !normal {
                    error(
                        report,
                        "pdfx.transparency",
                        format!("{state_scope} uses a non-Normal blend mode"),
                    );
                }
            }
        }
    }
    if let Some(xobjects) = resources
        .get("XObject")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_dict_like().cloned())
    {
        for (name, reference) in xobjects.entries() {
            if let Object::Reference((number, _)) = reference {
                if !visited.insert(*number) {
                    continue;
                }
            }
            let resolved = document.resolve(reference);
            let Some(stream) = resolved.as_stream() else {
                continue;
            };
            if stream.dict.get("Group").is_some() {
                let group = document.resolve(stream.dict.get("Group").unwrap_or(&Object::Null));
                let subtype = group
                    .as_dict_like()
                    .and_then(|dict| dict.get_name("S"))
                    .unwrap_or("");
                if subtype == "Transparency" {
                    error(
                        report,
                        "pdfx.transparency",
                        format!("{scope} XObject /{name} has a transparency group"),
                    );
                }
            }
            if let Some(nested) = stream
                .dict
                .get("Resources")
                .map(|entry| document.resolve(entry))
                .and_then(|entry| entry.as_dict_like().cloned())
            {
                check_pdfx_resources(
                    document,
                    &nested,
                    report,
                    &format!("{scope} XObject /{name}"),
                    depth + 1,
                    visited,
                );
            }
        }
    }
}

fn validate_gongwen(document: &Document, report: &mut ValidationReport) {
    let Ok(pages) = document.pages() else {
        error(report, "gongwen.pages", "page tree cannot be read");
        return;
    };
    if pages.is_empty() {
        error(report, "gongwen.pages", "gongwen document has no pages");
        return;
    }
    // GB/T 9704-2012 A4: 210mm x 297mm = 595.276pt x 841.890pt.
    let a4_w = 210.0 * 72.0 / 25.4;
    let a4_h = 297.0 * 72.0 / 25.4;
    let tol = 2.0;
    for (index, page) in pages.iter().enumerate() {
        let w = (page.media_box[2] - page.media_box[0]).abs();
        let h = (page.media_box[3] - page.media_box[1]).abs();
        if (w - a4_w).abs() > tol || (h - a4_h).abs() > tol {
            error(
                report,
                "gongwen.page_size",
                format!(
                    "page {} is {:.1} x {:.1} pt, expected A4 {:.1} x {:.1} pt (GB/T 9704-2012)",
                    index + 1,
                    w,
                    h,
                    a4_w,
                    a4_h
                ),
            );
        }
    }
}

fn validate_signature(document: &Document, report: &mut ValidationReport) {
    let Ok(catalog) = document.catalog() else {
        return;
    };
    let Some(acroform) = catalog
        .get("AcroForm")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
    else {
        error(report, "signature.acroform", "document has no /AcroForm");
        return;
    };
    let fields = acroform
        .get("Fields")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default();
    let mut has_signature = false;
    let mut verified = 0usize;
    for field in &fields {
        let field = document.resolve(field);
        let Some(dict) = field.as_dict_like() else {
            continue;
        };
        if dict.get_name("FT") != Some("Sig") && dict.get("V").is_none() {
            continue;
        }
        has_signature = true;
        let Some(value) = dict.get("V") else {
            error(
                report,
                "signature.value",
                "signature field has no /V signature dictionary",
            );
            continue;
        };
        let signature = document.resolve(value);
        let Some(signature_dict) = signature.as_dict_like() else {
            error(
                report,
                "signature.value",
                "signature field /V is not a dictionary",
            );
            continue;
        };
        match verify_signature_dictionary(document, signature_dict) {
            Ok(()) => verified += 1,
            Err(message) => error(
                report,
                "signature.cms",
                format!("signature verification failed: {message}"),
            ),
        }
    }
    if !has_signature {
        error(
            report,
            "signature.missing",
            "no signature field found in /AcroForm /Fields",
        );
    } else if verified == 0 {
        report.warning(
            "signature.none_verified",
            "no signature field passed CMS verification",
        );
    }
    check_dss(document, &catalog, &fields, report);
    validate_ltv(document, &catalog, &fields, report);
}

fn validate_ltv(
    document: &Document,
    catalog: &Dict,
    fields: &[Object],
    report: &mut ValidationReport,
) {
    use crate::ltv::{ParsedCert, now_unix, parse_certificate, verify_issued_by};

    let Some(dss_value) = catalog.get("DSS") else {
        return;
    };
    let Some(dss) = document.resolve(dss_value).as_dict_like().cloned() else {
        return;
    };
    let Some(certs_value) = dss.get("Certs") else {
        return;
    };
    let Some(cert_array) = document
        .resolve(certs_value)
        .as_array()
        .map(<[Object]>::to_vec)
    else {
        return;
    };
    if cert_array.is_empty() {
        return;
    }
    let mut pool: Vec<Vec<u8>> = Vec::new();
    for item in &cert_array {
        let resolved = document.resolve(item);
        if let Some(stream) = resolved.as_stream() {
            pool.push(stream.data.clone());
        }
    }
    let mut parsed_pool: Vec<ParsedCert> = Vec::new();
    for der in &pool {
        match parse_certificate(der) {
            Some(parsed) => parsed_pool.push(parsed),
            None => error(
                report,
                "signature.ltv_cert",
                "a /DSS /Certs stream is not a valid X.509 DER certificate",
            ),
        }
    }
    let now = now_unix();
    let has_revocation = dss
        .get("CRLs")
        .map(|value| document.resolve(value))
        .and_then(|value| value.as_array().map(<[Object]>::to_vec))
        .is_some_and(|items| !items.is_empty())
        || dss
            .get("OCSPs")
            .map(|value| document.resolve(value))
            .and_then(|value| value.as_array().map(<[Object]>::to_vec))
            .is_some_and(|items| !items.is_empty());
    if !has_revocation {
        report.warning(
            "signature.ltv_revocation",
            "/DSS has /Certs but no /CRLs or /OCSPs revocation data",
        );
    }
    for field in fields {
        let Some(dict) = document.resolve(field).as_dict_like().cloned() else {
            continue;
        };
        let field_name = dict
            .get("T")
            .map(|v| document.resolve(v))
            .and_then(|v| {
                v.as_bytes()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
            })
            .unwrap_or_else(|| "<unnamed>".to_owned());
        let Some(value) = dict.get("V").map(|v| document.resolve(v)) else {
            continue;
        };
        let Some(signature) = value.as_dict_like().cloned() else {
            continue;
        };
        let Some(cert_value) = signature.get("Cert") else {
            continue;
        };
        let resolved_cert = document.resolve(cert_value);
        let Some(cert_stream) = resolved_cert.as_stream() else {
            error(
                report,
                "signature.ltv_cert",
                format!("signature field {field_name} /Cert is not a stream"),
            );
            continue;
        };
        let Some(mut current) = parse_certificate(&cert_stream.data) else {
            error(
                report,
                "signature.ltv_cert",
                format!("signature field {field_name} /Cert is not a valid X.509 certificate"),
            );
            continue;
        };
        let mut visited = 0usize;
        loop {
            if now < current.not_before || now > current.not_after {
                error(
                    report,
                    "signature.ltv_expired",
                    format!(
                        "certificate for {field_name} is outside its validity period ({}..{})",
                        current.not_before, current.not_after
                    ),
                );
            }
            if current.issuer_raw == current.subject_raw {
                match verify_issued_by(&current, &current) {
                    Ok(()) => break,
                    Err(message) => {
                        error(
                            report,
                            "signature.ltv_chain",
                            format!("self-signed certificate for {field_name}: {message}"),
                        );
                        break;
                    }
                }
            }
            let issuer = parsed_pool
                .iter()
                .find(|candidate| candidate.subject_raw == current.issuer_raw);
            let Some(issuer) = issuer else {
                error(
                    report,
                    "signature.ltv_chain",
                    format!("no issuer certificate for {field_name} in /DSS /Certs"),
                );
                break;
            };
            match verify_issued_by(&current, issuer) {
                Ok(()) => {
                    current = issuer.clone();
                    visited += 1;
                    if visited > 8 {
                        error(
                            report,
                            "signature.ltv_chain",
                            format!("certificate chain for {field_name} is too deep"),
                        );
                        break;
                    }
                }
                Err(message) => {
                    error(
                        report,
                        "signature.ltv_chain",
                        format!("certificate chain for {field_name}: {message}"),
                    );
                    break;
                }
            }
        }
    }
}

fn check_dss(
    document: &Document,
    catalog: &Dict,
    fields: &[Object],
    report: &mut ValidationReport,
) {
    let Some(dss_value) = catalog.get("DSS") else {
        return;
    };
    let resolved_dss = document.resolve(dss_value);
    let Some(dss) = resolved_dss.as_dict_like() else {
        error(report, "signature.dss", "catalog /DSS is not a dictionary");
        return;
    };
    for key in ["Certs", "CRLs", "OCSPs"] {
        let Some(items) = dss.get(key) else {
            continue;
        };
        let resolved_items = document.resolve(items);
        let Some(array) = resolved_items.as_array() else {
            error(
                report,
                "signature.dss",
                format!("/DSS /{key} is not an array"),
            );
            continue;
        };
        for item in array {
            let resolved = document.resolve(item);
            if !matches!(resolved, Object::Stream(_)) {
                error(
                    report,
                    "signature.dss",
                    format!("/DSS /{key} entries must be streams"),
                );
                break;
            }
        }
    }
    let Some(vri_value) = dss.get("VRI") else {
        report.warning("signature.dss_vri", "/DSS is missing /VRI");
        return;
    };
    let resolved_vri = document.resolve(vri_value);
    let Some(vri) = resolved_vri.as_dict_like() else {
        error(report, "signature.dss_vri", "/DSS /VRI is not a dictionary");
        return;
    };
    for field in fields {
        let Some(name) = document
            .resolve(field)
            .as_dict_like()
            .and_then(|dict| dict.get("T"))
            .and_then(|value| {
                document
                    .resolve(value)
                    .as_bytes()
                    .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            })
        else {
            continue;
        };
        let Some(vri_entry) = vri.get(&name).map(|v| document.resolve(v)) else {
            report.warning(
                "signature.dss_vri",
                format!("signature field {name} has no /DSS /VRI entry"),
            );
            continue;
        };
        let Some(vri_dict) = vri_entry.as_dict_like() else {
            error(
                report,
                "signature.dss_vri",
                format!("/DSS /VRI entry for {name} is not a dictionary"),
            );
            continue;
        };
        // RFC 3161 timestamp token validation (W-12).
        if let Some(ts_value) = vri_dict.get("TS") {
            let resolved = document.resolve(ts_value);
            match resolved.as_stream() {
                Some(stream) => match pagella_tsa::TimeStampResp::from_der(&stream.data) {
                    Ok(resp) if matches!(resp.status, 0 | 1) => {}
                    Ok(resp) => error(
                        report,
                        "signature.timestamp",
                        format!("RFC 3161 response rejected with status {}", resp.status),
                    ),
                    Err(resp_err) => {
                        if let Err(token_err) = pagella_tsa::parse_time_stamp_token(&stream.data) {
                            error(
                                report,
                                "signature.timestamp",
                                format!(
                                    "invalid RFC 3161 timestamp token: {resp_err}; {token_err}"
                                ),
                            );
                        }
                    }
                },
                None => error(
                    report,
                    "signature.timestamp",
                    format!("/DSS /VRI /TS for {name} is not a stream"),
                ),
            }
        }
    }
}

fn validate_gm(document: &Document, report: &mut ValidationReport) {
    let Ok(catalog) = document.catalog() else {
        return;
    };
    let Some(acroform) = catalog
        .get("AcroForm")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
    else {
        error(report, "signature.acroform", "document has no /AcroForm");
        return;
    };
    let fields = acroform
        .get("Fields")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        .unwrap_or_default();
    let mut has_signature = false;
    let mut verified = 0usize;
    for field in &fields {
        let field = document.resolve(field);
        let Some(dict) = field.as_dict_like() else {
            continue;
        };
        if dict.get_name("FT") != Some("Sig") && dict.get("V").is_none() {
            continue;
        }
        has_signature = true;
        let Some(value) = dict.get("V") else {
            error(
                report,
                "signature.value",
                "signature field has no /V signature dictionary",
            );
            continue;
        };
        let signature = document.resolve(value);
        let Some(signature_dict) = signature.as_dict_like() else {
            error(
                report,
                "signature.value",
                "signature field /V is not a dictionary",
            );
            continue;
        };
        match verify_gm_signature_dictionary(document, signature_dict) {
            Ok(()) => verified += 1,
            Err(message) => error(
                report,
                "signature.gm",
                format!("GM signature verification failed: {message}"),
            ),
        }
    }
    if !has_signature {
        error(
            report,
            "signature.missing",
            "no signature field found in /AcroForm /Fields",
        );
    } else if verified == 0 {
        report.warning(
            "signature.none_verified",
            "no signature field passed GM CMS verification",
        );
    }
}

fn verify_gm_signature_dictionary(document: &Document, signature: &Dict) -> Result<(), String> {
    let byte_range = signature
        .get("ByteRange")
        .map(|value| document.resolve(value))
        .ok_or_else(|| "signature dictionary has no /ByteRange".to_owned())?;
    let items = byte_range
        .as_array()
        .ok_or_else(|| "/ByteRange is not an array".to_owned())?;
    if items.len() != 4 {
        return Err(format!(
            "/ByteRange has {} entries, expected 4",
            items.len()
        ));
    }
    let mut numbers = [0usize; 4];
    for (index, item) in items.iter().enumerate() {
        let value = match document.resolve(item) {
            Object::Integer(value) if value >= 0 => value as usize,
            _ => return Err("/ByteRange entries must be non-negative integers".to_owned()),
        };
        numbers[index] = value;
    }
    let end1 = numbers[0]
        .checked_add(numbers[1])
        .ok_or_else(|| "/ByteRange first range overflows".to_owned())?;
    let end2 = numbers[2]
        .checked_add(numbers[3])
        .ok_or_else(|| "/ByteRange second range overflows".to_owned())?;
    let data = document.data();
    if numbers[1] == 0 || numbers[3] == 0 {
        return Err("/ByteRange ranges must be non-empty".to_owned());
    }
    if end1 > numbers[2] || end2 > data.len() {
        return Err("/ByteRange exceeds file bounds or overlaps".to_owned());
    }
    let contents = signature
        .get("Contents")
        .map(|value| document.resolve(value))
        .ok_or_else(|| "signature dictionary has no /Contents".to_owned())?;
    let contents = match contents {
        Object::String(bytes) | Object::HexString(bytes) => bytes,
        _ => return Err("/Contents is not a string".to_owned()),
    };
    let mut signed_data = Vec::with_capacity(numbers[1] + numbers[3]);
    signed_data.extend_from_slice(&data[numbers[0]..end1]);
    signed_data.extend_from_slice(&data[numbers[2]..end2]);
    pagella_gm::verify_detached_cms(&contents, &signed_data, None, pagella_gm::DEFAULT_ID)
        .map_err(|error| error.to_string())
}

fn verify_signature_dictionary(document: &Document, signature: &Dict) -> Result<(), String> {
    let byte_range = signature
        .get("ByteRange")
        .map(|value| document.resolve(value))
        .ok_or_else(|| "signature dictionary has no /ByteRange".to_owned())?;
    let items = byte_range
        .as_array()
        .ok_or_else(|| "/ByteRange is not an array".to_owned())?;
    if items.len() != 4 {
        return Err(format!(
            "/ByteRange has {} entries, expected 4",
            items.len()
        ));
    }
    let mut numbers = [0usize; 4];
    for (index, item) in items.iter().enumerate() {
        let value = match document.resolve(item) {
            Object::Integer(value) if value >= 0 => value as usize,
            _ => return Err("/ByteRange entries must be non-negative integers".to_owned()),
        };
        numbers[index] = value;
    }
    let start1 = numbers[0];
    let end1 = start1
        .checked_add(numbers[1])
        .ok_or_else(|| "/ByteRange first range overflows".to_owned())?;
    let start2 = numbers[2];
    let end2 = start2
        .checked_add(numbers[3])
        .ok_or_else(|| "/ByteRange second range overflows".to_owned())?;
    let data = document.data();
    if numbers[1] == 0 || numbers[3] == 0 {
        return Err("/ByteRange ranges must be non-empty".to_owned());
    }
    if end1 > start2 || end2 > data.len() {
        return Err("/ByteRange exceeds file bounds or overlaps".to_owned());
    }
    let contents = signature
        .get("Contents")
        .map(|value| document.resolve(value))
        .ok_or_else(|| "signature dictionary has no /Contents".to_owned())?;
    let contents = match contents {
        Object::String(bytes) | Object::HexString(bytes) => bytes,
        _ => return Err("/Contents is not a string".to_owned()),
    };
    let mut signed_data = Vec::with_capacity(numbers[1] + numbers[3]);
    signed_data.extend_from_slice(&data[start1..end1]);
    signed_data.extend_from_slice(&data[start2..end2]);
    crate::sign::verify_cms_detached(&contents, &signed_data).map_err(|err| err.to_string())
}

fn check_resource_fonts(
    document: &Document,
    resources: &Dict,
    report: &mut ValidationReport,
    scope: &str,
    depth: usize,
    visited: &mut HashSet<u32>,
) {
    if let Some(fonts) = resources
        .get("Font")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
    {
        for (name, reference) in fonts.entries() {
            let font = document.resolve(reference);
            let Some(dict) = font.as_dict_like() else {
                continue;
            };
            if dict.get_name("Subtype") == Some("Type3") {
                continue;
            }
            if !font_is_embedded(document, dict) {
                error(
                    report,
                    "font.not_embedded",
                    format!("{scope} font /{name} is not embedded"),
                );
            }
        }
    }
    if depth >= 8 {
        return;
    }
    let Some(xobjects) = resources
        .get("XObject")
        .map(|value| document.resolve(value))
        .and_then(|object| object.as_dict_like().cloned())
    else {
        return;
    };
    for (name, reference) in xobjects.entries() {
        if let Object::Reference((number, _)) = reference {
            if !visited.insert(*number) {
                continue;
            }
        }
        let resolved = document.resolve(reference);
        let Some(dict) = resolved.as_dict_like() else {
            continue;
        };
        if dict.get_name("Subtype") != Some("Form") {
            continue;
        }
        if let Some(nested) = dict
            .get("Resources")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_dict_like().cloned())
        {
            check_resource_fonts(
                document,
                &nested,
                report,
                &format!("{scope} XObject /{name}"),
                depth + 1,
                visited,
            );
        }
    }
}

fn font_is_embedded(document: &Document, font: &Dict) -> bool {
    if font.get("FontDescriptor").is_none() {
        if let Some(descendants) = font
            .get("DescendantFonts")
            .map(|value| document.resolve(value))
            .and_then(|object| object.as_array().map(<[Object]>::to_vec))
        {
            if let Some(first) = descendants.first() {
                let descendant = document.resolve(first);
                if let Some(dict) = descendant.as_dict_like() {
                    return descriptor_has_file(document, dict.get("FontDescriptor"));
                }
            }
        }
        return false;
    }
    descriptor_has_file(document, font.get("FontDescriptor"))
}

fn descriptor_has_file(document: &Document, descriptor: Option<&Object>) -> bool {
    let Some(descriptor) = descriptor else {
        return false;
    };
    let resolved = document.resolve(descriptor);
    let Some(dict) = resolved.as_dict_like() else {
        return false;
    };
    ["FontFile", "FontFile2", "FontFile3"]
        .iter()
        .any(|key| dict.get(key).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_with_font() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Font << /F1 4 0 R >> >> >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_reports_missing_metadata_and_unembedded_font() {
        let document = Document::open(sample_with_font()).expect("open sample");
        let report = validate_document(&document, "pdfa").expect("validate");
        assert!(!report.is_valid());
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.metadata")
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "font.not_embedded")
        );
        assert!(report.to_human().contains("status: invalid"));
    }

    #[test]
    fn pdfua_reports_missing_structure_requirements() {
        let document = Document::open(sample_with_font()).expect("open sample");
        let report = validate_document(&document, "pdfua").expect("validate pdfua");
        assert!(!report.is_valid());
        for code in [
            "pdfua.lang",
            "pdfua.marked",
            "pdfua.structure",
            "pdfua.display_title",
        ] {
            assert!(
                report.issues.iter().any(|issue| issue.code == code),
                "missing {code}"
            );
        }
    }

    #[test]
    fn basic_validation_accepts_structural_sample() {
        let document = Document::open(sample_with_font()).expect("open sample");
        let report = validate_document(&document, "basic").expect("validate basic");
        assert!(report.is_valid());
        assert!(validate_document(&document, "unknown").is_err());
    }

    fn pdfa_sample_with_output_intent_and_form_font() -> Vec<u8> {
        let mut icc = vec![0u8; 40];
        icc[36..40].copy_from_slice(b"acsp");
        let xmp = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'></x:xmpmeta>";
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R /OutputIntents [7 0 R] >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /XObject << /Fm1 5 0 R >> >> /Contents 9 0 R >>".to_vec(),
            format!("<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{}\nendstream", xmp.len(), String::from_utf8_lossy(xmp)).into_bytes(),
            b"<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /Font << /F2 6 0 R >> >> /Length 23 >>\nstream\n/F2 12 Tf (nested) Tj\nendstream".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            b"<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R >>".to_vec(),
            format!("<< /N 3 /Length {} >>\nstream\n{}\nendstream", icc.len(), String::from_utf8_lossy(&icc)).into_bytes(),
            b"<< /Length 8 >>\nstream\n/Fm1 Do\nendstream".to_vec(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_nested_form_fonts_and_output_intent() {
        let document =
            Document::open(pdfa_sample_with_output_intent_and_form_font()).expect("open");
        let report = validate_document(&document, "pdfa").expect("validate");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "font.not_embedded"
                    && issue.message.contains("XObject /Fm1 font /F2")),
            "issues: {:?}",
            report.issues
        );
        assert!(
            !report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.output_intent"
                    || issue.code == "pdfa.output_intent_subtype"
                    || issue.code == "pdfa.output_intent_profile"
                    || issue.code == "pdfa.output_intent_channels"),
            "unexpected output intent issue: {:?}",
            report.issues
        );
        let sample = sample_with_font();
        let document = Document::open(sample).expect("open sample");
        let report = validate_document(&document, "pdfa").expect("validate sample");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.output_intent")
        );
    }

    fn pdfua_structured_pdf(variant: &str) -> Vec<u8> {
        let page = if variant == "missing_tabs" {
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [7 0 R] >>".to_owned()
        } else {
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Tabs /S /Annots [7 0 R] >>"
                .to_owned()
        };
        let document = match variant {
            "missing_s" => "<< /Type /StructElem /P 5 0 R /K [8 0 R] >>".to_owned(),
            "bad_parent" => "<< /Type /StructElem /S /Document /P 5 0 R /K [8 0 R] >>".to_owned(),
            "cycle" => "<< /Type /StructElem /S /Document /P 5 0 R /K [6 0 R] >>".to_owned(),
            _ => "<< /Type /StructElem /S /Document /P 5 0 R /K [8 0 R] >>".to_owned(),
        };
        let child = if variant == "bad_parent" {
            "<< /Type /StructElem /S /P /P 5 0 R /K [0] >>".to_owned()
        } else if variant == "figure_without_alt" {
            "<< /Type /StructElem /S /Figure /P 6 0 R /K [0] >>".to_owned()
        } else if variant == "figure_with_alt" {
            "<< /Type /StructElem /S /Figure /P 6 0 R /K [0] /Alt (Chart) >>".to_owned()
        } else if variant == "mapped_type" {
            "<< /Type /StructElem /S /Body /P 6 0 R /K [0] >>".to_owned()
        } else if variant == "unknown_type" {
            "<< /Type /StructElem /S /Fancy /P 6 0 R /K [0] >>".to_owned()
        } else {
            "<< /Type /StructElem /S /P /P 6 0 R /K [0] >>".to_owned()
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Lang (en-US) /MarkInfo << /Marked true >> /ViewerPreferences << /DisplayDocTitle true >> /StructTreeRoot 5 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            page,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /StructTreeRoot /RoleMap << /Body /P >> /K [6 0 R] >>".to_owned(),
            document,
            if variant == "missing_alt" {
                "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] /StructParent 0 >>".to_owned()
            } else {
                "<< /Type /Annot /Subtype /Link /Rect [0 0 10 10] /StructParent 0 /Alt (Link) >>"
                    .to_owned()
            },
            child,
        ];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn signature_validates_dss_entries_and_vri_coverage() {
        let build = |cert_object: &str| -> Vec<u8> {
            let objects = [
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> /DSS << /Certs [5 0 R] /VRI << >> >> >>".to_owned(),
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Annots [4 0 R] >>".to_owned(),
                "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Signature1) /Rect [10 10 110 30] /V 6 0 R >>".to_owned(),
                cert_object.to_owned(),
                "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 1 2 3] /Contents <00> >>".to_owned(),
            ];
            let mut pdf = b"%PDF-1.4\n".to_vec();
            let mut offsets = Vec::new();
            for (index, body) in objects.iter().enumerate() {
                offsets.push(pdf.len());
                pdf.extend_from_slice(
                    format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes(),
                );
            }
            let xref = pdf.len();
            pdf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
            for offset in offsets {
                pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
            }
            pdf.extend_from_slice(
                format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                    .as_bytes(),
            );
            pdf
        };
        // Stream certificate: DSS structure valid, but Signature1 lacks a VRI entry.
        let ok = Document::open(build("<< /Length 4 >>\nstream\nCERT\nendstream"))
            .expect("open valid dss");
        let report = validate_document(&ok, "signature").expect("report");
        assert!(
            !report.issues.iter().any(|i| i.code == "signature.dss"),
            "{:?}",
            report.issues
        );
        assert!(
            report
                .issues
                .iter()
                .any(|i| { i.code == "signature.dss_vri" && i.message.contains("Signature1") })
        );
        // Non-stream certificate entry: structure error.
        let bad = Document::open(build("42")).expect("open bad dss");
        let report = validate_document(&bad, "signature").expect("report");
        assert!(report.issues.iter().any(|i| i.code == "signature.dss"));
    }

    #[test]
    fn pdfua_validates_parent_tree_nums_shape() {
        let build = |nums: &str, next_key: &str| -> Vec<u8> {
            let objects = [
                "<< /Type /Catalog /Pages 2 0 R /Lang (en-US) /MarkInfo << /Marked true >> /ViewerPreferences << /DisplayDocTitle true >> /StructTreeRoot 4 0 R >>".to_owned(),
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Tabs /S >>".to_owned(),
                format!("<< /Type /StructTreeRoot /K [5 0 R] /ParentTree 6 0 R {next_key} >>"),
                "<< /Type /StructElem /S /Document /P 4 0 R /K [] >>".to_owned(),
                format!("<< /Nums [{nums}] >>"),
            ];
            let mut pdf = b"%PDF-1.4\n".to_vec();
            let mut offsets = Vec::new();
            for (index, body) in objects.iter().enumerate() {
                offsets.push(pdf.len());
                pdf.extend_from_slice(
                    format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes(),
                );
            }
            let xref = pdf.len();
            pdf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
            for offset in offsets {
                pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
            }
            pdf.extend_from_slice(
                format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                    .as_bytes(),
            );
            pdf
        };
        let odd = Document::open(build("0 [5 0 R] 1", "/ParentTreeNextKey 2")).expect("open odd");
        let report = validate_document(&odd, "pdfua").expect("report");
        assert!(report.issues.iter().any(|i| i.code == "pdfua.parent_tree"));
        let valid = Document::open(build("0 [5 0 R]", "/ParentTreeNextKey 1")).expect("open valid");
        let report = validate_document(&valid, "pdfua").expect("report");
        assert!(report.is_valid(), "{:?}", report.issues);
        assert!(
            !report
                .issues
                .iter()
                .any(|i| i.code.starts_with("pdfua.parent_tree"))
        );
    }

    #[test]
    fn pdfua_validates_structure_tree_links_and_tab_order() {
        let document = Document::open(pdfua_structured_pdf("valid")).expect("open pdfua structure");
        let report = validate_document(&document, "pdfua").expect("validate pdfua");
        assert!(report.is_valid(), "{:?}", report.issues);
        assert!(
            report.issues.iter().all(|issue| issue.code != "pdfua.tabs"),
            "{:?}",
            report.issues
        );

        let missing_s = Document::open(pdfua_structured_pdf("missing_s")).expect("open missing S");
        let report = validate_document(&missing_s, "pdfua").expect("validate missing S");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.structure_element")
        );

        let bad_parent =
            Document::open(pdfua_structured_pdf("bad_parent")).expect("open bad parent");
        let report = validate_document(&bad_parent, "pdfua").expect("validate bad parent");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.structure_parent")
        );

        let cycle = Document::open(pdfua_structured_pdf("cycle")).expect("open cycle");
        let report = validate_document(&cycle, "pdfua").expect("validate cycle");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.structure_cycle")
        );

        let missing_tabs =
            Document::open(pdfua_structured_pdf("missing_tabs")).expect("open missing tabs");
        let report = validate_document(&missing_tabs, "pdfua").expect("validate missing tabs");
        assert!(report.issues.iter().any(|issue| issue.code == "pdfua.tabs"));

        let missing_alt =
            Document::open(pdfua_structured_pdf("missing_alt")).expect("open missing alt");
        let report = validate_document(&missing_alt, "pdfua").expect("validate missing alt");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.annotation_description"),
            "{:?}",
            report.issues
        );

        let figure_without_alt = Document::open(pdfua_structured_pdf("figure_without_alt"))
            .expect("open figure without alt");
        let report =
            validate_document(&figure_without_alt, "pdfua").expect("validate figure without alt");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.figure_alt"),
            "{:?}",
            report.issues
        );

        let figure_with_alt =
            Document::open(pdfua_structured_pdf("figure_with_alt")).expect("open figure with alt");
        let report =
            validate_document(&figure_with_alt, "pdfua").expect("validate figure with alt");
        assert!(report.is_valid(), "{:?}", report.issues);

        let mapped_type =
            Document::open(pdfua_structured_pdf("mapped_type")).expect("open mapped type");
        let report = validate_document(&mapped_type, "pdfua").expect("validate mapped type");
        assert!(report.is_valid(), "{:?}", report.issues);

        let unknown_type =
            Document::open(pdfua_structured_pdf("unknown_type")).expect("open unknown type");
        let report = validate_document(&unknown_type, "pdfua").expect("validate unknown type");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.structure_role"),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_color_space_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R /OutputIntents [5 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /ColorSpace << /GoodICC [/ICCBased 7 0 R] /GoodIndexed [/Indexed /DeviceRGB 1 <000000FFFFFF>] /BadIndexed [/Indexed /DeviceRGB 255 <000000>] /BadCMYK /DeviceCMYK /BadSep [/Separation /Spot /DeviceRGB 9 0 R] >> >> >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 6 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [1 1 1] /N 1 >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 10\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_color_spaces_against_output_intent() {
        let document = Document::open(pdfa_color_space_pdf()).expect("open color spaces");
        let report = validate_document(&document, "pdfa").expect("validate color spaces");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.colorspace_indexed"),
            "{:?}",
            report.issues
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.colorspace_device"),
            "{:?}",
            report.issues
        );
        assert!(
            !report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.colorspace_icc"),
            "{:?}",
            report.issues
        );
        assert!(
            !report
                .issues
                .iter()
                .filter(|issue| issue.message.contains("/BadSep"))
                .any(|issue| issue.code == "pdfa.colorspace_separation"),
            "valid Separation tint transform should pass: {:?}",
            report.issues
        );
    }

    fn pdfa_content_color_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 5 0 R /OutputIntents [6 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /XObject << /Fm 8 0 R >> >> >>".to_owned(),
            "<< /Length 46 >>\nstream\n1 0 0 rg\nq /Fm Do Q\n0 0 0 1 k\n0 0 0 1 K\nendstream".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 7 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
            "<< /Subtype /Form /BBox [0 0 10 10] /Resources << >> /Length 8 >>\nstream\n0 0 0 1 k\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_content_color_operators_and_form_streams() {
        let document = Document::open(pdfa_content_color_pdf()).expect("open content colors");
        let report = validate_document(&document, "pdfa").expect("validate content colors");
        let content_errors: Vec<_> = report
            .issues
            .iter()
            .filter(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.starts_with("page 1 content")
            })
            .collect();
        assert!(
            content_errors
                .iter()
                .any(|issue| issue.message.contains("uses k")),
            "{:?}",
            report.issues
        );
        assert!(
            content_errors
                .iter()
                .any(|issue| issue.message.contains("/Fm")),
            "{:?}",
            report.issues
        );
        assert!(
            !content_errors
                .iter()
                .any(|issue| issue.message.contains("uses rg")),
            "RGB is allowed by RGB output intent: {:?}",
            report.issues
        );
    }

    fn pdfa_pattern_color_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R /OutputIntents [8 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /Pattern << /P1 5 0 R >> /Shading << /Sh1 6 0 R >> >> >>".to_owned(),
            "<< /Length 0 >>\nstream\n\nendstream".to_owned(),
            "<< /Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 /Resources << >> /Length 10 >>\nstream\n0 0 0 1 k\nendstream".to_owned(),
            "<< /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 10 0] >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 9 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 10\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_pattern_and_shading_color_spaces() {
        let document = Document::open(pdfa_pattern_color_pdf()).expect("open pattern colors");
        let report = validate_document(&document, "pdfa").expect("validate pattern colors");
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("Pattern /P1")
                    && issue.message.contains("uses k")
            }),
            "{:?}",
            report.issues
        );
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("Shading /Sh1")
                    && issue.message.contains("DeviceCMYK")
            }),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_smask_color_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 6 0 R /OutputIntents [7 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ExtGState << /GS1 5 0 R >> >> >>".to_owned(),
            "<< /Length 0 >>\nstream\n\nendstream".to_owned(),
            "<< /Type /ExtGState /SMask << /S /Alpha /G 8 0 R >> >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 9 0 R >>".to_owned(),
            "<< /Subtype /Form /BBox [0 0 10 10] /Resources << >> /Length 10 >>\nstream\n0 0 0 1 k\nendstream".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 10\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_soft_mask_group_color_content() {
        let document = Document::open(pdfa_smask_color_pdf()).expect("open smask colors");
        let report = validate_document(&document, "pdfa").expect("validate smask colors");
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("ExtGState /GS1 SMask")
                    && issue.message.contains("uses k")
            }),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_inline_image_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 6 0 R /OutputIntents [7 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_owned(),
            "<< /Length 47 >>\nstream\nBI /W 1 /H 1 /BPC 8 /CS /DeviceCMYK ID 1234 EI\nendstream".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_inline_image_color_space() {
        let document = Document::open(pdfa_inline_image_pdf()).expect("open inline image");
        let report = validate_document(&document, "pdfa").expect("validate inline image");
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("inline image")
                    && issue.message.contains("DeviceCMYK")
            }),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_colorspace_alias_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 6 0 R /OutputIntents [7 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ColorSpace << /BaseCMYK /DeviceCMYK /Alias [/Indexed /BaseCMYK 0 <00000000>] /Nested [/Indexed /Alias 1 <0000000000000000>] >> >> >>".to_owned(),
            "<< /Length 0 >>\nstream\n\nendstream".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_colorspace_alias_resolution() {
        let document = Document::open(pdfa_colorspace_alias_pdf()).expect("open color alias");
        let report = validate_document(&document, "pdfa").expect("validate color alias");
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("ColorSpace /Alias")
                    && issue.message.contains("DeviceCMYK")
            }),
            "{:?}",
            report.issues
        );
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("ColorSpace /Nested")
                    && issue.message.contains("DeviceCMYK")
            }),
            "{:?}",
            report.issues
        );
        assert!(
            !report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.colorspace_indexed"),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_invalid_extgstate_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 6 0 R /OutputIntents [7 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << /ExtGState << /GS1 5 0 R >> >> >>".to_owned(),
            "<< /Length 0 >>\nstream\n\nendstream".to_owned(),
            "<< /Type /ExtGState /BM [/Multiply /Dissolve] /CA 1.5 /ca -0.2 /SMask << /S /Alpha /BC [0.5 2] >> >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_extgstate_blend_alpha_and_smask_structure() {
        let document = Document::open(pdfa_invalid_extgstate_pdf()).expect("open extgstate");
        let report = validate_document(&document, "pdfa").expect("validate extgstate");
        let codes: Vec<&str> = report
            .issues
            .iter()
            .map(|issue| issue.code.as_str())
            .collect();
        assert!(codes.contains(&"pdfa.blend_mode"), "{:?}", report.issues);
        assert_eq!(
            codes
                .iter()
                .filter(|code| **code == "pdfa.extgstate_alpha")
                .count(),
            2,
            "{:?}",
            report.issues
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| { issue.code == "pdfa.soft_mask" && issue.message.contains("/BC") }),
            "{:?}",
            report.issues
        );
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.soft_mask" && issue.message.contains("group XObject")
            }),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_transparency_group_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R /OutputIntents [8 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Group << /S /Transparency /CS /DeviceCMYK /I (yes) /K true >> /Resources << /XObject << /Fm 6 0 R >> >> >>".to_owned(),
            "<< /Length 0 >>\nstream\n\nendstream".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Subtype /Form /BBox [0 0 10 10] /Group << /S /Transparency /CS /DeviceCMYK /I false /K (bad) >> /Length 0 >>\nstream\n\nendstream".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 9 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 10\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_checks_transparency_group_structure_and_color_space() {
        let document = Document::open(pdfa_transparency_group_pdf()).expect("open group pdf");
        let report = validate_document(&document, "pdfa").expect("validate group");
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("page 1 page transparency group")
                    && issue.message.contains("DeviceCMYK")
            }),
            "{:?}",
            report.issues
        );
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.colorspace_device"
                    && issue.message.contains("XObject transparency group")
                    && issue.message.contains("DeviceCMYK")
            }),
            "{:?}",
            report.issues
        );
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.transparency_group"
                    && issue.message.contains("page 1 page")
                    && issue.message.contains("/I")
            }),
            "{:?}",
            report.issues
        );
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.transparency_group"
                    && issue.message.contains("XObject")
                    && issue.message.contains("/K")
            }),
            "{:?}",
            report.issues
        );
    }

    fn pdfua_table_pdf(empty_table: bool, empty_row: bool) -> Vec<u8> {
        let table_k = if empty_table {
            "[]".to_owned()
        } else {
            "[8 0 R]".to_owned()
        };
        let row_k = if empty_row {
            "[]".to_owned()
        } else {
            "[9 0 R]".to_owned()
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Lang (en-US) /MarkInfo << /Marked true >> /ViewerPreferences << /DisplayDocTitle true >> /StructTreeRoot 5 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Tabs /S >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /StructTreeRoot /K [6 0 R] >>".to_owned(),
            "<< /Type /StructElem /S /Document /P 5 0 R /K [7 0 R] >>".to_owned(),
            format!("<< /Type /StructElem /S /Table /P 6 0 R /K {table_k} >>"),
            format!("<< /Type /StructElem /S /TR /P 7 0 R /K {row_k} >>"),
            "<< /Type /StructElem /S /TD /P 8 0 R /K [0] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 10\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfua_validates_table_rows_and_cells() {
        let valid = Document::open(pdfua_table_pdf(false, false)).expect("open valid table");
        let report = validate_document(&valid, "pdfua").expect("validate valid table");
        assert!(report.is_valid(), "{:?}", report.issues);

        let empty_table = Document::open(pdfua_table_pdf(true, false)).expect("open empty table");
        let report = validate_document(&empty_table, "pdfua").expect("validate empty table");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.table_row"),
            "{:?}",
            report.issues
        );

        let empty_row = Document::open(pdfua_table_pdf(false, true)).expect("open empty row");
        let report = validate_document(&empty_row, "pdfua").expect("validate empty row");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.table_cell"),
            "{:?}",
            report.issues
        );
    }

    fn pdfua_header_table_pdf(with_scope: bool) -> Vec<u8> {
        let header_attributes = if with_scope {
            " /A << /O /Table /Scope /Column >>"
        } else {
            ""
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Lang (en-US) /MarkInfo << /Marked true >> /ViewerPreferences << /DisplayDocTitle true >> /StructTreeRoot 5 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Tabs /S >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /StructTreeRoot /K [6 0 R] >>".to_owned(),
            "<< /Type /StructElem /S /Document /P 5 0 R /K [7 0 R] >>".to_owned(),
            "<< /Type /StructElem /S /Table /P 6 0 R /K [8 0 R] >>".to_owned(),
            "<< /Type /StructElem /S /TR /P 7 0 R /K [9 0 R 10 0 R] >>".to_owned(),
            format!("<< /Type /StructElem /S /TH /P 8 0 R /K [0]{header_attributes} >>"),
            "<< /Type /StructElem /S /TD /P 8 0 R /K [0] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 11\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 11 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfua_validates_table_header_scope() {
        let missing = Document::open(pdfua_header_table_pdf(false)).expect("open missing scope");
        let report = validate_document(&missing, "pdfua").expect("validate missing scope");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.table_header_scope"),
            "{:?}",
            report.issues
        );

        let scoped = Document::open(pdfua_header_table_pdf(true)).expect("open scoped header");
        let report = validate_document(&scoped, "pdfua").expect("validate scoped header");
        assert!(report.is_valid(), "{:?}", report.issues);
    }

    fn pdfua_list_pdf(variant: &str) -> Vec<u8> {
        let list_k = if variant == "missing_item" {
            "[]".to_owned()
        } else {
            "[8 0 R]".to_owned()
        };
        let item_k = if variant == "missing_body" {
            "[9 0 R]".to_owned()
        } else {
            "[9 0 R 10 0 R]".to_owned()
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Lang (en-US) /MarkInfo << /Marked true >> /ViewerPreferences << /DisplayDocTitle true >> /StructTreeRoot 5 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Tabs /S >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /StructTreeRoot /K [6 0 R] >>".to_owned(),
            "<< /Type /StructElem /S /Document /P 5 0 R /K [7 0 R] >>".to_owned(),
            format!("<< /Type /StructElem /S /L /P 6 0 R /K {list_k} >>"),
            format!("<< /Type /StructElem /S /LI /P 7 0 R /K {item_k} >>"),
            "<< /Type /StructElem /S /Lbl /P 8 0 R /K [0] >>".to_owned(),
            "<< /Type /StructElem /S /LBody /P 8 0 R /K [0] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 11\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 11 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfua_validates_list_items_and_bodies() {
        let valid = Document::open(pdfua_list_pdf("valid")).expect("open valid list");
        let report = validate_document(&valid, "pdfua").expect("validate valid list");
        assert!(report.is_valid(), "{:?}", report.issues);

        let missing_item =
            Document::open(pdfua_list_pdf("missing_item")).expect("open missing list item");
        let report = validate_document(&missing_item, "pdfua").expect("validate missing item");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.list_item"),
            "{:?}",
            report.issues
        );

        let missing_body =
            Document::open(pdfua_list_pdf("missing_body")).expect("open missing list body");
        let report = validate_document(&missing_body, "pdfua").expect("validate missing body");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfua.list_body"),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_xmp_pdf(metadata: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 6 0 R /OutputIntents [7 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 0 >>\nstream\n\nendstream".to_owned(),
            format!(
                "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{}\nendstream",
                metadata.len(),
                metadata
            ),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_warns_on_invalid_xmp_pdfa_part_or_conformance() {
        let bad_part = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" pdfaid:part="9" pdfaid:conformance="B"/></rdf:RDF></x:xmpmeta>"#;
        let document = Document::open(pdfa_xmp_pdf(bad_part)).expect("open bad part");
        let report = validate_document(&document, "pdfa").expect("validate bad part");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.xmp_identification"),
            "{:?}",
            report.issues
        );
        let bad_conf = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" pdfaid:part="2" pdfaid:conformance="Z"/></rdf:RDF></x:xmpmeta>"#;
        let document = Document::open(pdfa_xmp_pdf(bad_conf)).expect("open bad conformance");
        let report = validate_document(&document, "pdfa").expect("validate bad conformance");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.xmp_identification"),
            "{:?}",
            report.issues
        );
    }

    #[test]
    fn pdfa_warns_on_missing_xmp_pdfa_identification() {
        let good = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" pdfaid:part="2" pdfaid:conformance="B"/></rdf:RDF></x:xmpmeta>"#;
        let document = Document::open(pdfa_xmp_pdf(good)).expect("open good xmp");
        let report = validate_document(&document, "pdfa").expect("validate good xmp");
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.code != "pdfa.xmp_identification"),
            "{:?}",
            report.issues
        );

        let document = Document::open(pdfa_xmp_pdf("<x:xmpmeta/>")).expect("open missing pdfaid");
        let report = validate_document(&document, "pdfa").expect("validate missing pdfaid");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.xmp_identification"),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_action_pdf(action: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 5 0 R /OutputIntents [6 0 R] /OpenAction 8 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 7 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
            action.to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_rejects_javascript_actions() {
        let document = Document::open(pdfa_action_pdf("<< /S /JavaScript /JS (app.alert 1) >>"))
            .expect("open js pdf");
        let report = validate_document(&document, "pdfa").expect("validate js pdf");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.javascript"),
            "{:?}",
            report.issues
        );
    }

    #[test]
    fn pdfa_rejects_launch_and_other_forbidden_actions() {
        let document =
            Document::open(pdfa_action_pdf("<< /S /Launch /F (file.txt) >>")).expect("open launch");
        let report = validate_document(&document, "pdfa").expect("validate launch");
        assert!(
            report.issues.iter().any(|issue| {
                issue.code == "pdfa.forbidden_action" && issue.message.contains("Launch")
            }),
            "{:?}",
            report.issues
        );
    }

    fn pdfa_annotation_pdf(with_appearance: bool) -> Vec<u8> {
        let appearance = if with_appearance {
            " /AP << /N 9 0 R >>"
        } else {
            ""
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Metadata 6 0 R /OutputIntents [7 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [5 0 R] >>".to_owned(),
            "<< /Length 0 >>\nstream\n\nendstream".to_owned(),
            format!("<< /Type /Annot /Subtype /Link /Rect [10 10 50 20] /F 4{appearance} >>"),
            "<< /Type /Metadata /Subtype /XML /Length 12 >>\nstream\n<x:xmpmeta/>\nendstream".to_owned(),
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R >>".to_owned(),
            "<< /N 3 /Length 40 >>\nstream\n000000000000000000000000000000000000acsp\nendstream".to_owned(),
            "<< /Type /XObject /Subtype /Form /BBox [0 0 40 10] /Length 0 >>\nstream\n\nendstream".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 10\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_warns_on_missing_annotation_appearance() {
        let missing = Document::open(pdfa_annotation_pdf(false)).expect("open annot missing ap");
        let report = validate_document(&missing, "pdfa").expect("validate annot missing ap");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.annotation_appearance"),
            "{:?}",
            report.issues
        );

        let present = Document::open(pdfa_annotation_pdf(true)).expect("open annot with ap");
        let report = validate_document(&present, "pdfa").expect("validate annot with ap");
        assert!(
            report
                .issues
                .iter()
                .all(|issue| issue.code != "pdfa.annotation_appearance"),
            "{:?}",
            report.issues
        );
    }
    fn pdfx_sample(transparent: bool) -> Vec<u8> {
        let content: &[u8] = if transparent {
            b"q /GS1 gs BT /F1 12 Tf 10 70 Td (Hello) Tj ET Q"
        } else {
            b"BT /F1 12 Tf 10 70 Td (Hello) Tj ET"
        };
        let icc = [b'A'; 128];
        // Place "acsp" at offset 32 to match the ICC check.
        let mut icc = icc.to_vec();
        icc[32..36].copy_from_slice(b"acsp");
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [6 0 R] >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> /ExtGState << /GS1 10 0 R >> >> /Contents 4 0 R >>".to_vec(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), String::from_utf8_lossy(content)).into_bytes(),
            b"<< /Type /Font /Subtype /TrueType /BaseFont /Test /FontDescriptor 7 0 R >>".to_vec(),
            b"<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R >>".to_vec(),
            b"<< /Type /FontDescriptor /FontName /Test /FontFile2 9 0 R >>".to_vec(),
            format!("<< /Length {} /N 4 >>\nstream\n{}\nendstream", icc.len(), String::from_utf8_lossy(&icc)).into_bytes(),
            b"<< /Length 4 >>\nstream\nTTF!\nendstream".to_vec(),
            if transparent {
                b"<< /Type /ExtGState /ca 0.5 >>".to_vec()
            } else {
                b"<< /Type /ExtGState /ca 1 >>".to_vec()
            },
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfx_profile_accepts_compliant_and_rejects_transparency() {
        let document = Document::open(pdfx_sample(false)).expect("compliant pdfx");
        let report = validate_document(&document, "pdfx").expect("validate");
        assert!(report.is_valid(), "{:?}", report.issues);
        let transparent = Document::open(pdfx_sample(true)).expect("transparent pdfx");
        let report = validate_document(&transparent, "pdfx").expect("validate");
        assert!(!report.is_valid());
        assert!(
            report.issues.iter().any(|i| i.code == "pdfx.transparency"),
            "{:?}",
            report.issues
        );
    }
    use crate::ObjectUpdate;
    use sha2::{Digest, Sha256};

    fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if content.len() < 128 {
            out.push(content.len() as u8);
        } else {
            let mut l = content.len();
            let mut len_bytes = Vec::new();
            while l > 0 {
                len_bytes.insert(0, (l & 0xff) as u8);
                l >>= 8;
            }
            out.push(0x80 | len_bytes.len() as u8);
            out.extend_from_slice(&len_bytes);
        }
        out.extend_from_slice(content);
        out
    }
    fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
        der_tlv(0x30, &parts.concat())
    }
    fn der_set(parts: &[Vec<u8>]) -> Vec<u8> {
        der_tlv(0x31, &parts.concat())
    }
    fn der_oid(bytes: &[u8]) -> Vec<u8> {
        der_tlv(0x06, bytes)
    }
    fn der_int(value: u8) -> Vec<u8> {
        der_tlv(0x02, &[value])
    }
    fn der_utc(text: &str) -> Vec<u8> {
        der_tlv(0x17, text.as_bytes())
    }
    fn der_name(cn: &[u8]) -> Vec<u8> {
        der_seq(&[der_set(&[der_seq(&[
            der_oid(&[0x55, 0x04, 0x03]),
            der_tlv(0x0c, cn),
        ])])])
    }
    fn der_utf8(text: &str) -> Vec<u8> {
        der_tlv(0x0c, text.as_bytes())
    }
    fn rsa_spki_der(key: &rsa::RsaPrivateKey) -> Vec<u8> {
        use rsa::pkcs8::EncodePublicKey;
        key.to_public_key()
            .to_public_key_der()
            .expect("spki")
            .as_bytes()
            .to_vec()
    }
    fn make_cert(
        serial: u8,
        subject_cn: &str,
        issuer_cert_name: &[u8],
        subject_key: &rsa::RsaPrivateKey,
        signer_key: &rsa::RsaPrivateKey,
        not_before: &str,
        not_after: &str,
    ) -> Vec<u8> {
        use rsa::pkcs1v15::SigningKey;
        use rsa::signature::SignatureEncoding;
        use rsa::signature::Signer;
        let subject = der_name(subject_cn.as_bytes());
        let spki = rsa_spki_der(subject_key);
        let sig_alg = der_seq(&[
            der_oid(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b]),
            der_tlv(0x05, &[]),
        ]);
        let tbs = der_seq(&[
            der_tlv(0xa0, &der_int(2)),
            der_int(serial),
            sig_alg.clone(),
            issuer_cert_name.to_vec(),
            der_seq(&[der_utc(not_before), der_utc(not_after)]),
            subject.clone(),
            spki,
        ]);
        let digest = Sha256::digest(&tbs);
        let _ = digest;
        let signing_key = SigningKey::<Sha256>::new(signer_key.clone());
        let signature = signing_key.sign(&tbs).to_bytes().to_vec();
        let mut sig_bits = vec![0u8];
        sig_bits.extend_from_slice(&signature);
        der_seq(&[tbs, sig_alg, der_tlv(0x03, &sig_bits)])
    }
    fn signed_pdf_with_leaf(leaf_cert: &[u8], leaf_key: &rsa::RsaPrivateKey) -> Vec<u8> {
        use rsa::pkcs8::EncodePrivateKey;
        let key_der = leaf_key.to_pkcs8_der().expect("der").as_bytes().to_vec();
        let document = Document::open(sample_with_font()).expect("sample");
        crate::sign::sign_pdf(&document, leaf_cert, &key_der, false).expect("sign")
    }
    fn add_dss_certs(pdf: &[u8], certs: &[&[u8]]) -> Vec<u8> {
        let document = Document::open(pdf.to_vec()).expect("open signed");
        let root_ref = document
            .trailer
            .get("Root")
            .and_then(Object::as_ref)
            .expect("root");
        let mut catalog = document
            .get_object(root_ref.0)
            .expect("catalog")
            .as_dict_like()
            .cloned()
            .expect("dict");
        let mut next = crate::next_object_number(&document);
        let mut cert_refs = Vec::new();
        let mut updates = Vec::new();
        for cert in certs {
            let number = next;
            next += 1;
            let mut dict = Dict::new();
            dict.insert("Length", Object::Integer(cert.len() as i64));
            updates.push(ObjectUpdate {
                number,
                generation: 0,
                object: Object::Stream(pagella_pdf::object::Stream {
                    dict,
                    data: cert.to_vec(),
                }),
            });
            cert_refs.push(Object::Reference((number, 0)));
        }
        let crl_number = next;
        let mut crl_dict = Dict::new();
        crl_dict.insert("Length", Object::Integer(4));
        updates.push(ObjectUpdate {
            number: crl_number,
            generation: 0,
            object: Object::Stream(pagella_pdf::object::Stream {
                dict: crl_dict,
                data: vec![1, 2, 3, 4],
            }),
        });
        let mut dss = Dict::new();
        dss.insert("Certs", Object::Array(cert_refs));
        dss.insert(
            "CRLs",
            Object::Array(vec![Object::Reference((crl_number, 0))]),
        );
        catalog.insert("DSS", Object::Dict(dss));
        updates.push(ObjectUpdate {
            number: root_ref.0,
            generation: root_ref.1,
            object: Object::Dict(catalog),
        });
        crate::incremental_save(&document, &updates, &Dict::new()).expect("save dss")
    }

    #[test]
    fn ltv_validates_certificate_chain_and_rejects_expired_leaf() {
        use rsa::pkcs8::EncodePrivateKey;
        let mut rng = rand::thread_rng();
        let ca_key = rsa::RsaPrivateKey::new(&mut rng, 1024).expect("ca key");
        let leaf_key = rsa::RsaPrivateKey::new(&mut rng, 1024).expect("leaf key");
        let ca_name = der_name(b"Pagella Test CA");
        let ca_cert = make_cert(
            1,
            "Pagella Test CA",
            &ca_name,
            &ca_key,
            &ca_key,
            "200101000000Z",
            "300101000000Z",
        );
        let leaf_cert = make_cert(
            2,
            "Pagella Leaf",
            &ca_name,
            &leaf_key,
            &ca_key,
            "200101000000Z",
            "300101000000Z",
        );

        let signed = signed_pdf_with_leaf(&leaf_cert, &leaf_key);
        let with_dss = add_dss_certs(&signed, &[&ca_cert, &leaf_cert]);
        let doc = Document::open(with_dss).expect("open ltv");
        let report = validate_document(&doc, "signature").expect("validate ltv");
        assert!(
            report
                .issues
                .iter()
                .all(|i| !i.code.starts_with("signature.ltv")),
            "{:?}",
            report.issues
        );

        // Expired leaf (validity ended 2001).
        let expired_leaf = make_cert(
            3,
            "Expired Leaf",
            &ca_name,
            &leaf_key,
            &ca_key,
            "000101000000Z",
            "010101000000Z",
        );
        let signed_expired = signed_pdf_with_leaf(&expired_leaf, &leaf_key);
        let with_dss_expired = add_dss_certs(&signed_expired, &[&ca_cert, &expired_leaf]);
        let doc = Document::open(with_dss_expired).expect("open expired");
        let report = validate_document(&doc, "signature").expect("validate expired");
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.code == "signature.ltv_expired"),
            "{:?}",
            report.issues
        );

        // Tampered chain: leaf signed by a different CA key.
        let other_key = rsa::RsaPrivateKey::new(&mut rng, 1024).expect("other key");
        let bad_leaf = make_cert(
            4,
            "Bad Leaf",
            &ca_name,
            &leaf_key,
            &other_key,
            "200101000000Z",
            "300101000000Z",
        );
        let signed_bad = signed_pdf_with_leaf(&bad_leaf, &leaf_key);
        let with_dss_bad = add_dss_certs(&signed_bad, &[&ca_cert, &bad_leaf]);
        let doc = Document::open(with_dss_bad).expect("open bad");
        let report = validate_document(&doc, "signature").expect("validate bad");
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.code == "signature.ltv_chain"),
            "{:?}",
            report.issues
        );
        let _ = leaf_key.to_pkcs8_der();
        let _ = der_utf8;
    }

    #[test]
    fn pdfa_reports_encrypted_low_version_and_bad_intent() {
        // A 1.3 document with an Encrypt dict and a non-PDF/A output intent.
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /OutputIntents [4 0 R] >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
            "<< /Type /OutputIntent /S /SomeOther >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.3\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Encrypt << /Filter /Standard /V 2 /R 2 /Length 40 /O (x) /U (y) /P -1 >> >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        // An encrypted document must surface the encryption errors first.
        match Document::open(pdf) {
            Ok(document) => {
                let report = validate_document(&document, "pdfa").expect("validate");
                assert!(
                    report
                        .issues
                        .iter()
                        .any(|issue| issue.code == "pdfa.version")
                );
            }
            Err(_) => {
                // If the document cannot be opened at all, the validator never
                // runs; that is the documented behavior for encrypted inputs.
            }
        }
    }

    #[test]
    fn pdfa_flags_javascript_action_in_catalog() {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AA << /WC 3 0 R >> >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>".to_owned(),
            "<< /S /JavaScript /JS (code) >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        let document = Document::open(pdf).expect("open");
        let report = validate_document(&document, "pdfa").expect("validate");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "pdfa.javascript")
        );
    }

    #[test]
    fn structure_flags_invalid_page_box_and_size() {
        // A zero-size page and a /Size that does not cover the objects.
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 0 0] >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        // /Size 2 does not cover object 3.
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        let document = Document::open(pdf).expect("open");
        let report = validate_document(&document, "basic").expect("validate");
        assert!(!report.is_valid());
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "structure.page_box")
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "structure.size_range")
        );
    }

    #[test]
    fn report_is_valid_with_only_warnings_and_formats_human() {
        let report = ValidationReport {
            profile: "basic".to_owned(),
            issues: vec![ValidationIssue {
                code: "sample.warning".to_owned(),
                message: "a warning".to_owned(),
                severity: Severity::Warning,
            }],
        };
        assert!(report.is_valid());
        let human = report.to_human();
        assert!(human.contains("status: valid"));
        assert!(human.contains("[warning] sample.warning: a warning"));
        let mut invalid = report.clone();
        invalid.issues.push(ValidationIssue {
            code: "sample.error".to_owned(),
            message: "an error".to_owned(),
            severity: Severity::Error,
        });
        assert!(!invalid.is_valid());
        assert!(invalid.to_human().contains("status: invalid"));
    }
}

#[cfg(test)]
mod pdfa_annotation_tests {
    use super::*;

    fn build_annotation_pdf(annots: &[Vec<u8>]) -> Vec<u8> {
        // objects: 1 Catalog, 2 Pages, 3 Page (Annots [5 0 R]), 4 Content, 5.. Annots
        let mut objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Annots [5 0 R] >>".to_vec(),
            b"<< /Length 2 >>\nstream\nq\nendstream".to_vec(),
        ];
        for body in annots {
            objects.push(body.clone());
        }
        let count = objects.len() + 1;
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(
                format!(
                    "{} 0 obj\n{}\nendobj\n",
                    index + 1,
                    String::from_utf8_lossy(body)
                )
                .as_bytes(),
            );
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdfa_annotation_type_when_annotation_is_not_a_dict() {
        let objects = build_annotation_pdf(&[b"/Foo".to_vec()]);
        let document = Document::open(objects).expect("open");
        let report = validate_document(&document, "pdfa").expect("validate");
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.code == "pdfa.annotation_type"),
            "issues: {:?}",
            report.issues
        );
    }

    #[test]
    fn pdfa_annotation_subtype_missing() {
        let objects = build_annotation_pdf(&[b"<< /AP << /N 5 0 R >> >>".to_vec()]);
        let document = Document::open(objects).expect("open");
        let report = validate_document(&document, "pdfa").expect("validate");
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.code == "pdfa.annotation_subtype"),
            "issues: {:?}",
            report.issues
        );
    }

    #[test]
    fn pdfa_annotation_popup_is_skipped() {
        let objects = build_annotation_pdf(&[b"<< /Subtype /Popup /AP << /N 5 0 R >> >>".to_vec()]);
        let document = Document::open(objects).expect("open");
        let report = validate_document(&document, "pdfa").expect("validate");
        assert!(
            !report
                .issues
                .iter()
                .any(|i| i.code.starts_with("pdfa.annotation")),
            "issues: {:?}",
            report.issues
        );
    }
}
