//! Upload gate: only ISO 16739-1 IFC (`.ifc`), DWG and DXF, checked by magic bytes and file structure.
//! Mirrors `strataiq_studio.ingestion.source_format`; both sides reject the same files with the same reasons.

use serde::Serialize;

use crate::error::AppError;

const STEP_MAGIC: &str = "ISO-10303-21;";
const STEP_END: &str = "END-ISO-10303-21;";
const STEP_REQUIRED_ENTRIES: [&str; 3] = ["FILE_DESCRIPTION", "FILE_NAME", "FILE_SCHEMA"];
const BINARY_DXF_SENTINEL: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\x00";
const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";
const HEAD_BYTES: usize = 64 * 1024;
const TAIL_BYTES: usize = 4 * 1024;
pub const ALLOWED_LABEL: &str = "ISO 16739-1 IFC (.ifc), DWG (.dwg) or DXF (.dxf)";

const DWG_VERSIONS: [(&str, &str); 6] = [
    ("AC1015", "AutoCAD 2000"),
    ("AC1018", "AutoCAD 2004"),
    ("AC1021", "AutoCAD 2007"),
    ("AC1024", "AutoCAD 2010"),
    ("AC1027", "AutoCAD 2013"),
    ("AC1032", "AutoCAD 2018"),
];
const IFC_SCHEMAS: [(&str, &str); 5] = [
    ("IFC2X3", "IFC2X3"),
    ("IFC4", "IFC4"),
    ("IFC4X3", "IFC4X3"),
    ("IFC4X3_ADD1", "IFC4X3"),
    ("IFC4X3_ADD2", "IFC4X3"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SourceFormat {
    Ifc,
    Dwg,
    Dxf,
}

impl SourceFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ifc => "IFC",
            Self::Dwg => "DWG",
            Self::Dxf => "DXF",
        }
    }

    /// The approved format an extension claims; `.obj`, `.fbx`, `.stl`, `.blend` and the rest are rejected.
    pub fn from_filename(filename: &str) -> Option<Self> {
        let extension = filename.rsplit_once('.')?.1.to_ascii_lowercase();
        match extension.as_str() {
            "ifc" => Some(Self::Ifc),
            "dwg" => Some(Self::Dwg),
            "dxf" => Some(Self::Dxf),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceSignature {
    pub format: SourceFormat,
    pub schema_version: String,
    pub description: String,
}

fn fail(name: &str, message: impl std::fmt::Display) -> AppError {
    AppError::UnprocessableSource(format!("'{name}' {message}"))
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes)
}

fn is_dwg_magic(head: &[u8]) -> bool {
    head.len() >= 6 && head.starts_with(b"AC") && head[2..6].iter().all(u8::is_ascii_digit)
}

fn starts_ascii_dxf(head: &[u8]) -> bool {
    let mut lines = latin1(strip_bom(head))
        .lines()
        .take(2)
        .map(|line| line.trim().to_owned())
        .collect::<Vec<_>>()
        .into_iter();
    lines.next().as_deref() == Some("0") && lines.next().as_deref() == Some("SECTION")
}

fn sniff(head: &[u8]) -> Option<SourceFormat> {
    if latin1(strip_bom(head)).trim_start().starts_with(STEP_MAGIC) {
        Some(SourceFormat::Ifc)
    } else if is_dwg_magic(head) {
        Some(SourceFormat::Dwg)
    } else if head.starts_with(BINARY_DXF_SENTINEL) || starts_ascii_dxf(head) {
        Some(SourceFormat::Dxf)
    } else {
        None
    }
}

fn validate_ifc(name: &str, head: &[u8], tail: &[u8]) -> Result<SourceSignature, AppError> {
    let text = latin1(strip_bom(head));
    let text = text.trim_start();
    if !text.starts_with(STEP_MAGIC) {
        return Err(fail(
            name,
            format!("is not an ISO 10303-21 STEP physical file: it must start with '{STEP_MAGIC}'"),
        ));
    }
    let header_start = text.find("HEADER;").ok_or_else(|| {
        fail(
            name,
            "has no complete ISO 10303-21 HEADER; ... ENDSEC; section in its first 64 KiB",
        )
    })?;
    let header_len = text[header_start..].find("ENDSEC;").ok_or_else(|| {
        fail(
            name,
            "has no complete ISO 10303-21 HEADER; ... ENDSEC; section in its first 64 KiB",
        )
    })?;
    let header = text[header_start..header_start + header_len].to_ascii_uppercase();
    let missing: Vec<&str> = STEP_REQUIRED_ENTRIES
        .into_iter()
        .filter(|entry| !header.contains(entry))
        .collect();
    if !missing.is_empty() {
        return Err(fail(
            name,
            format!(
                "has an incomplete STEP header: missing {}",
                missing.join(", ")
            ),
        ));
    }
    let declared = declared_schema(&header);
    let schema = IFC_SCHEMAS
        .iter()
        .find(|(raw, _)| *raw == declared)
        .map(|(_, family)| *family)
        .ok_or_else(|| {
            fail(
                name,
                format!("declares FILE_SCHEMA(('{declared}')); only IFC2X3, IFC4 and IFC4X3 (ISO 16739-1) are accepted"),
            )
        })?;
    if !text[header_start + header_len..].contains("DATA;") {
        return Err(fail(name, "has no DATA; section after its STEP header"));
    }
    if !latin1(tail).contains(STEP_END) {
        return Err(fail(
            name,
            format!("is truncated or corrupted: the '{STEP_END}' terminator is missing"),
        ));
    }
    Ok(SourceSignature {
        format: SourceFormat::Ifc,
        schema_version: schema.to_owned(),
        description: format!("ISO 16739-1 {declared} (ISO 10303-21 STEP)"),
    })
}

/// The first quoted name inside `FILE_SCHEMA((...))`, upper-cased; empty when absent.
fn declared_schema(header: &str) -> String {
    header
        .find("FILE_SCHEMA")
        .and_then(|at| {
            let rest = &header[at..];
            let open = rest.find('\'')?;
            let close = rest[open + 1..].find('\'')?;
            Some(rest[open + 1..open + 1 + close].trim().to_owned())
        })
        .unwrap_or_default()
}

fn validate_dwg(name: &str, head: &[u8]) -> Result<SourceSignature, AppError> {
    let version = latin1(&head[..head.len().min(6)]);
    match DWG_VERSIONS.iter().find(|(code, _)| *code == version) {
        Some((code, release)) => Ok(SourceSignature {
            format: SourceFormat::Dwg,
            schema_version: (*code).to_owned(),
            description: format!("DWG {release} ({code})"),
        }),
        None => {
            let shown = if is_dwg_magic(head) {
                version
            } else {
                format!("{:?}", &head[..head.len().min(6)])
            };
            Err(fail(
                name,
                format!("has DWG header {shown}; only AC1015-AC1032 (AutoCAD 2000 to 2018 file formats) are supported"),
            ))
        }
    }
}

fn validate_ascii_dxf(name: &str, data: &[u8]) -> Result<SourceSignature, AppError> {
    let text = latin1(strip_bom(data));
    let mut lines = text.lines();
    let mut sections: Vec<String> = Vec::new();
    let mut version = String::new();
    let mut last: Option<(i64, String)> = None;
    let (mut expect_name, mut expect_version) = (false, false);
    let mut line_number = 0usize;
    let invalid = |reason: String| fail(name, format!("is not a valid ASCII DXF: {reason}"));
    while let Some(code_line) = lines.next() {
        line_number += 1;
        let value = lines.next().ok_or_else(|| {
            invalid(format!(
                "line {line_number} has a group code without a value"
            ))
        })?;
        let code: i64 = code_line.trim().parse().map_err(|_| {
            let shown: String = code_line.trim().chars().take(20).collect();
            invalid(format!(
                "line {line_number} has group code {shown:?}, which is not an integer"
            ))
        })?;
        let value = value.trim().to_owned();
        if line_number == 1 && (code, value.as_str()) != (0, "SECTION") {
            return Err(invalid(
                "it does not start with a 0/SECTION group".to_owned(),
            ));
        }
        if expect_name {
            if code != 2 {
                return Err(invalid(format!(
                    "line {line_number}: a SECTION is not followed by its name (group 2)"
                )));
            }
            sections.push(value.clone());
        }
        if expect_version && code == 1 {
            version.clone_from(&value);
        }
        expect_name = (code, value.as_str()) == (0, "SECTION");
        expect_version = (code, value.as_str()) == (9, "$ACADVER");
        last = Some((code, value));
        line_number += 1;
    }
    if !sections.iter().any(|s| s == "ENTITIES") {
        return Err(fail(
            name,
            format!(
                "is not a valid DXF: it has no ENTITIES section (sections found: {sections:?})"
            ),
        ));
    }
    if last != Some((0, "EOF".to_owned())) {
        return Err(fail(
            name,
            "is truncated or corrupted: it does not end with the 0/EOF group",
        ));
    }
    let label = if version.is_empty() {
        "no $ACADVER".to_owned()
    } else {
        version.clone()
    };
    Ok(SourceSignature {
        format: SourceFormat::Dxf,
        schema_version: if version.is_empty() {
            "DXF".to_owned()
        } else {
            version
        },
        description: format!("DXF ASCII ({label})"),
    })
}

fn validate_binary_dxf(name: &str, data: &[u8], tail: &[u8]) -> Result<SourceSignature, AppError> {
    if !data.windows(9).any(|window| window == b"ENTITIES\x00") {
        return Err(fail(
            name,
            "is not a valid binary DXF: it has no ENTITIES section",
        ));
    }
    let trimmed = tail
        .iter()
        .rposition(|&b| b != 0)
        .map_or(&tail[..0], |end| &tail[..=end]);
    if !trimmed.ends_with(b"EOF") {
        return Err(fail(
            name,
            "is truncated or corrupted: the binary DXF does not end with EOF",
        ));
    }
    Ok(SourceSignature {
        format: SourceFormat::Dxf,
        schema_version: "DXF".to_owned(),
        description: "DXF binary".to_owned(),
    })
}

/// Checks magic bytes and file structure, not just the extension; spoofed or corrupted files fail with 422.
pub fn validate_source(filename: &str, data: &[u8]) -> Result<SourceSignature, AppError> {
    let expected = SourceFormat::from_filename(filename).ok_or_else(|| {
        fail(
            filename,
            format!("is not an approved source format: only {ALLOWED_LABEL} files are accepted"),
        )
    })?;
    if data.is_empty() {
        return Err(fail(filename, "is empty"));
    }
    let head = &data[..data.len().min(HEAD_BYTES)];
    let tail = &data[data.len().saturating_sub(TAIL_BYTES)..];
    if let Some(actual) = sniff(head).filter(|actual| *actual != expected) {
        let extension = filename
            .rsplit_once('.')
            .map_or("", |(_, e)| e)
            .to_ascii_lowercase();
        return Err(fail(
            filename,
            format!(
                "has a .{extension} extension but its content is a {} file; rename it or export the intended format",
                actual.as_str()
            ),
        ));
    }
    match expected {
        SourceFormat::Ifc => validate_ifc(filename, head, tail),
        SourceFormat::Dwg => validate_dwg(filename, head),
        SourceFormat::Dxf if head.starts_with(BINARY_DXF_SENTINEL) => {
            validate_binary_dxf(filename, data, tail)
        }
        SourceFormat::Dxf => validate_ascii_dxf(filename, data),
    }
}
