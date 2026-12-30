use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

pub const QTO_FILENAME: &str = "qto.json";
pub const QTO_SCHEMA_VERSION: &str = "1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    M,
    M2,
    M3,
    Kg,
    Nos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Basis {
    ExplicitIfc,
    Measured,
    Rule,
    DefaultConst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ElementKind {
    Wall,
    Slab,
    Roof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum CheckStatus {
    Pass,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleTableRef {
    pub id: String,
    pub version: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QtoLayer {
    pub name: String,
    pub thickness_m: f64,
    pub basis: Basis,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialItem {
    pub item_id: String,
    pub description: String,
    pub quantity: f64,
    pub unit: Unit,
    pub formula_id: String,
    pub rule_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QtoCheck {
    pub check_id: String,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementQto {
    pub element_id: String,
    pub global_id: Option<String>,
    pub kind: ElementKind,
    pub storey_id: String,
    pub classification: String,
    pub classification_rule_id: String,
    pub classification_basis: Basis,
    pub thickness_m: f64,
    pub gross_area_sqm: f64,
    pub deducted_area_sqm: f64,
    pub net_area_sqm: f64,
    pub volume_m3: f64,
    #[serde(default)]
    pub slope_deg: Option<f64>,
    #[serde(default)]
    pub true_area_sqm: Option<f64>,
    pub layers: Vec<QtoLayer>,
    pub items: Vec<MaterialItem>,
    #[serde(default)]
    pub checks: Vec<QtoCheck>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregatedItem {
    pub item_id: String,
    pub description: String,
    pub quantity: f64,
    pub unit: Unit,
    pub formula_ids: Vec<String>,
    pub element_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QtoTotals {
    pub wall_net_area_sqm: f64,
    pub wall_volume_m3: f64,
    pub slab_net_area_sqm: f64,
    pub slab_volume_m3: f64,
    pub roof_true_area_sqm: f64,
    pub roof_volume_m3: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QtoSummary {
    pub rule_table: RuleTableRef,
    pub wall_count: u32,
    pub slab_count: u32,
    pub roof_count: u32,
    pub item_count: u32,
    pub class_counts: BTreeMap<String, u32>,
    pub totals: QtoTotals,
    pub assumption_count: u32,
    pub warning_count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QtoSchedule {
    pub schema_version: String,
    pub rule_table: RuleTableRef,
    pub strict: bool,
    pub elements: Vec<ElementQto>,
    pub aggregated: Vec<AggregatedItem>,
    pub class_counts: BTreeMap<String, u32>,
    pub totals: QtoTotals,
    pub assumptions: Vec<String>,
    pub warnings: Vec<String>,
}

fn invalid(reason: String) -> AppError {
    AppError::UnprocessableSource(format!("{QTO_FILENAME} is invalid: {reason}"))
}

fn non_negative(field: &str, value: f64) -> AppResult<()> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(invalid(format!(
            "{field} must be a non-negative number, got {value}"
        )))
    }
}

impl QtoTotals {
    fn validate(&self) -> AppResult<()> {
        non_negative("totals.wall_net_area_sqm", self.wall_net_area_sqm)?;
        non_negative("totals.wall_volume_m3", self.wall_volume_m3)?;
        non_negative("totals.slab_net_area_sqm", self.slab_net_area_sqm)?;
        non_negative("totals.slab_volume_m3", self.slab_volume_m3)?;
        non_negative("totals.roof_true_area_sqm", self.roof_true_area_sqm)?;
        non_negative("totals.roof_volume_m3", self.roof_volume_m3)
    }
}

impl ElementQto {
    fn validate(&self) -> AppResult<()> {
        let id = &self.element_id;
        non_negative(&format!("element {id}: thickness_m"), self.thickness_m)?;
        non_negative(
            &format!("element {id}: gross_area_sqm"),
            self.gross_area_sqm,
        )?;
        non_negative(
            &format!("element {id}: deducted_area_sqm"),
            self.deducted_area_sqm,
        )?;
        non_negative(&format!("element {id}: net_area_sqm"), self.net_area_sqm)?;
        non_negative(&format!("element {id}: volume_m3"), self.volume_m3)?;
        if let Some(area) = self.true_area_sqm {
            non_negative(&format!("element {id}: true_area_sqm"), area)?;
        }
        if let Some(slope) = self.slope_deg {
            if !slope.is_finite() {
                return Err(invalid(format!("element {id}: slope_deg must be finite")));
            }
        }
        for layer in &self.layers {
            non_negative(
                &format!("element {id}: layer {} thickness_m", layer.name),
                layer.thickness_m,
            )?;
        }
        for item in &self.items {
            non_negative(
                &format!("element {id}: item {} quantity", item.item_id),
                item.quantity,
            )?;
        }
        Ok(())
    }
}

impl QtoSchedule {
    /// Parses and validates `qto.json`; any deviation from the contract is an error, never a default.
    pub fn from_json(bytes: &[u8]) -> AppResult<Self> {
        let schedule: Self = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
        schedule.validate()?;
        Ok(schedule)
    }

    fn validate(&self) -> AppResult<()> {
        if self.schema_version != QTO_SCHEMA_VERSION {
            return Err(invalid(format!(
                "unsupported schema_version {:?}, expected {QTO_SCHEMA_VERSION:?}",
                self.schema_version
            )));
        }
        let sha = &self.rule_table.sha256;
        if sha.len() != 64 || !sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(invalid(
                "rule_table.sha256 must be 64 lowercase hex characters".to_owned(),
            ));
        }
        self.totals.validate()?;
        for element in &self.elements {
            element.validate()?;
        }
        for item in &self.aggregated {
            non_negative(
                &format!("aggregated item {} quantity", item.item_id),
                item.quantity,
            )?;
        }
        Ok(())
    }

    pub fn summary(&self) -> QtoSummary {
        let count = |kind| {
            let n = self.elements.iter().filter(|e| e.kind == kind).count();
            u32::try_from(n).unwrap_or(u32::MAX)
        };
        let len = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        QtoSummary {
            rule_table: self.rule_table.clone(),
            wall_count: count(ElementKind::Wall),
            slab_count: count(ElementKind::Slab),
            roof_count: count(ElementKind::Roof),
            item_count: len(self.aggregated.len()),
            class_counts: self.class_counts.clone(),
            totals: self.totals.clone(),
            assumption_count: len(self.assumptions.len()),
            warning_count: len(self.warnings.len()),
        }
    }
}
