//! Compiles a `table.sheet` or `table.model` brief + resolved style + evaluated formulas +
//! contracted `graphic.chart` parts into a deterministic [`WorkbookPlan`] and `table` output.

use std::collections::BTreeMap;
use std::path::Path;

use cgs::kit::{InputBlob, Make, PartsCall};
use cgs::noun::{Mark, MarkKind, MarkPosition};
use cgs::parts::PartOrder;
use cgs::{Refusal, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::brief::{
    BriefRights, CellInput, CellScalar, ChartPartSpec, ColumnSpec, ColumnType, KIND_MODEL,
    KIND_SHEET, MarkRole, ModelBrief, ModelCheckExpect, SheetBrief, SheetSpec, TableFormat,
};
use crate::eval::{
    CellValue, GridCellInput, NamedTarget, csv_escape, evaluate_workbook, format_a1,
    format_cell_display, parse_a1,
};
use crate::style::ResolvedTableStyle;

pub const CHECK_ZERO_TOLERANCE: f64 = 1e-6;
pub const XLSX_MEDIA_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

fn default_workbook_media_type() -> String {
    XLSX_MEDIA_TYPE.to_owned()
}

/// Sheet or cell-range landmark reported by a workbook tool's `result.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolMark {
    pub id: String,
    pub role: MarkRole,
    pub sheet: String,
    pub range: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}

/// Output manifest returned by any workbook tool via `out/result.json`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolResult {
    pub workbook_path: String,
    #[serde(default = "default_workbook_media_type")]
    pub workbook_media_type: String,
    #[serde(default)]
    pub marks: Vec<ToolMark>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanInput {
    pub role: String,
    pub media_type: String,
    pub path: String,
    pub digest: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedCell {
    pub row: u32,
    pub col: u32,
    pub a1: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    pub value: CellValue,
    pub display: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub is_header: bool,
    pub is_total: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedNamedRange {
    pub name: String,
    pub range: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedSheet {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub freeze_row: u32,
    pub freeze_col: u32,
    pub columns: Vec<ColumnSpec>,
    pub data_range: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_range: Option<String>,
    pub cells: Vec<PlannedCell>,
    pub named_ranges: Vec<PlannedNamedRange>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluatedModelCheck {
    pub id: String,
    pub label: String,
    pub formula: String,
    pub expect: ModelCheckExpect,
    pub passed: bool,
    pub value: CellValue,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachedChart {
    pub role: String,
    pub sheet: String,
    pub work: String,
    pub version: u32,
    pub rough: bool,
    pub media_type: String,
    pub asset_path: String,
    pub anchor_range: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<Mark>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbookPlan {
    pub contract: u16,
    pub kind: String,
    pub rough: bool,
    pub title: String,
    pub summary: String,
    pub currency: Option<String>,
    pub table_format: TableFormat,
    pub sheets: Vec<PlannedSheet>,
    pub model_checks: Vec<EvaluatedModelCheck>,
    pub charts: Vec<AttachedChart>,
    pub design: Value,
    pub words: Vec<String>,
    pub inputs: Vec<PlanInput>,
}

pub struct CompiledPlan {
    pub workbook_plan: WorkbookPlan,
    pub table_bytes: Vec<u8>,
    pub table_media_type: String,
    pub marks: Vec<Mark>,
    pub brief_alt: Option<BTreeMap<String, String>>,
    pub people: Vec<String>,
}

struct DraftSheet {
    id: String,
    name: String,
    purpose: Option<String>,
    freeze_row: u32,
    freeze_col: u32,
    columns: Vec<ColumnSpec>,
    grid: Vec<GridCellInput>,
    formats: BTreeMap<(u32, u32), Option<String>>,
    notes: BTreeMap<(u32, u32), Option<String>>,
    header_rows: u32,
    data_end_row: u32,
    total_start_row: Option<u32>,
    total_end_row: Option<u32>,
    named_ranges: Vec<PlannedNamedRange>,
}

pub fn compile(
    make: &Make<'_>,
    style: &ResolvedTableStyle,
    work_dir: &Path,
) -> Result<CompiledPlan> {
    let inputs = stage_inputs(make.inputs, work_dir)?;
    let mut words: Vec<String> = make.person_words.iter().map(|n| n.text.clone()).collect();

    match make.order.kind.as_str() {
        KIND_SHEET => {
            let brief = SheetBrief::from_map(&make.order.brief, make.order.rough)?;
            if let Some(n) = &brief.notes {
                words.push(n.clone());
            }
            compile_inner(
                make,
                style,
                work_dir,
                KIND_SHEET,
                &brief.title,
                &brief.summary,
                brief.currency.clone(),
                brief.table_format,
                &[],
                &brief.sheets,
                &[],
                &[],
                &brief.charts,
                &brief.rights,
                brief.alt.clone(),
                brief.people.clone(),
                words,
                inputs,
            )
        }
        KIND_MODEL => {
            let brief = ModelBrief::from_map(&make.order.brief, make.order.rough)?;
            if let Some(n) = &brief.notes {
                words.push(n.clone());
            }
            compile_inner(
                make,
                style,
                work_dir,
                KIND_MODEL,
                &brief.title,
                &brief.summary,
                Some(brief.currency.clone()),
                brief.table_format,
                &brief.assumptions,
                &brief.sheets,
                &brief.scenarios,
                &brief.checks,
                &brief.charts,
                &brief.rights,
                brief.alt.clone(),
                brief.people.clone(),
                words,
                inputs,
            )
        }
        other => Err(Refusal::invalid(format!("cgsx makes no kind {other:?}"))),
    }
}

/// Re-evaluates the brief's planned sheets and cell values purely in Rust (without calling
/// parts or external tools) so checks can verify every `.xlsx` cell against `cgsx`.
pub fn expected_sheets(make: &Make<'_>, style: &ResolvedTableStyle) -> Result<Vec<PlannedSheet>> {
    match make.order.kind.as_str() {
        KIND_SHEET => {
            let brief = SheetBrief::from_map(&make.order.brief, make.order.rough)?;
            let (sheets, _) = evaluate_sheets_only(&[], &brief.sheets, &[], &[], style);
            Ok(sheets)
        }
        KIND_MODEL => {
            let brief = ModelBrief::from_map(&make.order.brief, make.order.rough)?;
            let (sheets, _) = evaluate_sheets_only(
                &brief.assumptions,
                &brief.sheets,
                &brief.scenarios,
                &brief.checks,
                style,
            );
            Ok(sheets)
        }
        other => Err(Refusal::invalid(format!("cgsx makes no kind {other:?}"))),
    }
}

fn evaluate_sheets_only(
    assumptions: &[crate::brief::AssumptionSpec],
    user_sheets: &[SheetSpec],
    scenarios: &[crate::brief::ScenarioSpec],
    checks: &[crate::brief::ModelCheckSpec],
    style: &ResolvedTableStyle,
) -> (Vec<PlannedSheet>, Vec<EvaluatedModelCheck>) {
    let mut drafts = build_drafts(assumptions, user_sheets, style);
    let mut named_targets = collect_named_targets(&drafts, assumptions);

    if !checks.is_empty() {
        drafts.push(build_checks_draft(checks, style));
    }

    let raw_for_eval: Vec<(String, Vec<GridCellInput>)> = drafts
        .iter()
        .map(|d| (d.name.clone(), d.grid.clone()))
        .collect();
    let mut evaluated = evaluate_workbook(&raw_for_eval, &named_targets);

    let mut model_checks = Vec::new();
    if !checks.is_empty() {
        let check_idx = drafts.len() - 1;
        let check_vals = &evaluated[check_idx];
        for (ci, chk) in checks.iter().enumerate() {
            let row = 2 + ci as u32;
            let val = check_vals
                .get(&(4, row))
                .cloned()
                .unwrap_or(CellValue::Empty);
            let passed = match chk.expect {
                ModelCheckExpect::Zero => {
                    matches!(val, CellValue::Number(n) if n.abs() < CHECK_ZERO_TOLERANCE)
                }
                ModelCheckExpect::True => matches!(val, CellValue::Bool(true)),
            };
            model_checks.push(EvaluatedModelCheck {
                id: chk.id.clone(),
                label: chk.label.clone(),
                formula: chk.formula.clone(),
                expect: chk.expect,
                passed,
                value: val,
            });
        }
    }

    if !scenarios.is_empty() && !assumptions.is_empty() {
        let scen_draft = build_scenarios_draft(
            &drafts,
            &evaluated,
            assumptions,
            scenarios,
            &named_targets,
            style,
        );
        let idx = drafts.len();
        drafts.push(scen_draft);
        named_targets.insert(
            "scenarios_table".to_owned(),
            NamedTarget {
                sheet_idx: idx,
                col1: 1,
                row1: 1,
                col2: drafts[idx].columns.len() as u32,
                row2: drafts[idx].data_end_row,
            },
        );
        let raw2: Vec<(String, Vec<GridCellInput>)> = drafts
            .iter()
            .map(|d| (d.name.clone(), d.grid.clone()))
            .collect();
        evaluated = evaluate_workbook(&raw2, &named_targets);
    }

    let planned_sheets = finalize_sheets(&drafts, &evaluated, style);
    (planned_sheets, model_checks)
}

#[allow(clippy::too_many_arguments)]
fn compile_inner(
    make: &Make<'_>,
    style: &ResolvedTableStyle,
    work_dir: &Path,
    kind: &str,
    title: &str,
    summary: &str,
    currency: Option<String>,
    table_format: TableFormat,
    assumptions: &[crate::brief::AssumptionSpec],
    user_sheets: &[SheetSpec],
    scenarios: &[crate::brief::ScenarioSpec],
    checks: &[crate::brief::ModelCheckSpec],
    chart_specs: &[ChartPartSpec],
    rights: &BriefRights,
    brief_alt: Option<BTreeMap<String, String>>,
    people: Vec<String>,
    words: Vec<String>,
    inputs: Vec<PlanInput>,
) -> Result<CompiledPlan> {
    let (planned_sheets, model_checks) =
        evaluate_sheets_only(assumptions, user_sheets, scenarios, checks, style);
    let charts = order_charts(make, work_dir, chart_specs, &planned_sheets, rights, style)?;

    let out_title = style.tone.format_heading(title);
    let out_summary = style.tone.format_note(summary);

    let (table_bytes, table_media_type) = render_table_output(
        &out_title,
        &out_summary,
        &planned_sheets,
        table_format,
        style,
    )?;
    let marks = build_marks(&planned_sheets, &charts);

    let workbook_plan = WorkbookPlan {
        contract: cgs::CONTRACT,
        kind: kind.to_owned(),
        rough: make.order.rough,
        title: out_title,
        summary: out_summary,
        currency,
        table_format,
        sheets: planned_sheets,
        model_checks,
        charts,
        design: style.design_json(),
        words,
        inputs,
    };

    Ok(CompiledPlan {
        workbook_plan,
        table_bytes,
        table_media_type,
        marks,
        brief_alt,
        people,
    })
}

fn default_column_format(col: &ColumnSpec, _style: &ResolvedTableStyle) -> Option<String> {
    col.format.clone()
}

fn build_drafts(
    assumptions: &[crate::brief::AssumptionSpec],
    user_sheets: &[SheetSpec],
    style: &ResolvedTableStyle,
) -> Vec<DraftSheet> {
    let mut drafts = Vec::new();
    if !assumptions.is_empty() {
        let mut cols = vec![
            ColumnSpec {
                id: "id".to_owned(),
                header: "Driver ID".to_owned(),
                kind: ColumnType::Text,
                unit: None,
                format: None,
                width: Some(22.0),
            },
            ColumnSpec {
                id: "label".to_owned(),
                header: "Assumption".to_owned(),
                kind: ColumnType::Text,
                unit: None,
                format: None,
                width: Some(32.0),
            },
            ColumnSpec {
                id: "value".to_owned(),
                header: "Value".to_owned(),
                kind: ColumnType::Number,
                unit: None,
                format: None,
                width: Some(16.0),
            },
            ColumnSpec {
                id: "unit".to_owned(),
                header: "Unit".to_owned(),
                kind: ColumnType::Text,
                unit: None,
                format: None,
                width: Some(14.0),
            },
            ColumnSpec {
                id: "note".to_owned(),
                header: "Notes".to_owned(),
                kind: ColumnType::Text,
                unit: None,
                format: None,
                width: Some(36.0),
            },
        ];
        for col in &mut cols {
            col.header = style.tone.format_heading(&col.header);
        }
        let mut grid = Vec::new();
        let mut formats = BTreeMap::new();
        let mut notes = BTreeMap::new();
        let mut named_ranges = Vec::new();

        for (ci, col) in cols.iter().enumerate() {
            let c = ci as u32 + 1;
            grid.push(GridCellInput {
                col: c,
                row: 1,
                formula: None,
                literal: CellValue::Text(col.header.clone()),
            });
        }
        for (ai, a) in assumptions.iter().enumerate() {
            let r = ai as u32 + 2;
            grid.push(GridCellInput {
                col: 1,
                row: r,
                formula: None,
                literal: CellValue::Text(a.id.clone()),
            });
            grid.push(GridCellInput {
                col: 2,
                row: r,
                formula: None,
                literal: CellValue::Text(a.label.clone()),
            });
            grid.push(GridCellInput {
                col: 3,
                row: r,
                formula: None,
                literal: CellValue::Number(a.value),
            });
            formats.insert((3, r), a.format.clone());
            notes.insert((3, r), a.note.clone());
            grid.push(GridCellInput {
                col: 4,
                row: r,
                formula: None,
                literal: a
                    .unit
                    .clone()
                    .map(CellValue::Text)
                    .unwrap_or(CellValue::Empty),
            });
            grid.push(GridCellInput {
                col: 5,
                row: r,
                formula: None,
                literal: a
                    .note
                    .clone()
                    .map(CellValue::Text)
                    .unwrap_or(CellValue::Empty),
            });
            named_ranges.push(PlannedNamedRange {
                name: a.id.clone(),
                range: format_a1(3, r),
                words: Some(a.label.clone()),
            });
        }
        let end_row = (assumptions.len() as u32 + 1).max(2);
        drafts.push(DraftSheet {
            id: "assumptions".to_owned(),
            name: "Assumptions".to_owned(),
            purpose: Some("Model drivers and literal inputs".to_owned()),
            freeze_row: 1,
            freeze_col: 1,
            columns: cols,
            grid,
            formats,
            notes,
            header_rows: 1,
            data_end_row: end_row,
            total_start_row: None,
            total_end_row: None,
            named_ranges,
        });
    }

    for spec in user_sheets {
        let mut grid = Vec::new();
        let mut formats = BTreeMap::new();
        let mut notes = BTreeMap::new();

        for (ci, col) in spec.columns.iter().enumerate() {
            let c = ci as u32 + 1;
            let hdr = style.tone.format_heading(&col.header);
            grid.push(GridCellInput {
                col: c,
                row: 1,
                formula: None,
                literal: CellValue::Text(hdr),
            });
        }

        let data_start = 2u32;
        for (ri, row_map) in spec.rows.iter().enumerate() {
            let r = data_start + ri as u32;
            for (ci, col) in spec.columns.iter().enumerate() {
                let c = ci as u32 + 1;
                let cell = row_map.get(&col.id).unwrap_or(&CellInput::Null);
                let (formula, literal, fmt, note) = parse_cell_input(cell);
                grid.push(GridCellInput {
                    col: c,
                    row: r,
                    formula,
                    literal,
                });
                formats.insert((c, r), fmt.or_else(|| default_column_format(col, style)));
                notes.insert((c, r), note);
            }
        }
        let data_end = if spec.rows.is_empty() {
            1
        } else {
            data_start + spec.rows.len() as u32 - 1
        };

        let mut total_start = None;
        let mut total_end = None;
        if !spec.totals.is_empty() {
            let ts = data_end.max(1) + 1;
            total_start = Some(ts);
            for (ti, tot) in spec.totals.iter().enumerate() {
                let r = ts + ti as u32;
                for (ci, col) in spec.columns.iter().enumerate() {
                    let c = ci as u32 + 1;
                    if let Some(cell) = tot.cells.get(&col.id) {
                        let (formula, literal, fmt, note) = parse_cell_input(cell);
                        grid.push(GridCellInput {
                            col: c,
                            row: r,
                            formula,
                            literal,
                        });
                        formats.insert((c, r), fmt.or_else(|| default_column_format(col, style)));
                        notes.insert((c, r), note);
                    } else if ci == 0 {
                        grid.push(GridCellInput {
                            col: 1,
                            row: r,
                            formula: None,
                            literal: CellValue::Text(tot.label.clone()),
                        });
                    } else {
                        grid.push(GridCellInput {
                            col: c,
                            row: r,
                            formula: None,
                            literal: CellValue::Empty,
                        });
                    }
                }
            }
            total_end = Some(ts + spec.totals.len() as u32 - 1);
        }

        let named_ranges = spec
            .named_ranges
            .iter()
            .map(|nr| PlannedNamedRange {
                name: nr.name.clone(),
                range: nr.range.clone(),
                words: nr.words.clone(),
            })
            .collect();

        drafts.push(DraftSheet {
            id: spec.id.clone(),
            name: spec.name.clone(),
            purpose: spec.purpose.clone(),
            freeze_row: spec.freeze_row.unwrap_or(1),
            freeze_col: spec.freeze_col.unwrap_or(0),
            columns: spec.columns.clone(),
            grid,
            formats,
            notes,
            header_rows: 1,
            data_end_row: data_end,
            total_start_row: total_start,
            total_end_row: total_end,
            named_ranges,
        });
    }
    drafts
}

fn build_checks_draft(
    checks: &[crate::brief::ModelCheckSpec],
    style: &ResolvedTableStyle,
) -> DraftSheet {
    let mut cols = vec![
        ColumnSpec {
            id: "id".to_owned(),
            header: "Check ID".to_owned(),
            kind: ColumnType::Text,
            unit: None,
            format: None,
            width: Some(18.0),
        },
        ColumnSpec {
            id: "label".to_owned(),
            header: "Check".to_owned(),
            kind: ColumnType::Text,
            unit: None,
            format: None,
            width: Some(36.0),
        },
        ColumnSpec {
            id: "expected".to_owned(),
            header: "Expect".to_owned(),
            kind: ColumnType::Text,
            unit: None,
            format: None,
            width: Some(12.0),
        },
        ColumnSpec {
            id: "value".to_owned(),
            header: "Measured".to_owned(),
            kind: ColumnType::Number,
            unit: None,
            format: Some("0.0000".to_owned()),
            width: Some(16.0),
        },
        ColumnSpec {
            id: "status".to_owned(),
            header: "Status".to_owned(),
            kind: ColumnType::Text,
            unit: None,
            format: None,
            width: Some(12.0),
        },
    ];
    for col in &mut cols {
        col.header = style.tone.format_heading(&col.header);
    }
    let mut grid = Vec::new();
    let formats = BTreeMap::new();
    let notes = BTreeMap::new();
    for (ci, col) in cols.iter().enumerate() {
        grid.push(GridCellInput {
            col: ci as u32 + 1,
            row: 1,
            formula: None,
            literal: CellValue::Text(col.header.clone()),
        });
    }
    for (idx, chk) in checks.iter().enumerate() {
        let r = idx as u32 + 2;
        grid.push(GridCellInput {
            col: 1,
            row: r,
            formula: None,
            literal: CellValue::Text(chk.id.clone()),
        });
        grid.push(GridCellInput {
            col: 2,
            row: r,
            formula: None,
            literal: CellValue::Text(chk.label.clone()),
        });
        let exp_str = match chk.expect {
            ModelCheckExpect::Zero => "zero",
            ModelCheckExpect::True => "true",
        };
        grid.push(GridCellInput {
            col: 3,
            row: r,
            formula: None,
            literal: CellValue::Text(exp_str.to_owned()),
        });
        grid.push(GridCellInput {
            col: 4,
            row: r,
            formula: Some(chk.formula.clone()),
            literal: CellValue::Empty,
        });
        let status_formula = match chk.expect {
            ModelCheckExpect::Zero => {
                format!("=IF(ABS(D{r})<{CHECK_ZERO_TOLERANCE:.6},\"PASS\",\"FAIL\")")
            }
            ModelCheckExpect::True => format!("=IF(AND(ISLOGICAL(D{r}),D{r}),\"PASS\",\"FAIL\")"),
        };
        grid.push(GridCellInput {
            col: 5,
            row: r,
            formula: Some(status_formula),
            literal: CellValue::Empty,
        });
    }
    DraftSheet {
        id: "checks".to_owned(),
        name: "Checks".to_owned(),
        purpose: Some("Automated model reconciliation and integrity checks".to_owned()),
        freeze_row: 1,
        freeze_col: 0,
        columns: cols,
        grid,
        formats,
        notes,
        header_rows: 1,
        data_end_row: checks.len() as u32 + 1,
        total_start_row: None,
        total_end_row: None,
        named_ranges: Vec::new(),
    }
}

fn build_scenarios_draft(
    drafts: &[DraftSheet],
    base_eval: &[BTreeMap<(u32, u32), CellValue>],
    assumptions: &[crate::brief::AssumptionSpec],
    scenarios: &[crate::brief::ScenarioSpec],
    named: &BTreeMap<String, NamedTarget>,
    style: &ResolvedTableStyle,
) -> DraftSheet {
    // Pick numeric KPI metrics from the last non-Checks user sheet's last row / total row.
    let target_idx = drafts
        .iter()
        .rposition(|d| d.id != "assumptions" && d.id != "checks")
        .unwrap_or(0);
    let target_sheet = &drafts[target_idx];
    let target_row = target_sheet
        .total_end_row
        .unwrap_or(target_sheet.data_end_row)
        .max(2);

    let mut metric_cols = Vec::new();
    for (ci, col) in target_sheet.columns.iter().enumerate() {
        let c = ci as u32 + 1;
        if let Some(CellValue::Number(_)) = base_eval[target_idx].get(&(c, target_row)) {
            metric_cols.push((c, col.header.clone(), col.kind));
        }
    }
    if metric_cols.is_empty() && !target_sheet.columns.is_empty() {
        let last_c = target_sheet.columns.len() as u32;
        let col = &target_sheet.columns[last_c as usize - 1];
        metric_cols.push((last_c, col.header.clone(), col.kind));
    }

    let mut cols = vec![ColumnSpec {
        id: "scenario".to_owned(),
        header: "Scenario".to_owned(),
        kind: ColumnType::Text,
        unit: None,
        format: None,
        width: Some(22.0),
    }];
    for (c, header, kind) in &metric_cols {
        cols.push(ColumnSpec {
            id: format!("m_{c}"),
            header: format!("{} ({})", header, target_sheet.name),
            kind: *kind,
            unit: None,
            format: None,
            width: Some(18.0),
        });
    }
    for col in &mut cols {
        col.header = style.tone.format_heading(&col.header);
    }

    let mut grid = Vec::new();
    let mut formats = BTreeMap::new();
    let notes = BTreeMap::new();
    for (ci, col) in cols.iter().enumerate() {
        grid.push(GridCellInput {
            col: ci as u32 + 1,
            row: 1,
            formula: None,
            literal: CellValue::Text(col.header.clone()),
        });
    }

    // Row 2: Base case linked directly via formula to target_sheet!
    grid.push(GridCellInput {
        col: 1,
        row: 2,
        formula: None,
        literal: CellValue::Text("Base".to_owned()),
    });
    let escaped_sheet = target_sheet.name.replace('\'', "''");
    for (mi, &(c, _, _)) in metric_cols.iter().enumerate() {
        let formula = format!("='{}'!{}", escaped_sheet, format_a1(c, target_row));
        grid.push(GridCellInput {
            col: mi as u32 + 2,
            row: 2,
            formula: Some(formula),
            literal: CellValue::Empty,
        });
        formats.insert(
            (mi as u32 + 2, 2),
            default_column_format(&cols[mi + 1], style),
        );
    }

    // Subsequent rows: each scenario evaluated deterministically with its assumption overrides.
    for (si, sc) in scenarios.iter().enumerate() {
        let r = si as u32 + 3;
        grid.push(GridCellInput {
            col: 1,
            row: r,
            formula: None,
            literal: CellValue::Text(sc.name.clone()),
        });
        let mut mod_raw: Vec<(String, Vec<GridCellInput>)> = drafts
            .iter()
            .map(|d| (d.name.clone(), d.grid.clone()))
            .collect();
        if let Some((_, assump_cells)) = mod_raw.first_mut() {
            for (ai, a) in assumptions.iter().enumerate() {
                if let Some(&ov) = sc.overrides.get(&a.id) {
                    let ar = ai as u32 + 2;
                    if let Some(cell) = assump_cells
                        .iter_mut()
                        .find(|gc| gc.col == 3 && gc.row == ar)
                    {
                        cell.literal = CellValue::Number(ov);
                    }
                }
            }
        }
        let sc_eval = evaluate_workbook(&mod_raw, named);
        for (mi, &(c, _, _)) in metric_cols.iter().enumerate() {
            let val = sc_eval[target_idx]
                .get(&(c, target_row))
                .cloned()
                .unwrap_or(CellValue::Empty);
            grid.push(GridCellInput {
                col: mi as u32 + 2,
                row: r,
                formula: None,
                literal: val,
            });
            formats.insert(
                (mi as u32 + 2, r),
                default_column_format(&cols[mi + 1], style),
            );
        }
    }

    DraftSheet {
        id: "scenarios".to_owned(),
        name: "Scenarios".to_owned(),
        purpose: Some("Scenario sensitivity comparison against Base".to_owned()),
        freeze_row: 1,
        freeze_col: 1,
        columns: cols,
        grid,
        formats,
        notes,
        header_rows: 1,
        data_end_row: scenarios.len() as u32 + 2,
        total_start_row: None,
        total_end_row: None,
        named_ranges: Vec::new(),
    }
}

fn collect_named_targets(
    drafts: &[DraftSheet],
    assumptions: &[crate::brief::AssumptionSpec],
) -> BTreeMap<String, NamedTarget> {
    let mut map = BTreeMap::new();
    for (ai, a) in assumptions.iter().enumerate() {
        map.insert(
            a.id.clone(),
            NamedTarget {
                sheet_idx: 0,
                col1: 3,
                row1: ai as u32 + 2,
                col2: 3,
                row2: ai as u32 + 2,
            },
        );
    }
    for (si, d) in drafts.iter().enumerate() {
        for nr in &d.named_ranges {
            let (a, b) = match nr.range.split_once(':') {
                Some((l, r)) => (l, r),
                None => (nr.range.as_str(), nr.range.as_str()),
            };
            if let (Some((c1, r1)), Some((c2, r2))) = (parse_a1(a), parse_a1(b)) {
                map.insert(
                    nr.name.clone(),
                    NamedTarget {
                        sheet_idx: si,
                        col1: c1.min(c2),
                        row1: r1.min(r2),
                        col2: c1.max(c2),
                        row2: r1.max(r2),
                    },
                );
            }
        }
    }
    map
}

fn finalize_sheets(
    drafts: &[DraftSheet],
    evaluated: &[BTreeMap<(u32, u32), CellValue>],
    style: &ResolvedTableStyle,
) -> Vec<PlannedSheet> {
    let nf = style.graphic.number_format.as_str();
    drafts
        .iter()
        .enumerate()
        .map(|(si, d)| {
            let eval_map = &evaluated[si];
            let mut cells = Vec::with_capacity(d.grid.len());
            for g in &d.grid {
                let val = eval_map
                    .get(&(g.col, g.row))
                    .cloned()
                    .unwrap_or_else(|| g.literal.clone());
                let cell_fmt = d.formats.get(&(g.col, g.row)).cloned().flatten();
                let is_header = g.row <= d.header_rows;
                let col_kind = d
                    .columns
                    .get(g.col.saturating_sub(1) as usize)
                    .map_or(ColumnType::Number, |c| c.kind);
                let display = if is_header {
                    val.display_plain(nf)
                } else {
                    format_cell_display(&val, col_kind, cell_fmt.as_deref(), nf)
                };
                let is_total = d
                    .total_start_row
                    .zip(d.total_end_row)
                    .is_some_and(|(s, e)| g.row >= s && g.row <= e);
                cells.push(PlannedCell {
                    row: g.row,
                    col: g.col,
                    a1: format_a1(g.col, g.row),
                    formula: g.formula.clone(),
                    value: val,
                    display,
                    format: cell_fmt,
                    note: d.notes.get(&(g.col, g.row)).cloned().flatten(),
                    is_header,
                    is_total,
                });
            }
            let max_col = d.columns.len().max(1) as u32;
            let data_range = format!("A1:{}", format_a1(max_col, d.data_end_row.max(1)));
            let total_range = d
                .total_start_row
                .zip(d.total_end_row)
                .map(|(s, e)| format!("{}:{}", format_a1(1, s), format_a1(max_col, e)));
            PlannedSheet {
                id: d.id.clone(),
                name: d.name.clone(),
                purpose: d.purpose.clone(),
                freeze_row: d.freeze_row,
                freeze_col: d.freeze_col,
                columns: d.columns.clone(),
                data_range,
                total_range,
                cells,
                named_ranges: d.named_ranges.clone(),
            }
        })
        .collect()
}

pub struct BuiltChartOrder {
    pub order: PartOrder,
    pub role: String,
    pub sheet_name: String,
    pub anchor_range: String,
}

#[allow(clippy::too_many_arguments)]
pub fn build_chart_orders(
    chart_specs: &[ChartPartSpec],
    sheets: &[PlannedSheet],
    rights: &BriefRights,
    order_entries: &BTreeMap<String, String>,
    resolved_entries: &BTreeMap<String, cgs::descriptions::EntryView>,
    order_words: Option<&str>,
    order_rough: bool,
    number_format: &str,
) -> Result<Vec<BuiltChartOrder>> {
    let mut built = Vec::with_capacity(chart_specs.len());
    for ch in chart_specs {
        let sheet = sheets
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(&ch.sheet) || s.id == ch.sheet)
            .ok_or_else(|| {
                Refusal::invalid(format!("chart {:?}: unknown sheet {:?}", ch.role, ch.sheet))
            })?;
        let x_idx = sheet
            .columns
            .iter()
            .position(|c| c.id == ch.x_column)
            .ok_or_else(|| {
                Refusal::invalid(format!(
                    "chart {:?}: unknown xColumn {:?}",
                    ch.role, ch.x_column
                ))
            })? as u32
            + 1;

        let max_data_row = sheet
            .cells
            .iter()
            .filter(|c| !c.is_header && !c.is_total)
            .map(|c| c.row)
            .max()
            .unwrap_or(1);

        let mut series_json = Vec::new();
        for s in &ch.series {
            let y_idx = sheet
                .columns
                .iter()
                .position(|c| c.id == s.y_column)
                .ok_or_else(|| {
                    Refusal::invalid(format!(
                        "chart {:?}: unknown yColumn {:?}",
                        ch.role, s.y_column
                    ))
                })? as u32
                + 1;
            let mut pts = Vec::new();
            for row in 2..=max_data_row {
                let x_cell = sheet.cells.iter().find(|c| c.col == x_idx && c.row == row);
                let y_cell = sheet.cells.iter().find(|c| c.col == y_idx && c.row == row);
                if let (Some(xc), Some(yc)) = (x_cell, y_cell)
                    && let Some(y_num) = yc.value.as_number()
                {
                    let x_val = match &xc.value {
                        CellValue::Number(n) => json!(n),
                        CellValue::Empty => continue,
                        other => json!(other.display_plain(number_format)),
                    };
                    pts.push(json!({
                        "x": x_val,
                        "y": y_num,
                    }));
                }
            }
            if pts.is_empty() {
                return Err(Refusal::invalid(format!(
                    "chart {:?}: series {:?} has zero numeric points from column {:?}",
                    ch.role, s.name, s.y_column
                )));
            }
            series_json.push(json!({
                "name": s.name,
                "highlight": s.highlight,
                "points": pts,
            }));
        }

        let mut brief = Map::new();
        brief.insert("chart".to_owned(), json!(ch.chart.as_str()));
        brief.insert("title".to_owned(), json!(ch.title));
        brief.insert("takeaway".to_owned(), json!(ch.takeaway));
        if let Some(src) = &ch.source {
            brief.insert("source".to_owned(), json!(src));
        }
        if let Some(yl) = &ch.y_label {
            brief.insert("yLabel".to_owned(), json!(yl));
        }
        if let Some(ord) = ch.ordered {
            brief.insert("ordered".to_owned(), json!(ord));
        }
        brief.insert("series".to_owned(), Value::Array(series_json));
        brief.insert(
            "rights".to_owned(),
            json!({
                "holder": rights.holder,
                "license": rights.license,
                "territories": rights.territories,
                "audience": rights.audience,
            }),
        );

        let mut po = PartOrder::new(&ch.role, "graphic.chart").with_brief(brief);
        for cat in ["graphic", "look", "brand", "tone"] {
            if let Some(expr) = order_entries.get(cat) {
                po = po.with_entry(cat, expr);
            } else if let Some(ev) = resolved_entries.get(cat) {
                po = po.with_entry(cat, &ev.asked);
            }
        }
        if let Some(words) = order_words {
            po = po.with_words(words);
        }
        po = po
            .with_need_mark("canvas", Some(MarkKind::Place))
            .with_mark_dep(
                None,
                format!("cell-range:{}!{}", sheet.name, sheet.data_range),
            );
        if ch.rough.unwrap_or(order_rough) {
            po = po.rough();
        }
        if ch.optional {
            po = po.optional();
        }
        built.push(BuiltChartOrder {
            order: po,
            role: ch.role.clone(),
            sheet_name: sheet.name.clone(),
            anchor_range: sheet.data_range.clone(),
        });
    }
    Ok(built)
}

fn order_charts(
    make: &Make<'_>,
    work_dir: &Path,
    chart_specs: &[ChartPartSpec],
    sheets: &[PlannedSheet],
    rights: &BriefRights,
    style: &ResolvedTableStyle,
) -> Result<Vec<AttachedChart>> {
    if chart_specs.is_empty() {
        return Ok(Vec::new());
    }
    let call: &PartsCall<'_> = make.parts.ok_or_else(|| {
        Refusal::unavailable(
            "brief names chart parts (graphic.chart), but host gave no route list (--routes)",
        )
    })?;

    let combined_words = if !make.person_words.is_empty() {
        let joined: Vec<&str> = make
            .person_words
            .iter()
            .map(|n| n.text.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if joined.is_empty() {
            make.order.words.clone()
        } else {
            Some(joined.join("\n"))
        }
    } else {
        make.order.words.clone()
    };

    let built = build_chart_orders(
        chart_specs,
        sheets,
        rights,
        &make.order.entries,
        make.entries,
        combined_words.as_deref(),
        make.order.rough,
        &style.graphic.number_format,
    )?;
    let orders: Vec<PartOrder> = built.iter().map(|b| b.order.clone()).collect();
    let sheet_refs: Vec<(String, String, String)> = built
        .into_iter()
        .map(|b| (b.role, b.sheet_name, b.anchor_range))
        .collect();

    let results = call.order(&orders)?;
    let assets_dir = work_dir.join("assets");
    std::fs::create_dir_all(&assets_dir)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", assets_dir.display())))?;

    let mut attached = Vec::new();
    for (role, sheet_name, anchor_range) in sheet_refs {
        let Some(pw) = results.works.get(&role) else {
            continue;
        };
        let canvas = pw.mark("canvas").cloned();
        let out_meta = pw
            .info
            .outputs
            .iter()
            .find(|o| o.role == "png")
            .or_else(|| pw.info.outputs.iter().find(|o| o.role == "svg"))
            .or_else(|| pw.info.outputs.first())
            .ok_or_else(|| {
                Refusal::unavailable(format!("chart part {role:?} produced no visual output"))
            })?;
        let bytes = pw.read_output(&out_meta.role)?;
        let ext = match out_meta.descriptor.media_type.as_str() {
            "image/png" => "png",
            "image/svg+xml" => "svg",
            _ => "bin",
        };
        let rel_path = format!("assets/{role}.{ext}");
        let full_path = work_dir.join(&rel_path);
        std::fs::write(&full_path, bytes)
            .map_err(|e| Refusal::unavailable(format!("{}: {e}", full_path.display())))?;
        attached.push(AttachedChart {
            role,
            sheet: sheet_name,
            work: pw.work.clone(),
            version: pw.version,
            rough: pw.info.rough,
            media_type: out_meta.descriptor.media_type.clone(),
            asset_path: rel_path,
            anchor_range,
            canvas,
        });
    }
    Ok(attached)
}

fn render_table_output(
    title: &str,
    summary: &str,
    sheets: &[PlannedSheet],
    format: TableFormat,
    _style: &ResolvedTableStyle,
) -> Result<(Vec<u8>, String)> {
    match format {
        TableFormat::Csv => {
            let mut lines = Vec::new();
            let multi = sheets.len() > 1;
            for (si, s) in sheets.iter().enumerate() {
                if multi {
                    if si > 0 {
                        lines.push(String::new());
                    }
                    lines.push(format!("# Sheet: {}", s.name));
                }
                let max_row = s.cells.iter().map(|c| c.row).max().unwrap_or(1);
                let max_col = s.columns.len().max(1) as u32;
                for r in 1..=max_row {
                    let mut row_vals = Vec::with_capacity(max_col as usize);
                    for c in 1..=max_col {
                        let txt = s
                            .cells
                            .iter()
                            .find(|cell| cell.row == r && cell.col == c)
                            .map(|cell| cell.value.display_plain("plain"))
                            .unwrap_or_default();
                        row_vals.push(csv_escape(&txt));
                    }
                    lines.push(row_vals.join(","));
                }
            }
            let csv = format!("{}\n", lines.join("\n"));
            Ok((csv.into_bytes(), format.media_type().to_owned()))
        }
        TableFormat::Json => {
            // Machine-readable JSON carries unformatted numeric values cleanly, never grouped strings.
            let plain_sheets: Vec<PlannedSheet> = sheets
                .iter()
                .map(|s| {
                    let mut ps = s.clone();
                    for cell in &mut ps.cells {
                        cell.display = cell.value.display_plain("plain");
                        cell.format = None;
                    }
                    ps
                })
                .collect();
            let doc = json!({
                "contract": cgs::CONTRACT,
                "title": title,
                "summary": summary,
                "numberFormat": "plain",
                "sheets": plain_sheets,
            });
            let bytes = serde_json::to_vec_pretty(&doc)
                .map_err(|e| Refusal::unavailable(format!("cannot serialize table JSON: {e}")))?;
            Ok((bytes, format.media_type().to_owned()))
        }
    }
}

fn build_marks(sheets: &[PlannedSheet], charts: &[AttachedChart]) -> Vec<Mark> {
    let mut marks = Vec::new();
    let total_rows: u64 = sheets
        .iter()
        .map(|s| s.cells.iter().map(|c| c.row as u64).max().unwrap_or(0))
        .sum();
    if let Some(first) = sheets.first() {
        marks.push(Mark {
            id: "sheet".to_owned(),
            kind: MarkKind::Place,
            position: MarkPosition::Text(first.name.clone()),
            length: Some(sheets.len() as u64),
            words: first.purpose.clone(),
        });
        marks.push(Mark {
            id: "cell-range".to_owned(),
            kind: MarkKind::Place,
            position: MarkPosition::Text(format!("{}!{}", first.name, first.data_range)),
            length: Some(total_rows),
            words: Some(format!("primary range on {}", first.name)),
        });
    }

    for s in sheets {
        let rows = s.cells.iter().map(|c| c.row as u64).max().unwrap_or(0);
        marks.push(Mark {
            id: format!("sheet:{}", s.id),
            kind: MarkKind::Place,
            position: MarkPosition::Text(s.name.clone()),
            length: Some(rows),
            words: s.purpose.clone(),
        });
        marks.push(Mark {
            id: format!("cell-range:{}!{}", s.name, s.data_range),
            kind: MarkKind::Place,
            position: MarkPosition::Text(format!("{}!{}", s.name, s.data_range)),
            length: Some(rows),
            words: s.purpose.clone(),
        });
        if let Some(tr) = &s.total_range {
            marks.push(Mark {
                id: format!("cell-range:{}!{tr}", s.name),
                kind: MarkKind::Place,
                position: MarkPosition::Text(format!("{}!{tr}", s.name)),
                length: None,
                words: Some("totals".to_owned()),
            });
        }
        for nr in &s.named_ranges {
            marks.push(Mark {
                id: format!("cell-range:{}", nr.name),
                kind: MarkKind::Place,
                position: MarkPosition::Text(format!("{}!{}", s.name, nr.range)),
                length: None,
                words: nr.words.clone(),
            });
        }
    }

    for ch in charts {
        marks.push(Mark {
            id: format!("cell-range:chart:{}", ch.role),
            kind: MarkKind::Place,
            position: MarkPosition::Text(format!("{}!{}", ch.sheet, ch.anchor_range)),
            length: None,
            words: Some(format!("chart {} ({})", ch.role, ch.work)),
        });
    }
    marks
}

fn parse_cell_input(
    cell: &CellInput,
) -> (Option<String>, CellValue, Option<String>, Option<String>) {
    match cell {
        CellInput::Null => (None, CellValue::Empty, None, None),
        CellInput::Bool(b) => (None, CellValue::Bool(*b), None, None),
        CellInput::Number(n) => (None, CellValue::Number(*n), None, None),
        CellInput::Text(s) => {
            if s.starts_with('=') {
                (Some(s.clone()), CellValue::Empty, None, None)
            } else {
                (None, CellValue::Text(s.clone()), None, None)
            }
        }
        CellInput::Object(obj) => {
            let literal = match &obj.value {
                None => CellValue::Empty,
                Some(CellScalar::Bool(b)) => CellValue::Bool(*b),
                Some(CellScalar::Number(n)) => CellValue::Number(*n),
                Some(CellScalar::Text(s)) => CellValue::Text(s.clone()),
            };
            (
                obj.formula.clone(),
                literal,
                obj.format.clone(),
                obj.note.clone(),
            )
        }
    }
}

fn stage_inputs(
    inputs: &BTreeMap<String, Vec<InputBlob>>,
    work_dir: &Path,
) -> Result<Vec<PlanInput>> {
    let mut staged = Vec::new();
    if inputs.is_empty() {
        return Ok(staged);
    }
    let dir = work_dir.join("inputs");
    std::fs::create_dir_all(&dir)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", dir.display())))?;
    for (role, blobs) in inputs {
        for (idx, blob) in blobs.iter().enumerate() {
            let ext = match blob.descriptor.media_type.as_str() {
                "text/csv" => "csv",
                "application/json" => "json",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
                _ => "bin",
            };
            let rel = format!("inputs/{role}-{}.{ext}", idx + 1);
            let path = work_dir.join(&rel);
            std::fs::write(&path, &blob.bytes)
                .map_err(|e| Refusal::unavailable(format!("{}: {e}", path.display())))?;
            staged.push(PlanInput {
                role: role.clone(),
                media_type: blob.descriptor.media_type.clone(),
                path: rel,
                digest: blob.descriptor.digest.to_string(),
            });
        }
    }
    Ok(staged)
}
