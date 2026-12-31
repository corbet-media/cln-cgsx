//! Brief types, JSON Schemas, and all-faults-at-once validation for `table.sheet` and
//! `table.model`.

use std::collections::{BTreeMap, BTreeSet};

use cgs::noun::{Rights, ThirdParty};
use cgs::{Refusal, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const KIND_SHEET: &str = "table.sheet";
pub const KIND_MODEL: &str = "table.model";

/// Third-party rights entry declared on the brief.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BriefThirdParty {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub what: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub license: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub source: String,
}

/// Rights carried into `CreationInfo.rights`, stated explicitly by whoever orders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BriefRights {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub holder: String,
    /// An SPDX licence expression.
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub license: String,
    /// ISO 3166-1 alpha-2 codes, or `001` for the world.
    #[schemars(length(min = 1))]
    pub territories: Vec<String>,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub audience: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub third_party: Vec<BriefThirdParty>,
}

impl BriefRights {
    fn collect_faults(&self, faults: &mut Vec<String>) {
        if self.holder.trim().is_empty() {
            faults.push("rights.holder: must not be blank (state the rights holder)".to_owned());
        }
        if self.license.trim().is_empty() {
            faults.push("rights.license: must not be blank (state an SPDX licence)".to_owned());
        }
        if self.audience.trim().is_empty() {
            faults.push("rights.audience: must not be blank (state intended audience)".to_owned());
        }
        if self.territories.is_empty() || self.territories.iter().any(|t| t.trim().is_empty()) {
            faults.push(
                "rights.territories: list at least one territory (e.g. [\"001\"])".to_owned(),
            );
        }
        for (i, tp) in self.third_party.iter().enumerate() {
            if tp.what.trim().is_empty() {
                faults.push(format!("rights.thirdParty[{i}].what: must not be blank"));
            }
            if tp.license.trim().is_empty() {
                faults.push(format!("rights.thirdParty[{i}].license: must not be blank"));
            }
            if tp.source.trim().is_empty() {
                faults.push(format!("rights.thirdParty[{i}].source: must not be blank"));
            }
        }
    }

    pub fn to_cgs_rights(&self) -> Rights {
        Rights {
            holder: self.holder.clone(),
            license: self.license.clone(),
            territories: self.territories.clone(),
            audience: self.audience.clone(),
            third_party: self
                .third_party
                .iter()
                .map(|tp| ThirdParty {
                    what: tp.what.clone(),
                    license: tp.license.clone(),
                    source: tp.source.clone(),
                })
                .collect(),
        }
    }
}

/// Output format for the code-computed `table` role (`KINDS.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TableFormat {
    #[default]
    Csv,
    Json,
}

impl TableFormat {
    pub fn media_type(self) -> &'static str {
        match self {
            TableFormat::Csv => "text/csv",
            TableFormat::Json => "application/json",
        }
    }
}

/// Landmark role matching `KINDS.md` marks for `cgsx` (`sheet`, `cell-range`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MarkRole {
    Sheet,
    CellRange,
}

/// Data type of one table column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ColumnType {
    #[default]
    Text,
    Number,
    Currency,
    Percent,
    Integer,
    Date,
    Boolean,
}

/// One typed column in a sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColumnSpec {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub id: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub header: String,
    #[serde(default)]
    pub kind: ColumnType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
}

/// Rich cell specification when a cell carries explicit formula, format, or note metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CellObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<CellScalar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Scalar literal cell value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum CellScalar {
    Bool(bool),
    Number(f64),
    Text(String),
}

/// Cell input inside a row or total row: scalar, formula string (`=...`), null, or rich object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum CellInput {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    Object(CellObject),
}

/// Summary or total row placed after data rows on a sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SummaryRowSpec {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub label: String,
    pub cells: BTreeMap<String, CellInput>,
}

/// Named range mark and Excel defined name on a sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NamedRangeSpec {
    #[schemars(length(min = 1), regex(pattern = r"^[A-Za-z_][A-Za-z0-9_.]*$"))]
    pub name: String,
    #[schemars(length(min = 2), regex(pattern = r"\S"))]
    pub range: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}

/// One worksheet definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SheetSpec {
    #[schemars(length(min = 1), regex(pattern = r"^[a-z0-9][a-z0-9-]*$"))]
    pub id: String,
    #[schemars(length(min = 1, max = 31), regex(pattern = r"\S"))]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freeze_row: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freeze_col: Option<u32>,
    #[schemars(length(min = 1))]
    pub columns: Vec<ColumnSpec>,
    #[serde(default)]
    pub rows: Vec<BTreeMap<String, CellInput>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub totals: Vec<SummaryRowSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named_ranges: Vec<NamedRangeSpec>,
}

/// One series extracted from a sheet column for a contracted `graphic.chart` part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartSeriesSpec {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub name: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub y_column: String,
    #[serde(default)]
    pub highlight: bool,
}

/// Chart family matching `cgsg`'s `graphic.chart`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    Bar,
    Line,
    Area,
    Scatter,
}

impl ChartKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChartKind::Bar => "bar",
            ChartKind::Line => "line",
            ChartKind::Area => "area",
            ChartKind::Scatter => "scatter",
        }
    }
}

/// Optional `graphic.chart` part contracted out through `make.parts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartPartSpec {
    #[schemars(length(min = 1), regex(pattern = r"^[a-z0-9][a-z0-9-]*$"))]
    pub role: String,
    pub chart: ChartKind,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub title: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub takeaway: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_label: Option<String>,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub sheet: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub x_column: String,
    #[schemars(length(min = 1))]
    pub series: Vec<ChartSeriesSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered: Option<bool>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rough: Option<bool>,
}

/// Brief for `table.sheet`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SheetBrief {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub title: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub summary: String,
    #[serde(default)]
    pub table_format: TableFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[schemars(length(min = 1))]
    pub sheets: Vec<SheetSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub charts: Vec<ChartPartSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
    pub rights: BriefRights,
}

/// Numeric assumption/driver on a `table.model` `Assumptions` sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssumptionSpec {
    #[schemars(length(min = 1), regex(pattern = r"^[A-Za-z_][A-Za-z0-9_]*$"))]
    pub id: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub label: String,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Expected outcome of a `table.model` integrity/balance check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ModelCheckExpect {
    Zero,
    True,
}

/// Reconciliation or balance check formula on a `table.model`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelCheckSpec {
    #[schemars(length(min = 1), regex(pattern = r"^[a-z0-9][a-z0-9-]*$"))]
    pub id: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub label: String,
    #[schemars(length(min = 2), regex(pattern = r"^="))]
    pub formula: String,
    pub expect: ModelCheckExpect,
}

/// Scenario override for sensitivity comparison on a `table.model`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScenarioSpec {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub name: String,
    pub overrides: BTreeMap<String, f64>,
}

/// Brief for `table.model`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelBrief {
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub title: String,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub summary: String,
    #[serde(default)]
    pub table_format: TableFormat,
    #[schemars(length(min = 1), regex(pattern = r"\S"))]
    pub currency: String,
    #[schemars(length(min = 1))]
    pub assumptions: Vec<AssumptionSpec>,
    #[schemars(length(min = 1))]
    pub sheets: Vec<SheetSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenarios: Vec<ScenarioSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<ModelCheckSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub charts: Vec<ChartPartSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
    pub rights: BriefRights,
}

impl SheetBrief {
    pub fn from_map(map: &Map<String, Value>, rough: bool) -> Result<Self> {
        let brief: SheetBrief = serde_json::from_value(Value::Object(map.clone()))
            .map_err(|e| Refusal::invalid(format!("brief: {e}")))?;
        brief.validate(rough)?;
        Ok(brief)
    }

    pub fn validate(&self, rough: bool) -> Result<()> {
        let mut faults = Vec::new();
        if self.title.trim().is_empty() {
            faults.push("title: must not be blank (state a short table title)".to_owned());
        }
        if self.summary.trim().is_empty() {
            faults.push("summary: must not be blank (state what the table shows)".to_owned());
        }
        if let Some(c) = &self.currency
            && c.trim().is_empty()
        {
            faults
                .push("currency: must not be blank when set (e.g. \"CHF\" or \"USD\")".to_owned());
        }
        validate_common(
            &self.sheets,
            &self.charts,
            &self.alt,
            &self.people,
            &self.rights,
            rough,
            &[],
            &BTreeSet::new(),
            &mut faults,
        );
        if faults.is_empty() {
            Ok(())
        } else {
            Err(Refusal::invalid(faults.join("; ")))
        }
    }
}

impl ModelBrief {
    pub fn from_map(map: &Map<String, Value>, rough: bool) -> Result<Self> {
        let brief: ModelBrief = serde_json::from_value(Value::Object(map.clone()))
            .map_err(|e| Refusal::invalid(format!("brief: {e}")))?;
        brief.validate(rough)?;
        Ok(brief)
    }

    pub fn validate(&self, rough: bool) -> Result<()> {
        let mut faults = Vec::new();
        if self.title.trim().is_empty() {
            faults.push("title: must not be blank (state the model title)".to_owned());
        }
        if self.summary.trim().is_empty() {
            faults.push("summary: must not be blank (state what the model computes)".to_owned());
        }
        if self.currency.trim().is_empty() {
            faults.push("currency: must not be blank (e.g. \"CHF\", \"USD\", \"EUR\")".to_owned());
        }
        if self.assumptions.is_empty() {
            faults.push("assumptions: list at least one model assumption/driver".to_owned());
        }
        let mut assumption_ids = BTreeSet::new();
        let mut assumption_ids_lower = BTreeSet::new();
        for (i, a) in self.assumptions.iter().enumerate() {
            if let Err(msg) = validate_defined_name(&a.id) {
                faults.push(format!("assumptions[{i}].id {:?}: {msg}", a.id));
            } else {
                assumption_ids.insert(a.id.as_str());
                if !assumption_ids_lower.insert(a.id.to_ascii_lowercase()) {
                    faults.push(format!(
                        "assumptions[{i}].id {:?}: duplicate assumption id (case-insensitive)",
                        a.id
                    ));
                }
            }
            if a.label.trim().is_empty() {
                faults.push(format!("assumptions[{i}].label: must not be blank"));
            }
            if !a.value.is_finite() {
                faults.push(format!("assumptions[{i}].value: must be a finite number"));
            }
        }
        for (i, s) in self.sheets.iter().enumerate() {
            if s.name.eq_ignore_ascii_case("Assumptions")
                || s.name.eq_ignore_ascii_case("Scenarios")
                || s.name.eq_ignore_ascii_case("Checks")
            {
                faults.push(format!(
                    "sheets[{i}].name {:?}: reserved generated sheet name in table.model",
                    s.name
                ));
            }
        }
        let mut scen_names = BTreeSet::new();
        for (i, sc) in self.scenarios.iter().enumerate() {
            if sc.name.trim().is_empty() {
                faults.push(format!("scenarios[{i}].name: must not be blank"));
            } else if !scen_names.insert(sc.name.to_ascii_lowercase()) {
                faults.push(format!(
                    "scenarios[{i}].name {:?}: duplicate scenario name",
                    sc.name
                ));
            }
            if sc.overrides.is_empty() {
                faults.push(format!(
                    "scenarios[{i}].overrides: provide at least one assumption override"
                ));
            }
            for (k, v) in &sc.overrides {
                if !assumption_ids.contains(k.as_str()) {
                    faults.push(format!(
                        "scenarios[{i}].overrides[{k:?}]: unknown assumption id"
                    ));
                }
                if !v.is_finite() {
                    faults.push(format!(
                        "scenarios[{i}].overrides[{k:?}]: override must be finite"
                    ));
                }
            }
        }
        let mut chk_ids = BTreeSet::new();
        for (i, chk) in self.checks.iter().enumerate() {
            if !cgs::noun::is_plain_name(&chk.id) {
                faults.push(format!(
                    "checks[{i}].id {:?}: use lowercase letters, digits, and hyphens",
                    chk.id
                ));
            } else if !chk_ids.insert(chk.id.as_str()) {
                faults.push(format!("checks[{i}].id {:?}: duplicate check id", chk.id));
            }
            if chk.label.trim().is_empty() {
                faults.push(format!("checks[{i}].label: must not be blank"));
            }
            if !chk.formula.starts_with('=') || chk.formula[1..].trim().is_empty() {
                faults.push(format!(
                    "checks[{i}].formula: start with '=' and write a non-empty formula"
                ));
            }
        }
        let mut active_reserved = Vec::new();
        if !self.assumptions.is_empty() {
            active_reserved.push("Assumptions");
        }
        if !self.scenarios.is_empty() {
            active_reserved.push("Scenarios");
        }
        if !self.checks.is_empty() {
            active_reserved.push("Checks");
        }
        validate_common(
            &self.sheets,
            &self.charts,
            &self.alt,
            &self.people,
            &self.rights,
            rough,
            &active_reserved,
            &assumption_ids_lower,
            &mut faults,
        );
        if faults.is_empty() {
            Ok(())
        } else {
            Err(Refusal::invalid(faults.join("; ")))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_common(
    sheets: &[SheetSpec],
    charts: &[ChartPartSpec],
    alt: &Option<BTreeMap<String, String>>,
    people: &[String],
    rights: &BriefRights,
    rough: bool,
    reserved_sheets: &[&str],
    assumption_ids_lower: &BTreeSet<String>,
    faults: &mut Vec<String>,
) {
    if sheets.is_empty() {
        faults.push("sheets: provide at least one sheet".to_owned());
    }
    let mut sheet_ids = BTreeSet::new();
    let mut sheet_names = BTreeSet::new();
    let mut sheet_cols: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut defined_names: BTreeSet<String> = BTreeSet::new();

    for (si, sheet) in sheets.iter().enumerate() {
        if !cgs::noun::is_plain_name(&sheet.id) {
            faults.push(format!(
                "sheets[{si}].id {:?}: use lowercase letters, digits, and hyphens",
                sheet.id
            ));
        } else if !sheet_ids.insert(sheet.id.as_str()) {
            faults.push(format!(
                "sheets[{si}].id {:?}: duplicate sheet id",
                sheet.id
            ));
        }
        if let Some(err) = invalid_excel_sheet_name(&sheet.name) {
            faults.push(format!("sheets[{si}].name {:?}: {err}", sheet.name));
        } else if !sheet_names.insert(sheet.name.to_ascii_lowercase()) {
            faults.push(format!(
                "sheets[{si}].name {:?}: duplicate sheet name (case-insensitive)",
                sheet.name
            ));
        }
        if sheet.columns.is_empty() {
            faults.push(format!("sheets[{si}].columns: add at least one column"));
        }
        let mut col_ids = BTreeSet::new();
        for (ci, col) in sheet.columns.iter().enumerate() {
            if col.id.trim().is_empty() {
                faults.push(format!("sheets[{si}].columns[{ci}].id: must not be blank"));
            } else if !col_ids.insert(col.id.as_str()) {
                faults.push(format!(
                    "sheets[{si}].columns[{ci}].id {:?}: duplicate column id",
                    col.id
                ));
            }
            if col.header.trim().is_empty() {
                faults.push(format!(
                    "sheets[{si}].columns[{ci}].header: must not be blank"
                ));
            }
            if let Some(w) = col.width
                && (!w.is_finite() || w <= 0.0)
            {
                faults.push(format!(
                    "sheets[{si}].columns[{ci}].width: must be > 0 when set"
                ));
            }
        }
        if sheet.rows.is_empty() && !rough {
            faults.push(format!(
                "sheets[{si}].rows: provide at least one row (or set order.rough = true)"
            ));
        }
        for (ri, row) in sheet.rows.iter().enumerate() {
            for (k, cell) in row {
                if !col_ids.contains(k.as_str()) {
                    faults.push(format!("sheets[{si}].rows[{ri}]: unknown column id {k:?}"));
                }
                validate_cell(&format!("sheets[{si}].rows[{ri}][{k:?}]"), cell, faults);
            }
        }
        for (ti, tot) in sheet.totals.iter().enumerate() {
            if tot.label.trim().is_empty() {
                faults.push(format!(
                    "sheets[{si}].totals[{ti}].label: must not be blank"
                ));
            }
            for (k, cell) in &tot.cells {
                if !col_ids.contains(k.as_str()) {
                    faults.push(format!(
                        "sheets[{si}].totals[{ti}].cells: unknown column id {k:?}"
                    ));
                }
                validate_cell(
                    &format!("sheets[{si}].totals[{ti}].cells[{k:?}]"),
                    cell,
                    faults,
                );
            }
        }
        for (ni, nr) in sheet.named_ranges.iter().enumerate() {
            if let Err(msg) = validate_defined_name(&nr.name) {
                faults.push(format!(
                    "sheets[{si}].namedRanges[{ni}].name {:?}: {msg}",
                    nr.name
                ));
            } else {
                let lower = nr.name.to_ascii_lowercase();
                if assumption_ids_lower.contains(&lower) {
                    faults.push(format!(
                        "sheets[{si}].namedRanges[{ni}].name {:?}: collides with an assumption id",
                        nr.name
                    ));
                } else if !defined_names.insert(lower) {
                    faults.push(format!(
                        "sheets[{si}].namedRanges[{ni}].name {:?}: duplicate defined name",
                        nr.name
                    ));
                }
            }
            if !is_a1_range(&nr.range) {
                faults.push(format!(
                    "sheets[{si}].namedRanges[{ni}].range {:?}: expected A1 range such as B2:D10",
                    nr.range
                ));
            }
        }
        sheet_cols.insert(sheet.name.as_str(), col_ids);
    }

    let mut chart_roles = BTreeSet::new();
    for (ci, ch) in charts.iter().enumerate() {
        if !cgs::noun::is_plain_name(&ch.role) {
            faults.push(format!(
                "charts[{ci}].role {:?}: use lowercase letters, digits, and hyphens",
                ch.role
            ));
        } else if !chart_roles.insert(ch.role.as_str()) {
            faults.push(format!(
                "charts[{ci}].role {:?}: duplicate chart role",
                ch.role
            ));
        }
        if ch.title.trim().is_empty() {
            faults.push(format!("charts[{ci}].title: must not be blank"));
        }
        if ch.takeaway.trim().is_empty() {
            faults.push(format!("charts[{ci}].takeaway: must not be blank"));
        }
        let cols_opt = sheet_cols.get(ch.sheet.as_str()).or_else(|| {
            sheets
                .iter()
                .find(|s| s.id == ch.sheet)
                .and_then(|s| sheet_cols.get(s.name.as_str()))
        });
        match cols_opt {
            None if !reserved_sheets
                .iter()
                .any(|r| r.eq_ignore_ascii_case(&ch.sheet)) =>
            {
                faults.push(format!(
                    "charts[{ci}].sheet {:?}: references unknown sheet",
                    ch.sheet
                ));
            }
            Some(cols) => {
                if !cols.contains(ch.x_column.as_str()) {
                    faults.push(format!(
                        "charts[{ci}].xColumn {:?}: unknown column on sheet {:?}",
                        ch.x_column, ch.sheet
                    ));
                }
                for (si, s) in ch.series.iter().enumerate() {
                    if s.name.trim().is_empty() {
                        faults.push(format!("charts[{ci}].series[{si}].name: must not be blank"));
                    }
                    if !cols.contains(s.y_column.as_str()) {
                        faults.push(format!(
                            "charts[{ci}].series[{si}].yColumn {:?}: unknown column on sheet {:?}",
                            s.y_column, ch.sheet
                        ));
                    }
                }
            }
            _ => {}
        }
        if ch.series.is_empty() {
            faults.push(format!("charts[{ci}].series: provide at least one series"));
        }
    }

    if let Some(alt_map) = alt {
        for (lang, text) in alt_map {
            if lang.trim().is_empty() || text.trim().is_empty() {
                faults.push("alt: language keys and descriptions must not be blank".to_owned());
            }
        }
    }
    if people.iter().any(|p| p.trim().is_empty()) {
        faults.push("people: consent references must not be blank".to_owned());
    }
    rights.collect_faults(faults);
}

fn validate_cell(at: &str, cell: &CellInput, faults: &mut Vec<String>) {
    match cell {
        CellInput::Number(n) if !n.is_finite() => {
            faults.push(format!("{at}: numeric cell must be finite"));
        }
        CellInput::Text(s) if s.starts_with('=') && s[1..].trim().is_empty() => {
            faults.push(format!("{at}: formula '=' must not be empty"));
        }
        CellInput::Object(obj) => {
            if let Some(CellScalar::Number(n)) = obj.value
                && !n.is_finite()
            {
                faults.push(format!("{at}.value: numeric value must be finite"));
            }
            if let Some(f) = &obj.formula
                && (!f.starts_with('=') || f[1..].trim().is_empty())
            {
                faults.push(format!(
                    "{at}.formula: must start with '=' and have an expression"
                ));
            }
        }
        _ => {}
    }
}

pub fn validate_defined_name(s: &str) -> std::result::Result<(), &'static str> {
    if !is_excel_ident(s) {
        return Err("use letters, digits, '_', or '.' starting with a letter or '_'");
    }
    if is_a1_ref(s) || s.eq_ignore_ascii_case("r") || s.eq_ignore_ascii_case("c") {
        return Err(
            "A1 cell coordinates and R/C are reserved by Excel and cannot be defined names",
        );
    }
    Ok(())
}

pub fn is_excel_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
}

pub fn invalid_excel_sheet_name(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return Some("must not be blank");
    }
    if name.chars().count() > 31 {
        return Some("Excel sheet names may be at most 31 characters");
    }
    if name.starts_with('\'') || name.ends_with('\'') {
        return Some("Excel sheet names may not start or end with an apostrophe");
    }
    if name
        .chars()
        .any(|c| matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']'))
    {
        return Some("Excel sheet names may not contain : \\ / ? * [ ]");
    }
    None
}

pub fn is_a1_ref(s: &str) -> bool {
    let s = s.trim();
    let mut chars = s.chars().peekable();
    if chars.peek() == Some(&'$') {
        chars.next();
    }
    let mut col_len = 0usize;
    while chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
        chars.next();
        col_len += 1;
    }
    if !(1..=3).contains(&col_len) {
        return false;
    }
    if chars.peek() == Some(&'$') {
        chars.next();
    }
    let row_str: String = chars.collect();
    if row_str.is_empty() || !row_str.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    row_str
        .parse::<u32>()
        .is_ok_and(|r| (1..=1_048_576).contains(&r))
}

pub fn is_a1_range(s: &str) -> bool {
    let s = s.trim();
    match s.split_once(':') {
        Some((a, b)) => is_a1_ref(a) && is_a1_ref(b),
        None => is_a1_ref(s),
    }
}

pub fn schema_for(kind: &str) -> Result<Value> {
    let schema = match kind {
        KIND_SHEET => schemars::schema_for!(SheetBrief),
        KIND_MODEL => schemars::schema_for!(ModelBrief),
        other => {
            return Err(Refusal::invalid(format!(
                "cgsx has no kind {other:?} (expected {KIND_SHEET} or {KIND_MODEL})"
            )));
        }
    };
    serde_json::to_value(&schema)
        .map_err(|e| Refusal::unavailable(format!("cannot serialize schema: {e}")))
}

pub fn schema_files() -> Vec<(&'static str, String)> {
    [
        (KIND_SHEET, "table.sheet.brief.json"),
        (KIND_MODEL, "table.model.brief.json"),
    ]
    .into_iter()
    .map(|(kind, file)| {
        let val = schema_for(kind).expect("valid brief schema");
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&val).expect("pretty schema json")
        );
        (file, text)
    })
    .collect()
}
