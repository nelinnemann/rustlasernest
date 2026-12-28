//! PDMFABEXPORT filename metadata parser.
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use crate::model::LaserNestError;

#[derive(Clone, Debug)]
pub struct ParsedName {
    pub item: String,
    pub description: String,
    pub material: String,
    pub thickness_mm: f64,
    pub quantity: usize,
}

fn name_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(?P<item>.+?)_(?P<description>.+)_(?P<thickness>\d+(?:[.,]\d+)?)mm_(?P<material>[^_]+)_(?P<quantity>\d+)\s*stk$",
        )
        .expect("filename regex is valid")
    })
}

/// Parse `<item>_<description>_<thickness>mm_<material>_<quantity>stk.dxf`.
pub fn parse_dxf_filename(path: &Path) -> Result<ParsedName, LaserNestError> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| LaserNestError::input(format!("{}: invalid filename", path.display())))?;
    if !name.to_ascii_lowercase().ends_with(".dxf") {
        return Err(LaserNestError::input(format!("{name}: not a DXF file")));
    }
    let stem = &name[..name.len() - 4];
    let caps = name_regex().captures(stem).ok_or_else(|| {
        LaserNestError::input(format!(
            "{name}: filename does not match '<item>_<description>_<thickness>mm_<material>_<quantity>stk.dxf'"
        ))
    })?;
    let thickness_text = caps.name("thickness").unwrap().as_str().replace(',', ".");
    let thickness_mm: f64 = thickness_text
        .parse()
        .map_err(|_| LaserNestError::input(format!("{name}: invalid thickness")))?;
    let quantity: usize = caps
        .name("quantity")
        .unwrap()
        .as_str()
        .parse()
        .map_err(|_| LaserNestError::input(format!("{name}: invalid quantity")))?;
    if !thickness_mm.is_finite() || thickness_mm <= 0.0 {
        return Err(LaserNestError::input(format!(
            "{name}: thickness must be greater than zero"
        )));
    }
    if quantity == 0 {
        return Err(LaserNestError::input(format!(
            "{name}: quantity must be at least 1"
        )));
    }
    let description = caps
        .name("description")
        .unwrap()
        .as_str()
        .replace('_', " ")
        .trim()
        .to_string();
    Ok(ParsedName {
        item: caps.name("item").unwrap().as_str().to_string(),
        description,
        material: caps.name("material").unwrap().as_str().to_string(),
        thickness_mm,
        quantity,
    })
}

/// Canonical material label for grouping and reports.
///
/// PDMFABEXPORT sometimes writes `Steel` into the filename for a part whose
/// actual material is S235JR (confirmed on the 4 mm `10030` export).  Grouping
/// it separately would cost an extra sheet and misstate the material on the
/// cutting documents, so map that legacy label to `S235JR`.  All other material
/// tokens are preserved exactly.
pub fn canonical_material(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("steel") {
        "S235JR".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(name: &str) -> ParsedName {
        parse_dxf_filename(Path::new(name)).unwrap()
    }

    #[test]
    fn parses_real_names() {
        let n = parse("10019_Sideplade_v._Askeudløb_6mm_S235JR_8stk.dxf");
        assert_eq!(n.item, "10019");
        assert_eq!(n.thickness_mm, 6.0);
        assert_eq!(n.material, "S235JR");
        assert_eq!(n.quantity, 8);
        let n = parse("10088_Bukket_Topplade_v._Askeudløb_2000mm_4mm_S235JR_4stk.dxf");
        assert_eq!(n.item, "10088");
        assert_eq!(n.thickness_mm, 4.0);
        let n = parse("10203_Bukket_Spændeplade_f._Børste_Lang_1.5mm_S235JR_45stk.dxf");
        assert_eq!(n.thickness_mm, 1.5);
        let n = parse("10228_Strammebånd_f._Tryktank_1mm_DX51D+Z275_20stk.dxf");
        assert_eq!(n.material, "DX51D+Z275");
        let n = parse("PN-010334_Bukket_Side_4mm_S235JR_4stk.DXF");
        assert_eq!(n.item, "PN-010334");
    }

    #[test]
    fn rejects_bad_names() {
        for name in [
            "part.dxf",
            "10019_Sideplade_6mm_S235JR.dxf",
            "10019_Sideplade_6mm_S235JR_0stk.dxf",
            "10019_Sideplade_0mm_S235JR_8stk.dxf",
            "10019_Sideplade_6mm_S235JR_8stk.pdf",
        ] {
            assert!(
                parse_dxf_filename(Path::new(name)).is_err(),
                "{name} should be rejected"
            );
        }
    }

    #[test]
    fn steel_label_is_grouped_as_s235jr() {
        assert_eq!(canonical_material("Steel"), "S235JR");
        assert_eq!(canonical_material("steel"), "S235JR");
        assert_eq!(canonical_material(" S235JR "), "S235JR");
        assert_eq!(canonical_material("DX51D+Z275"), "DX51D+Z275");
    }
}
