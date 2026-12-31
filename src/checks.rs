//! Output-measured quality checks for `cgsx` and offered `cdsq` entry checks.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read as _};

use calamine::{Data, Reader as _, Xlsx, open_workbook_from_rs};
use cgs::descriptions::{EntryCheck, MadeEntryCheck};
use cgs::kit::{Check, Fault, Finding, Made, MadeOutput, Make};
use cgs::noun::{CdsqAnswer, CheckDecl, MarkKind, MarkPosition};
use cgs::reason::ReasonCode;
use cgs_colour::{Rgba, contrast};
use formualizer::workbook::{
    CalamineAdapter, LoadStrategy, SpreadsheetReader as _, WorkbookConfig,
};
use formualizer::{ExcelErrorKind, LiteralValue, Workbook as FWorkbook};
use serde_json::Value;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::brief::{KIND_MODEL, KIND_SHEET, ModelBrief, SheetBrief, invalid_excel_sheet_name};
use crate::eval::{CellValue, col_to_letters};
use crate::plan::{
    AttachedChart, EvaluatedModelCheck, PlannedSheet, XLSX_MEDIA_TYPE, expected_sheets,
};
use crate::style::{ResolvedTableStyle, resolved_entries};

pub const CHECKS: [(&str, ReasonCode); 14] = [
    ("x.format", ReasonCode::Format),
    ("x.bounds", ReasonCode::Dimensions),
    ("x.marks", ReasonCode::Mark),
    ("x.formulas", ReasonCode::Defect),
    ("x.contrast", ReasonCode::Contrast),
    ("x.palette", ReasonCode::Palette),
    ("x.typography", ReasonCode::Type),
    ("x.brand_text", ReasonCode::TextWrong),
    ("x.tone.language_tag", ReasonCode::Language),
    ("x.tone.prefer_words", ReasonCode::OffStyle),
    ("x.tone.heading_case", ReasonCode::Type),
    ("x.tone.exclamation_marks", ReasonCode::OffStyle),
    ("x.tone.emoji", ReasonCode::OffStyle),
    ("x.charts", ReasonCode::Mark),
];

const EXCEL_ERRORS: [&str; 7] = [
    "#CIRC!", "#DIV/0!", "#REF!", "#VALUE!", "#NAME?", "#N/A", "#NUM!",
];

fn ans(category: &str, field: &str, measure: &str) -> CdsqAnswer {
    CdsqAnswer {
        category: category.to_owned(),
        field: field.to_owned(),
        measure: Some(measure.to_owned()),
    }
}

pub fn cdsq_answers(id: &str) -> Vec<CdsqAnswer> {
    match id {
        "x.contrast" => vec![
            ans("graphic", "mark-contrast-min", "colour.contrast"),
            ans("look", "contrast-min", "colour.contrast"),
        ],
        "x.palette" => vec![
            ans("brand", "polarity", "colour.polarity"),
            ans("graphic", "polarity", "colour.polarity"),
            ans("look", "polarity", "colour.polarity"),
            ans("look", "ground", "colour.srgb"),
            ans("look", "surface", "colour.srgb"),
            ans("look", "surface-alt", "colour.srgb"),
            ans("look", "ink", "colour.srgb"),
            ans("look", "ink-muted", "colour.srgb"),
            ans("look", "accent", "colour.srgb"),
            ans("look", "accent-ink", "colour.srgb"),
            ans("look", "border", "colour.srgb"),
            ans("look", "palette", "colour.palette"),
            ans("look", "info", "colour.srgb"),
            ans("look", "success", "colour.srgb"),
            ans("look", "warning", "colour.srgb"),
            ans("look", "danger", "colour.srgb"),
        ],
        "x.typography" => vec![
            ans("look", "display-face", "type.font_family"),
            ans("look", "body-face", "type.font_family"),
            ans("look", "mono-face", "type.font_family"),
            ans("look", "type-base", "type.font_size"),
            ans("look", "weight-display", "type.font_weight"),
            ans("look", "weight-body", "type.font_weight"),
        ],
        "x.brand_text" => vec![
            ans("brand", "display-name", "text.exact_match"),
            ans("brand", "slogan", "text.exact_match"),
            ans("brand", "short-name", "text.exact_match"),
        ],
        "x.tone.language_tag" => vec![ans("tone", "language-tag", "text.language_tag")],
        "x.tone.prefer_words" => vec![ans("tone", "prefer-words", "text.prefer_words")],
        "x.tone.heading_case" => vec![ans("tone", "heading-case", "text.heading_case")],
        "x.tone.exclamation_marks" => {
            vec![ans("tone", "exclamation-marks", "text.exclamation_marks")]
        }
        "x.tone.emoji" => vec![ans("tone", "emoji", "text.emoji")],
        _ => Vec::new(),
    }
}

pub fn declared() -> Vec<CheckDecl> {
    CHECKS
        .iter()
        .map(|&(id, code)| CheckDecl {
            id: id.to_owned(),
            code,
            answers: cdsq_answers(id),
        })
        .collect()
}

struct XCheck(&'static str, ReasonCode);

impl Check for XCheck {
    fn id(&self) -> &str {
        self.0
    }

    fn code(&self) -> ReasonCode {
        self.1
    }

    fn commit(&self) -> Option<String> {
        option_env!("CGS_BUILD_COMMIT").map(str::to_owned)
    }

    fn run(&self, made: &Made, make: &Make<'_>) -> Finding {
        run_check(self.0, made, make)
    }
}

pub fn all() -> Vec<Box<dyn Check>> {
    CHECKS
        .iter()
        .map(|&(id, code)| Box::new(XCheck(id, code)) as Box<dyn Check>)
        .collect()
}

fn find_output<'a>(outputs: &'a [MadeOutput], role: &str) -> Option<&'a MadeOutput> {
    outputs.iter().find(|o| o.role == role)
}

fn has_entry_field(
    resolved: &BTreeMap<&'static str, &cgs::descriptions::EntryView>,
    cat: &str,
    field: &str,
) -> bool {
    resolved
        .get(cat)
        .and_then(|e| e.field(field))
        .is_some_and(|f| f.value.as_ref().is_some_and(|v| !v.is_null()) || f.example.is_some())
}

fn run_check(id: &str, made: &Made, make: &Make<'_>) -> Finding {
    let style = ResolvedTableStyle::resolve_for_order(
        make.entries,
        make.person_words,
        make.order.language.as_deref(),
        make.design.usual(),
    );
    let resolved = resolved_entries(make.entries);
    match id {
        "x.format" => check_format(made),
        "x.bounds" => check_bounds(made, make),
        "x.marks" => check_marks(made, make),
        "x.formulas" => check_formulas(made, make, &style),
        "x.contrast" => check_contrast(made, &resolved, &style),
        "x.palette" => check_palette(made, make, &resolved, &style),
        "x.typography" => check_typography(made, make, &resolved, &style),
        "x.brand_text" => check_brand_text(made, &resolved, &style),
        "x.tone.language_tag" => check_tone_field("cdsq.tone.language-tag", made, make, &style),
        "x.tone.prefer_words" => check_tone_field("cdsq.tone.prefer-words", made, make, &style),
        "x.tone.heading_case" => check_tone_field("cdsq.tone.heading-case", made, make, &style),
        "x.tone.exclamation_marks" => {
            check_tone_field("cdsq.tone.exclamation-marks", made, make, &style)
        }
        "x.tone.emoji" => check_tone_field("cdsq.tone.emoji", made, make, &style),
        "x.charts" => check_charts(made, make),
        other => Finding::fail(format!("unknown check {other}")),
    }
}

struct ZipEntry {
    name: String,
    compression_label: String,
    uncompressed: Option<Vec<u8>>,
}

fn parse_zip_directory(bytes: &[u8]) -> Result<Vec<ZipEntry>, String> {
    const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("invalid ZIP archive: {e}"))?;
    let mut entries = Vec::with_capacity(archive.len());
    for idx in 0..archive.len() {
        let (name, comp) = {
            let raw = archive
                .by_index_raw(idx)
                .map_err(|e| format!("corrupt ZIP entry metadata: {e}"))?;
            let name = raw
                .name()
                .map(|s| s.into_owned())
                .map_err(|e| format!("corrupt ZIP entry filename: {e}"))?;
            (name, raw.compression())
        };
        if !matches!(
            comp,
            zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
        ) {
            entries.push(ZipEntry {
                name,
                compression_label: format!("{comp:?}"),
                uncompressed: None,
            });
            continue;
        }
        match archive.by_index(idx) {
            Ok(entry) => {
                let mut buf = Vec::new();
                entry
                    .take(MAX_ENTRY_BYTES + 1)
                    .read_to_end(&mut buf)
                    .map_err(|e| format!("corrupt compressed entry {name:?}: {e}"))?;
                if (buf.len() as u64) > MAX_ENTRY_BYTES {
                    return Err(format!("entry {name:?} exceeds {MAX_ENTRY_BYTES} bytes"));
                }
                entries.push(ZipEntry {
                    name,
                    compression_label: format!("{comp:?}"),
                    uncompressed: Some(buf),
                });
            }
            Err(ZipError::CompressionMethodNotSupported(method)) => {
                entries.push(ZipEntry {
                    name,
                    compression_label: format!("{method:?}"),
                    uncompressed: None,
                });
            }
            Err(e) => return Err(format!("corrupt ZIP entry {name:?} at index {idx}: {e}")),
        }
    }
    Ok(entries)
}

fn read_zip_utf8<'a>(entries: &'a [ZipEntry], path: &str) -> Result<&'a str, Finding> {
    let Some(entry) = entries.iter().find(|e| e.name == path) else {
        return Err(Finding::unproven(format!(
            "workbook omits {path}; XML check deferred"
        )));
    };
    let Some(raw) = entry.uncompressed.as_deref() else {
        return Err(Finding::unproven(format!(
            "workbook entry {path} uses unsupported compression ({}); XML inspection deferred",
            entry.compression_label
        )));
    };
    std::str::from_utf8(raw).map_err(|e| {
        Finding::Faults(vec![Fault::new(
            format!("{path} is not valid UTF-8: {e}"),
            "encode OOXML parts in UTF-8",
        )])
    })
}

fn workbook_zip(made: &Made) -> Result<Vec<ZipEntry>, Finding> {
    let Some(wb) = find_output(&made.outputs, "workbook") else {
        return Err(Finding::Faults(vec![Fault::new(
            "missing \"workbook\" output",
            "emit an XLSX workbook under role \"workbook\"",
        )]));
    };
    parse_zip_directory(&wb.bytes).map_err(|e| {
        Finding::Faults(vec![Fault::new(
            format!("invalid XLSX workbook container: {e}"),
            "write a valid OOXML .xlsx ZIP package",
        )])
    })
}

fn check_format(made: &Made) -> Finding {
    let mut faults = Vec::new();
    match find_output(&made.outputs, "table") {
        None => faults.push(Fault::new(
            "missing \"table\" output",
            "emit a CSV or JSON output under role \"table\"",
        )),
        Some(t) if t.bytes.is_empty() => faults.push(Fault::new(
            "\"table\" output has 0 bytes",
            "write non-empty table bytes",
        )),
        Some(t) => match t.media_type.as_str() {
            "text/csv" => match std::str::from_utf8(&t.bytes) {
                Ok(csv) => {
                    if csv.trim().is_empty() {
                        faults.push(Fault::new(
                            "\"table\" CSV is blank",
                            "emit header and row lines in table CSV",
                        ));
                    }
                }
                Err(e) => faults.push(Fault::new(
                    format!("\"table\" CSV is not UTF-8: {e}"),
                    "encode CSV table output as UTF-8",
                )),
            },
            "application/json" => match serde_json::from_slice::<Value>(&t.bytes) {
                Ok(v) => {
                    if v.get("sheets")
                        .and_then(Value::as_array)
                        .is_none_or(Vec::is_empty)
                    {
                        faults.push(Fault::new(
                            "\"table\" JSON has no sheets array",
                            "emit a non-empty sheets array in table JSON",
                        ));
                    }
                }
                Err(e) => faults.push(Fault::new(
                    format!("\"table\" JSON is invalid: {e}"),
                    "serialize valid JSON table output",
                )),
            },
            other => faults.push(Fault::new(
                format!("unexpected \"table\" media type {other:?}"),
                "use text/csv or application/json for role \"table\"",
            )),
        },
    }

    match find_output(&made.outputs, "workbook") {
        None => faults.push(Fault::new(
            "missing \"workbook\" output",
            "emit an XLSX workbook under role \"workbook\"",
        )),
        Some(wb) if wb.bytes.is_empty() => faults.push(Fault::new(
            "\"workbook\" output has 0 bytes",
            "write non-empty workbook bytes",
        )),
        Some(wb) => {
            if wb.media_type != XLSX_MEDIA_TYPE {
                faults.push(Fault::new(
                    format!(
                        "workbook media type {:?}, expected {:?}",
                        wb.media_type, XLSX_MEDIA_TYPE
                    ),
                    "use the OOXML spreadsheet media type for role \"workbook\"",
                ));
            }
            match parse_zip_directory(&wb.bytes) {
                Err(e) => faults.push(Fault::new(
                    format!("invalid XLSX ZIP container: {e}"),
                    "write a valid PKZIP/OOXML .xlsx archive",
                )),
                Ok(entries) => {
                    let names: BTreeSet<&str> = entries.iter().map(|e| e.name.as_str()).collect();
                    if !names.contains("[Content_Types].xml") {
                        faults.push(Fault::new(
                            "XLSX missing [Content_Types].xml",
                            "include [Content_Types].xml in workbook archive",
                        ));
                    }
                    if !names.contains("xl/workbook.xml") {
                        faults.push(Fault::new(
                            "XLSX missing xl/workbook.xml",
                            "include xl/workbook.xml in workbook archive",
                        ));
                    }
                    if !names
                        .iter()
                        .any(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
                    {
                        faults.push(Fault::new(
                            "XLSX missing xl/worksheets/sheet*.xml",
                            "include at least one worksheet XML in workbook archive",
                        ));
                    }
                }
            }
        }
    }

    faults_to_finding(faults)
}

fn check_bounds(made: &Made, make: &Make<'_>) -> Finding {
    let entries = match workbook_zip(made) {
        Ok(e) => e,
        Err(f) => return f,
    };
    let wb_xml = match read_zip_utf8(&entries, "xl/workbook.xml") {
        Ok(x) => x,
        Err(f) => return f,
    };

    let mut faults = Vec::new();
    let names = extract_attr_values(wb_xml, "<sheet ", "name=\"");
    if names.is_empty() {
        faults.push(Fault::new(
            "xl/workbook.xml declares zero <sheet> elements",
            "write one <sheet name=...> element per worksheet",
        ));
    }
    let mut seen = BTreeSet::new();
    for name in &names {
        let unescaped = unescape_xml(name);
        if let Some(err) = invalid_excel_sheet_name(&unescaped) {
            faults.push(Fault::new(
                format!("invalid sheet tab name {unescaped:?}: {err}"),
                "keep Excel sheet names 1..=31 chars without : \\ / ? * [ ]",
            ));
        }
        if !seen.insert(unescaped.to_ascii_lowercase()) {
            faults.push(Fault::new(
                format!("duplicate sheet tab name {unescaped:?}"),
                "use case-insensitively unique sheet names",
            ));
        }
    }
    for expected in brief_sheet_names(make) {
        if !seen.contains(&expected.to_ascii_lowercase()) {
            faults.push(Fault::new(
                format!("xl/workbook.xml omits ordered worksheet {expected:?}"),
                "emit one <sheet> element for every worksheet in the plan",
            ));
        }
    }

    faults_to_finding(faults)
}

fn check_marks(made: &Made, make: &Make<'_>) -> Finding {
    let mut faults = Vec::new();
    let has_sheet = made
        .marks
        .iter()
        .any(|m| m.id == "sheet" && m.kind == MarkKind::Place);
    let has_range = made
        .marks
        .iter()
        .any(|m| m.id == "cell-range" && m.kind == MarkKind::Place);
    if !has_sheet {
        faults.push(Fault::new(
            "missing summary \"sheet\" mark",
            "emit a Place mark with id \"sheet\"",
        ));
    }
    if !has_range {
        faults.push(Fault::new(
            "missing summary \"cell-range\" mark",
            "emit a Place mark with id \"cell-range\"",
        ));
    }
    for name in brief_sheet_names(make) {
        let found = made.marks.iter().any(|m| {
            m.id.starts_with("sheet:")
                && matches!(&m.position, MarkPosition::Text(pos) if pos == &name)
        });
        if !found {
            faults.push(Fault::new(
                format!("missing sheet mark for {name:?}"),
                "emit a sheet:<id> mark for every worksheet",
            ));
        }
    }
    faults_to_finding(faults)
}

fn check_formulas(made: &Made, make: &Make<'_>, style: &ResolvedTableStyle) -> Finding {
    let mut faults = Vec::new();
    if let Some(tbl) = find_output(&made.outputs, "table") {
        scan_table_formula_errors(tbl, &mut faults);
    }

    let entries = match workbook_zip(made) {
        Ok(e) => e,
        Err(f) => return f,
    };
    let mut saw_sheet = false;
    let mut compressed_sheets = Vec::new();
    for e in &entries {
        if e.name.starts_with("xl/worksheets/sheet") && e.name.ends_with(".xml") {
            saw_sheet = true;
            match &e.uncompressed {
                Some(raw) => {
                    let xml = String::from_utf8_lossy(raw);
                    scan_worksheet_formula_errors(&e.name, &xml, &mut faults);
                }
                None => compressed_sheets.push(e.name.as_str()),
            }
        }
    }

    if let Some(Value::Array(arr)) = made.settings.get("modelChecks") {
        for item in arr {
            if let Ok(mc) = serde_json::from_value::<EvaluatedModelCheck>(item.clone())
                && !mc.passed
            {
                faults.push(Fault::new(
                    format!(
                        "model check {:?} ({}) failed with value {:?}",
                        mc.id, mc.label, mc.value
                    ),
                    format!("fix model formula {}", mc.formula),
                ));
            }
        }
    }

    if make.order.kind == KIND_MODEL && !make.order.rough {
        let has_assumptions = made
            .marks
            .iter()
            .any(|m| m.id == "sheet:assumptions" && m.kind == MarkKind::Place);
        if !has_assumptions {
            faults.push(Fault::new(
                "finished table.model lacks dedicated Assumptions sheet",
                "keep literal drivers on a dedicated Assumptions sheet",
            ));
        }
    }

    let mut formualizer_unproven = Vec::new();
    if compressed_sheets.is_empty() && saw_sheet {
        if !entries
            .iter()
            .any(|e| e.name == "xl/_rels/workbook.xml.rels")
        {
            faults.push(Fault::new(
                "XLSX missing xl/_rels/workbook.xml.rels; cannot map worksheets for formula verification",
                "include xl/_rels/workbook.xml.rels in workbook archive",
            ));
        } else if let Some(wb) = find_output(&made.outputs, "workbook") {
            let expected = expected_sheets(make, style).ok();
            match verify_workbook_against_plan(&wb.bytes, expected.as_deref()) {
                Ok(report) => {
                    for mismatch in report.mismatches {
                        faults.push(Fault::new(
                            mismatch,
                            "write exact planned literals, formulas, and cached values matching cgsx and formualizer",
                        ));
                    }
                    formualizer_unproven.extend(report.unsupported);
                }
                Err(err) => faults.push(Fault::new(
                    format!("workbook readback/recalculation failed: {err}"),
                    "emit valid OOXML workbook sheets, formulas, and named references",
                )),
            }
        }
    }

    if !faults.is_empty() {
        return Finding::Faults(faults);
    }
    if !saw_sheet {
        return Finding::unproven("workbook omits xl/worksheets/sheet*.xml; formula scan deferred");
    }
    if !compressed_sheets.is_empty() {
        return Finding::unproven(format!(
            "worksheet XML uses unsupported compression ({}); cannot inspect formula cells",
            compressed_sheets.join(", ")
        ));
    }
    if !formualizer_unproven.is_empty() {
        return Finding::unproven(format!(
            "formualizer could not calculate: {}",
            formualizer_unproven.join("; ")
        ));
    }
    Finding::Pass
}

/// Result of reading an `.xlsx` workbook with `calamine`, comparing against `cgsx`'s planned
/// values, and recalculating every formula independently via `formualizer`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormualizerReport {
    pub checked_formulas: usize,
    pub mismatches: Vec<String>,
    pub unsupported: Vec<String>,
}

/// Reads cached values and formulas from `.xlsx` bytes using `calamine`, evaluates the workbook
/// independently using `formualizer`, compares every formula cell against its cached value,
/// and explicitly names any formula cell that `formualizer` cannot calculate.
pub fn verify_workbook_with_formualizer(wb_bytes: &[u8]) -> Result<FormualizerReport, String> {
    verify_workbook_against_plan(wb_bytes, None)
}

/// Verifies `.xlsx` bytes via `calamine` and `formualizer` against `expected_sheets` when given
/// (checking every planned literal and formula cell), failing on missing sheets or read errors.
pub fn verify_workbook_against_plan(
    wb_bytes: &[u8],
    expected: Option<&[PlannedSheet]>,
) -> Result<FormualizerReport, String> {
    let mut cal_wb: Xlsx<Cursor<Vec<u8>>> =
        open_workbook_from_rs(Cursor::new(wb_bytes.to_vec()))
            .map_err(|e| format!("calamine failed to open workbook: {e}"))?;

    let adapter = CalamineAdapter::open_bytes(wb_bytes.to_vec())
        .map_err(|e| format!("formualizer calamine adapter failed: {e}"))?;
    let mut f_wb =
        FWorkbook::from_reader(adapter, LoadStrategy::EagerAll, WorkbookConfig::ephemeral())
            .map_err(|e| format!("formualizer workbook load failed: {e}"))?;
    let _ = f_wb
        .evaluate_all()
        .map_err(|e| format!("formualizer evaluate_all failed: {e}"))?;

    let sheet_names = cal_wb.sheet_names().to_vec();
    let mut report = FormualizerReport::default();

    if let Some(exp_sheets) = expected {
        for exp_sheet in exp_sheets {
            if !sheet_names.iter().any(|s| s == &exp_sheet.name) {
                report.mismatches.push(format!(
                    "workbook omits expected sheet {:?}",
                    exp_sheet.name
                ));
                continue;
            }
            let formulas = cal_wb.worksheet_formula(&exp_sheet.name).map_err(|e| {
                format!(
                    "calamine failed reading formulas on {:?}: {e}",
                    exp_sheet.name
                )
            })?;
            let values = cal_wb.worksheet_range(&exp_sheet.name).map_err(|e| {
                format!(
                    "calamine failed reading values on {:?}: {e}",
                    exp_sheet.name
                )
            })?;

            for exp_cell in &exp_sheet.cells {
                let r0 = exp_cell.row - 1;
                let c0 = exp_cell.col - 1;
                let cell_ref = format!("{}!{}", exp_sheet.name, exp_cell.a1);
                let cached = values.get_value((r0, c0)).cloned().unwrap_or(Data::Empty);

                if !cached_matches_expected(&cached, &exp_cell.value) {
                    report.mismatches.push(format!(
                        "{cell_ref}: calamine read cached={cached:?}, expected={:?}",
                        exp_cell.value
                    ));
                }

                if let Some(exp_formula) = &exp_cell.formula {
                    let read_f = formulas
                        .get_value((r0, c0))
                        .map(String::as_str)
                        .unwrap_or("")
                        .trim();
                    if read_f.is_empty() {
                        report.mismatches.push(format!(
                            "{cell_ref}: expected formula {:?} was dropped",
                            exp_formula
                        ));
                    } else {
                        report.checked_formulas += 1;
                        let recalc = f_wb
                            .get_value(&exp_sheet.name, exp_cell.row, exp_cell.col)
                            .unwrap_or(LiteralValue::Empty);
                        match &recalc {
                            LiteralValue::Error(err)
                                if err.kind == ExcelErrorKind::NImpl
                                    || (err.kind == ExcelErrorKind::Name
                                        && !matches!(cached, Data::Error(_))
                                        && read_f.contains("_xlfn.")) =>
                            {
                                let msg = err
                                    .message
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("not implemented in formualizer");
                                report
                                    .unsupported
                                    .push(format!("{cell_ref} (={read_f}): {msg}"));
                            }
                            _ if !recalc_matches_expected(&recalc, &exp_cell.value) => {
                                report.mismatches.push(format!(
                                    "{cell_ref} (={read_f}): formualizer={recalc:?}, expected={:?}",
                                    exp_cell.value
                                ));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    } else {
        for sheet in &sheet_names {
            let formulas = cal_wb
                .worksheet_formula(sheet)
                .map_err(|e| format!("calamine failed reading formulas on {sheet:?}: {e}"))?;
            let values = cal_wb
                .worksheet_range(sheet)
                .map_err(|e| format!("calamine failed reading values on {sheet:?}: {e}"))?;
            let (f_sr, f_sc) = formulas.start().unwrap_or((0, 0));
            for (rel_r, row) in formulas.rows().enumerate() {
                for (rel_c, f_text) in row.iter().enumerate() {
                    let expr = f_text.trim();
                    if expr.is_empty() {
                        continue;
                    }
                    let abs_r0 = f_sr + rel_r as u32;
                    let abs_c0 = f_sc + rel_c as u32;
                    report.checked_formulas += 1;

                    let cached = values
                        .get_value((abs_r0, abs_c0))
                        .cloned()
                        .unwrap_or(Data::Empty);
                    let recalc = f_wb
                        .get_value(sheet, abs_r0 + 1, abs_c0 + 1)
                        .unwrap_or(LiteralValue::Empty);
                    let cell_ref = format!("{sheet}!{}{}", col_to_letters(abs_c0 + 1), abs_r0 + 1);

                    match &recalc {
                        LiteralValue::Error(err)
                            if err.kind == ExcelErrorKind::NImpl
                                || (err.kind == ExcelErrorKind::Name
                                    && !matches!(cached, Data::Error(_))
                                    && expr.contains("_xlfn.")) =>
                        {
                            let msg = err
                                .message
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("not implemented in formualizer");
                            report
                                .unsupported
                                .push(format!("{cell_ref} (={expr}): {msg}"));
                        }
                        _ => {
                            if !cached_matches_recalc(&cached, &recalc) {
                                report.mismatches.push(format!(
                                    "{cell_ref} (={expr}): cached={cached:?}, formualizer={recalc:?}"
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(report)
}

fn cached_matches_expected(cached: &Data, expected: &CellValue) -> bool {
    match (cached, expected) {
        (Data::Empty, CellValue::Empty) => true,
        (Data::Empty, CellValue::Text(s)) => s.is_empty(),
        (Data::Float(a), CellValue::Number(b)) => float_eq(*a, *b),
        (Data::Int(a), CellValue::Number(b)) => float_eq(*a as f64, *b),
        (Data::Bool(a), CellValue::Bool(b)) => a == b,
        (Data::String(a), CellValue::Text(b)) => a == b,
        (Data::Error(e), CellValue::Error(s)) => format!("{e:?}").contains(s.as_str()),
        _ => false,
    }
}

fn recalc_matches_expected(recalc: &LiteralValue, expected: &CellValue) -> bool {
    match (recalc, expected) {
        (LiteralValue::Empty, CellValue::Empty) => true,
        (LiteralValue::Empty, CellValue::Text(s)) => s.is_empty(),
        (LiteralValue::Number(a), CellValue::Number(b)) => float_eq(*a, *b),
        (LiteralValue::Int(a), CellValue::Number(b)) => float_eq(*a as f64, *b),
        (LiteralValue::Boolean(a), CellValue::Bool(b)) => a == b,
        (LiteralValue::Text(a), CellValue::Text(b)) => a == b,
        (LiteralValue::Error(e), CellValue::Error(s)) => format!("{e:?}").contains(s.as_str()),
        _ => false,
    }
}

fn cached_matches_recalc(cached: &Data, recalc: &LiteralValue) -> bool {
    match (cached, recalc) {
        (Data::Empty, LiteralValue::Empty) => true,
        (Data::Float(a), LiteralValue::Number(b)) => float_eq(*a, *b),
        (Data::Float(a), LiteralValue::Int(b)) => float_eq(*a, *b as f64),
        (Data::Int(a), LiteralValue::Int(b)) => a == b,
        (Data::Int(a), LiteralValue::Number(b)) => float_eq(*a as f64, *b),
        (Data::Bool(a), LiteralValue::Boolean(b)) => a == b,
        (Data::String(a), LiteralValue::Text(b)) => a == b,
        (Data::Error(e1), LiteralValue::Error(e2)) => format!("{e1:?}") == format!("{e2:?}"),
        _ => false,
    }
}

fn float_eq(a: f64, b: f64) -> bool {
    if !a.is_finite() || !b.is_finite() {
        return false;
    }
    let scale = a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= 1e-6 * scale
}

fn check_contrast(
    made: &Made,
    resolved: &BTreeMap<&'static str, &cgs::descriptions::EntryView>,
    style: &ResolvedTableStyle,
) -> Finding {
    let entries = match workbook_zip(made) {
        Ok(e) => e,
        Err(f) => return f,
    };
    let styles_xml = match read_zip_utf8(&entries, "xl/styles.xml") {
        Ok(s) => s,
        Err(f) => return f,
    };

    let parsed = parse_styles_sheet(styles_xml);
    if parsed.cell_xfs.is_empty() {
        return Finding::unproven(
            "xl/styles.xml defines no <cellXfs> entries for contrast measurement",
        );
    }

    let default_ground = parsed
        .cell_xfs
        .first()
        .and_then(|xf| parsed.fills.get(xf.fill_id))
        .and_then(|f| f.solid_fg_hex.as_deref());

    let want_min = style.look.contrast_min.max(1.0);
    let want_mark_min = style.graphic.mark_contrast_min.max(1.0);
    let mut faults = Vec::new();
    let mut measured_pairs = 0usize;
    let mut measured_borders = 0usize;

    for (xi, xf) in parsed.cell_xfs.iter().enumerate() {
        let fg_opt = parsed
            .fonts
            .get(xf.font_id)
            .and_then(|f| f.color_hex.as_deref());
        let bg_opt = parsed
            .fills
            .get(xf.fill_id)
            .and_then(|f| f.solid_fg_hex.as_deref())
            .or(default_ground);
        if let (Some(fg_hex), Some(bg_hex)) = (fg_opt, bg_opt)
            && let (Ok(fg), Ok(bg)) = (Rgba::parse(fg_hex), Rgba::parse(bg_hex))
        {
            measured_pairs += 1;
            let ratio = contrast(fg, bg);
            if ratio + 1e-6 < want_min {
                faults.push(Fault::new(
                    format!(
                        "cellXfs[{xi}] text contrast {ratio:.2}:1 is below {want_min:.1}:1 ({fg_hex} on {bg_hex})"
                    ),
                    "adjust workbook font/fill colours in xl/styles.xml to satisfy contrast-min",
                ));
            }
        }
        if has_entry_field(resolved, "graphic", "mark-contrast-min")
            && let (Some(border), Some(bg_hex)) = (parsed.borders.get(xf.border_id), bg_opt)
            && let Ok(bg) = Rgba::parse(bg_hex)
        {
            for b_hex in &border.colors_hex {
                if let Ok(b_rgb) = Rgba::parse(b_hex) {
                    measured_borders += 1;
                    let ratio = contrast(b_rgb, bg);
                    if ratio + 1e-6 < want_mark_min {
                        faults.push(Fault::new(
                            format!(
                                "cellXfs[{xi}] border contrast {ratio:.2}:1 is below mark-contrast-min {want_mark_min:.1}:1 ({b_hex} on {bg_hex})"
                            ),
                            "adjust border/gridline contrast in xl/styles.xml",
                        ));
                    }
                }
            }
        }
    }

    if !faults.is_empty() {
        return Finding::Faults(faults);
    }
    if measured_pairs == 0 {
        return Finding::unproven(
            "xl/styles.xml lacks resolvable font/fill colour pairs in <cellXfs>",
        );
    }
    if has_entry_field(resolved, "graphic", "mark-contrast-min") && measured_borders == 0 {
        return Finding::unproven(
            "xl/styles.xml lacks resolvable border/fill colour pairs for mark-contrast-min",
        );
    }
    Finding::Pass
}

fn check_palette(
    made: &Made,
    make: &Make<'_>,
    resolved: &BTreeMap<&'static str, &cgs::descriptions::EntryView>,
    style: &ResolvedTableStyle,
) -> Finding {
    let entries = match workbook_zip(made) {
        Ok(e) => e,
        Err(f) => return f,
    };
    let styles_xml = match read_zip_utf8(&entries, "xl/styles.xml") {
        Ok(s) => s,
        Err(f) => return f,
    };

    let present_hexes: BTreeSet<String> = extract_argb_colors(styles_xml).into_iter().collect();
    if present_hexes.is_empty() {
        return Finding::unproven("xl/styles.xml contains no sRGB palette tokens");
    }

    let mut styles_and_tabs = present_hexes.clone();
    let mut has_multi_data_rows = false;
    for e in &entries {
        if e.name.starts_with("xl/worksheets/sheet")
            && e.name.ends_with(".xml")
            && let Some(raw) = &e.uncompressed
        {
            let xml = String::from_utf8_lossy(raw);
            if xml.matches("<row ").count() >= 3 {
                has_multi_data_rows = true;
            }
            for block in element_blocks(&xml, "tabColor") {
                for hex in extract_argb_colors(block) {
                    styles_and_tabs.insert(hex);
                }
            }
        }
    }

    let has_model_checks = made
        .settings
        .get("modelChecks")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let has_failed_check = made
        .settings
        .get("modelChecks")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|c| c["passed"].as_bool() == Some(false)));
    let has_totals = made
        .settings
        .get("sheets")
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|s| !s["totalRange"].is_null()));
    let data_sheet_count = made
        .settings
        .get("sheets")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|s| !matches!(s["id"].as_str(), Some("assumptions" | "checks")))
                .count()
        })
        .unwrap_or(1)
        .max(1);
    let has_notes = entries
        .iter()
        .any(|e| e.name.starts_with("xl/comments") && e.name.ends_with(".xml"));

    let strat = style.graphic.colour_strategy.as_str();
    let is_mono = matches!(strat, "monochrome" | "achromatic");
    let is_two_tone = strat == "two-tone";
    let is_substrate =
        style.look.polarity == "substrate" || style.graphic.canvas_ground == "transparent";
    let canvas_ground = style.graphic.canvas_ground.as_str();

    let mut faults = Vec::new();
    for (field, hex, needed, check_tabs) in [
        (
            "ground",
            &style.look.ground,
            !is_substrate && canvas_ground == "look-ground",
            false,
        ),
        (
            "surface",
            &style.look.surface,
            (!is_substrate && has_totals)
                || is_two_tone
                || (!is_substrate && canvas_ground == "look-surface"),
            false,
        ),
        (
            "surface-alt",
            &style.look.surface_alt,
            !is_substrate && has_multi_data_rows && style.graphic.fill_opacity >= 50.0,
            false,
        ),
        ("ink", &style.look.ink, true, false),
        (
            "ink-muted",
            &style.look.ink_muted,
            make.order.kind == KIND_MODEL || has_notes,
            false,
        ),
        ("accent", &style.look.accent, !is_mono, true),
        (
            "accent-ink",
            &style.look.accent_ink,
            !is_mono && !is_two_tone,
            false,
        ),
        (
            "border",
            &style.look.border,
            // A line of no width is not drawn and has no colour; a total always has its double rule.
            (style.graphic.gridlines != "none" && style.graphic.stroke_width_px > 0.0)
                || has_totals,
            false,
        ),
        (
            "info",
            &style.look.info,
            !is_mono && !is_two_tone && has_model_checks,
            true,
        ),
        ("success", &style.look.success, has_model_checks, false),
        ("danger", &style.look.danger, has_failed_check, false),
    ] {
        let pool = if check_tabs {
            &styles_and_tabs
        } else {
            &present_hexes
        };
        if needed
            && has_entry_field(resolved, "look", field)
            && !pool.contains(&hex.to_ascii_uppercase())
        {
            faults.push(Fault::new(
                format!("xl/styles.xml missing look.{field} colour {hex}"),
                "emit every active look colour token into xl/styles.xml",
            ));
        }
    }

    if !is_mono && !is_two_tone && has_entry_field(resolved, "look", "palette") {
        for hex in style.look.palette.iter().take(data_sheet_count) {
            if !styles_and_tabs.contains(&hex.to_ascii_uppercase()) {
                faults.push(Fault::new(
                    format!("xl/styles.xml missing look.palette series colour {hex}"),
                    "emit look.palette series fills into xl/styles.xml or sheet tab colours",
                ));
            }
        }
    }

    let parsed = parse_styles_sheet(styles_xml);
    let body_xf = parsed.cell_xfs.first();
    let body_ink = body_xf
        .and_then(|xf| parsed.fonts.get(xf.font_id))
        .and_then(|f| f.color_hex.as_deref())
        .and_then(|h| Rgba::parse(h).ok());
    let body_ground = body_xf
        .and_then(|xf| parsed.fills.get(xf.fill_id))
        .and_then(|f| f.solid_fg_hex.as_deref())
        .and_then(|h| Rgba::parse(h).ok());

    let polarity_asked = has_entry_field(resolved, "look", "polarity")
        || has_entry_field(resolved, "brand", "polarity")
        || has_entry_field(resolved, "graphic", "polarity");

    let mut unproven_reasons = Vec::new();
    if is_substrate {
        if let Some(g) = body_ground {
            faults.push(Fault::new(
                format!(
                    "output cellXfs[0] sets opaque solid fill {} under transparent/substrate canvas",
                    g.hex()
                ),
                "use patternType=\"none\" on cellXfs[0] fill when polarity is \"substrate\" or canvas-ground is \"transparent\"",
            ));
        }
    } else {
        match (body_ground, body_ink) {
            (Some(g), Some(i)) => {
                let g_lum = g.luminance();
                let i_lum = i.luminance();
                let ok = match style.look.polarity.as_str() {
                    "light" => g_lum > i_lum,
                    "dark" => g_lum < i_lum,
                    _ => true,
                };
                if !ok {
                    faults.push(Fault::new(
                        format!(
                            "output cellXfs[0] ground ({:.2}) and ink ({:.2}) invert polarity {:?}",
                            g_lum, i_lum, style.look.polarity
                        ),
                        "align workbook cellXfs[0] fill and font luminance polarity",
                    ));
                }
            }
            _ if polarity_asked => {
                unproven_reasons.push(
                    "xl/styles.xml lacks cellXfs[0] fill+font colours to measure polarity"
                        .to_owned(),
                );
            }
            _ => {}
        }
    }

    if !faults.is_empty() {
        return Finding::Faults(faults);
    }
    if !unproven_reasons.is_empty() {
        return Finding::unproven(unproven_reasons.join("; "));
    }
    Finding::Pass
}

fn check_typography(
    made: &Made,
    make: &Make<'_>,
    resolved: &BTreeMap<&'static str, &cgs::descriptions::EntryView>,
    style: &ResolvedTableStyle,
) -> Finding {
    let entries = match workbook_zip(made) {
        Ok(e) => e,
        Err(f) => return f,
    };
    let styles_xml = match read_zip_utf8(&entries, "xl/styles.xml") {
        Ok(s) => s,
        Err(f) => return f,
    };

    let parsed = parse_styles_sheet(styles_xml);
    let names: Vec<&str> = parsed
        .fonts
        .iter()
        .filter_map(|f| f.name.as_deref())
        .collect();
    if names.is_empty() {
        return Finding::unproven("xl/styles.xml defines no font <name val=.../> elements");
    }

    let mut faults = Vec::new();
    for (field, stack, needed) in [
        ("display-face", &style.look.display_face, true),
        ("body-face", &style.look.body_face, true),
        (
            "mono-face",
            &style.look.mono_face,
            make.order.kind == KIND_MODEL,
        ),
    ] {
        if needed
            && has_entry_field(resolved, "look", field)
            && let Some(primary) = stack.first()
            && !names.iter().any(|n| n.eq_ignore_ascii_case(primary))
        {
            faults.push(Fault::new(
                format!("xl/styles.xml missing look.{field} primary font {primary:?}"),
                "emit display, body, and mono fonts into xl/styles.xml",
            ));
        }
    }

    if has_entry_field(resolved, "look", "type-base") {
        let want_pt = style.body_pt();
        let body_font_size = parsed
            .cell_xfs
            .first()
            .and_then(|xf| parsed.fonts.get(xf.font_id))
            .and_then(|f| f.size_pt);
        match body_font_size {
            Some(sz) if (sz - want_pt).abs() <= 0.11 => {}
            Some(sz) => faults.push(Fault::new(
                format!("xl/styles.xml body font size is {sz} pt, expected {want_pt} pt"),
                "emit body font size (type-base * 0.75) in xl/styles.xml",
            )),
            None => faults.push(Fault::new(
                format!("xl/styles.xml missing body font size {want_pt} pt"),
                "emit body font size (type-base * 0.75) on cellXfs[0] font in xl/styles.xml",
            )),
        }
    }

    let mut unproven = Vec::new();
    if has_entry_field(resolved, "look", "weight-display") {
        let display_primary = style.look.display_face.first().map(String::as_str);
        let display_font = parsed
            .cell_xfs
            .iter()
            .skip(1)
            .filter_map(|xf| parsed.fonts.get(xf.font_id))
            .next()
            .or_else(|| {
                display_primary.and_then(|p| {
                    parsed
                        .fonts
                        .iter()
                        .find(|f| f.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(p)))
                })
            });
        match display_font {
            Some(f) if style.display_bold() && !f.bold => {
                faults.push(Fault::new(
                    "xl/styles.xml display font missing <b/> bold flag for weight-display >= 600",
                    "apply bold flag to display/header font in xl/styles.xml",
                ));
            }
            Some(f) if !style.display_bold() && f.bold => {
                faults.push(Fault::new(
                    "xl/styles.xml display font has <b/> bold flag although weight-display < 600",
                    "omit bold flag on display/header font when weight-display < 600",
                ));
            }
            None => {
                unproven.push(
                    "xl/styles.xml lacks a distinguishable display font for weight-display"
                        .to_owned(),
                );
            }
            Some(_) => {}
        }
    }

    if has_entry_field(resolved, "look", "weight-body") {
        let body_font = parsed
            .cell_xfs
            .first()
            .and_then(|xf| parsed.fonts.get(xf.font_id));
        match body_font {
            Some(f) if style.body_bold() && !f.bold => {
                faults.push(Fault::new(
                    "xl/styles.xml cellXfs[0] body font missing <b/> bold flag for weight-body >= 600",
                    "apply bold flag to body font when weight-body >= 600",
                ));
            }
            Some(f) if !style.body_bold() && f.bold => {
                faults.push(Fault::new(
                    "xl/styles.xml cellXfs[0] body font has <b/> bold flag although weight-body < 600",
                    "omit bold flag on regular body font when weight-body < 600",
                ));
            }
            None => {
                unproven.push("xl/styles.xml lacks cellXfs[0] font for weight-body".to_owned());
            }
            Some(_) => {}
        }
    }

    if !faults.is_empty() {
        return Finding::Faults(faults);
    }
    if !unproven.is_empty() {
        return Finding::unproven(unproven.join("; "));
    }
    Finding::Pass
}

fn check_brand_text(
    made: &Made,
    resolved: &BTreeMap<&'static str, &cgs::descriptions::EntryView>,
    style: &ResolvedTableStyle,
) -> Finding {
    let need_any = has_entry_field(resolved, "brand", "display-name")
        || has_entry_field(resolved, "brand", "slogan")
        || has_entry_field(resolved, "brand", "short-name");
    if !need_any {
        return Finding::Pass;
    }

    let entries = match workbook_zip(made) {
        Ok(e) => e,
        Err(f) => return f,
    };

    let mut corpus = String::new();
    let mut saw_uncompressed = false;
    let mut compressed_candidates = Vec::new();
    for e in &entries {
        if e.name.starts_with("xl/worksheets/sheet")
            || e.name == "xl/sharedStrings.xml"
            || e.name == "docProps/core.xml"
        {
            match &e.uncompressed {
                Some(raw) => {
                    saw_uncompressed = true;
                    corpus.push_str(&unescape_xml(&String::from_utf8_lossy(raw)));
                    corpus.push('\n');
                }
                None => compressed_candidates.push(e.name.as_str()),
            }
        }
    }
    if !saw_uncompressed {
        return Finding::unproven("workbook XML is compressed; brand text inspection deferred");
    }

    let mut faults = Vec::new();
    for (field, val) in [
        ("display-name", &style.brand.display_name),
        ("slogan", &style.brand.slogan),
        ("short-name", &style.brand.short_name),
    ] {
        if has_entry_field(resolved, "brand", field)
            && let Some(expected) = val
            && !corpus.contains(expected.as_str())
        {
            if !compressed_candidates.is_empty() {
                return Finding::unproven(format!(
                    "brand.{field} not in uncompressed XML and {} candidate parts are compressed",
                    compressed_candidates.len()
                ));
            }
            faults.push(Fault::new(
                format!("workbook omits verbatim brand.{field} {expected:?}"),
                "write brand display-name, slogan, and short-name verbatim into sheet header/metadata",
            ));
        }
    }

    faults_to_finding(faults)
}

fn check_charts(made: &Made, make: &Make<'_>) -> Finding {
    let Some(Value::Array(arr)) = made.settings.get("charts") else {
        return Finding::Pass;
    };
    let mut faults = Vec::new();
    for item in arr {
        let Ok(ch) = serde_json::from_value::<AttachedChart>(item.clone()) else {
            continue;
        };
        let mark_id = format!("cell-range:chart:{}", ch.role);
        if !made
            .marks
            .iter()
            .any(|m| m.id == mark_id && m.kind == MarkKind::Place)
        {
            faults.push(Fault::new(
                format!("attached chart {:?} lacks mark {mark_id:?}", ch.role),
                "emit cell-range:chart:<role> mark for every contracted chart",
            ));
        }
        if !make.order.rough && ch.rough {
            faults.push(Fault::new(
                format!("finished workbook references rough chart {:?}", ch.role),
                "re-order finished chart part before accepting finished workbook",
            ));
        }
    }
    faults_to_finding(faults)
}

fn check_tone_field(
    cdsq_id: &str,
    made: &Made,
    make: &Make<'_>,
    style: &ResolvedTableStyle,
) -> Finding {
    let spec = &style.tone.spec;
    let is_active = match cdsq_id {
        "cdsq.tone.language-tag" => {
            spec.language_tag.is_some()
                || (make.entries.contains_key("tone") && make.order.language.is_some())
        }
        "cdsq.tone.prefer-words" => spec.prefer_words.is_some(),
        "cdsq.tone.heading-case" => spec.heading_case.is_some(),
        "cdsq.tone.exclamation-marks" => spec.exclamation_marks.is_some(),
        "cdsq.tone.emoji" => spec.emoji.is_some(),
        _ => false,
    };
    if !is_active {
        return Finding::Pass;
    }

    let Some(wb_out) = find_output(&made.outputs, "workbook") else {
        return Finding::fail("workbook output missing");
    };
    let entries = match parse_zip_directory(&wb_out.bytes) {
        Ok(e) => e,
        Err(reason) => return Finding::fail(reason),
    };
    let core = match read_zip_utf8(&entries, "docProps/core.xml") {
        Ok(s) => s,
        Err(f) => return f,
    };
    let mut cal_wb: Xlsx<Cursor<Vec<u8>>> =
        match open_workbook_from_rs(Cursor::new(wb_out.bytes.clone())) {
            Ok(wb) => wb,
            Err(e) => return Finding::unproven(format!("cannot read workbook for {cdsq_id}: {e}")),
        };

    let mut md_lines = Vec::new();
    for tag in ["dc:title", "title"] {
        if let Some(raw) = extract_xml_tag_text(core, tag) {
            let text = wrap_sheet_cell_refs(&unescape_xml(raw));
            if !text.is_empty() {
                md_lines.push(format!("# {text}"));
                md_lines.push(String::new());
            }
            break;
        }
    }
    for tag in ["dc:description", "description", "dc:subject", "subject"] {
        if let Some(raw) = extract_xml_tag_text(core, tag) {
            let text = wrap_sheet_cell_refs(&unescape_xml(raw));
            if !text.is_empty() {
                md_lines.push(text);
                md_lines.push(String::new());
            }
            break;
        }
    }

    let sheet_names = cal_wb.sheet_names().to_vec();
    for sname in &sheet_names {
        let range = match cal_wb.worksheet_range(sname) {
            Ok(r) => r,
            Err(e) => {
                return Finding::unproven(format!(
                    "cannot read worksheet {sname:?} for {cdsq_id}: {e}"
                ));
            }
        };
        for (ri, row) in range.rows().enumerate() {
            for cell in row {
                if let Data::String(s) = cell {
                    let clean = wrap_sheet_cell_refs(s.trim());
                    if !clean.is_empty() {
                        if ri == 0 {
                            md_lines.push(format!("# {clean}"));
                        } else {
                            md_lines.push(clean);
                        }
                    }
                }
            }
            if ri == 0 {
                md_lines.push(String::new());
            }
        }
        md_lines.push(String::new());
    }

    let doc_md = md_lines.join("\n");
    let opts = cgs_tone::CheckOptions {
        language_override: make.order.language.as_deref(),
        ..Default::default()
    };
    match cgs_tone::check(cdsq_id, spec, &doc_md, &opts) {
        cgs_tone::CheckOutcome::Pass => Finding::Pass,
        cgs_tone::CheckOutcome::Fail(cfaults) => Finding::Faults(
            cfaults
                .into_iter()
                .map(|f| Fault {
                    note: format!("{cdsq_id}: {}", f.note),
                    fix: Some(f.fix),
                    place: Some(f.place),
                    time_ms: None,
                    cause: None,
                })
                .collect(),
        ),
        cgs_tone::CheckOutcome::Unproven { reason } => {
            Finding::unproven(format!("{cdsq_id}: {reason}"))
        }
    }
}

fn extract_xml_tag_text<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(&xml[start..end])
}

/// Wraps Excel sheet-cell tokens such as `Revenue!C5` or `'Q1'!$B$2` in backticks so
/// `cgs_tone` reads them as inline code rather than prose exclamation marks.
fn wrap_sheet_cell_refs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'!' && idx > last {
            let after = &text[idx + 1..];
            let mut chars = after.chars().peekable();
            if chars.peek() == Some(&'$') {
                chars.next();
            }
            let mut cols = 0usize;
            while chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                chars.next();
                cols += 1;
            }
            let mut has_digits = false;
            if (1..=3).contains(&cols) {
                if chars.peek() == Some(&'$') {
                    chars.next();
                }
                while chars.peek().is_some_and(|c| c.is_ascii_digit()) {
                    chars.next();
                    has_digits = true;
                }
            }
            let prev_ok = text[last..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\'');
            if prev_ok && has_digits {
                let mut start = idx;
                while start > last {
                    let prev = text[last..start].chars().next_back().unwrap();
                    if prev.is_alphanumeric() || matches!(prev, '_' | '\'' | '.') {
                        start -= prev.len_utf8();
                    } else {
                        break;
                    }
                }
                let b = after.as_bytes();
                let mut p = 0usize;
                if b.get(p) == Some(&b'$') {
                    p += 1;
                }
                while b.get(p).is_some_and(u8::is_ascii_alphabetic) {
                    p += 1;
                }
                if b.get(p) == Some(&b'$') {
                    p += 1;
                }
                while b.get(p).is_some_and(u8::is_ascii_digit) {
                    p += 1;
                }
                let end = idx + 1 + p;
                out.push_str(&text[last..start]);
                out.push('`');
                out.push_str(&text[start..end]);
                out.push('`');
                last = end;
            }
        }
    }
    out.push_str(&text[last..]);
    out
}

pub fn unmeasured_entry_checks(
    entry_checks: &[EntryCheck],
    answers_map: &BTreeMap<(&str, &str), &str>,
) -> Vec<MadeEntryCheck> {
    let mut out = Vec::new();
    for ec in entry_checks {
        if ec.open || ec.who != cgs::reason::Judged::Code {
            continue;
        }
        if answers_map.contains_key(&(ec.category.as_str(), ec.field.as_str())) {
            continue;
        }
        out.push(MadeEntryCheck {
            category: ec.category.clone(),
            field: ec.field.clone(),
            finding: Finding::unproven(format!(
                "no automated spreadsheet measurement implemented for {}.{}",
                ec.category, ec.field
            )),
            judge: None,
        });
    }
    out
}

fn brief_sheet_names(make: &Make<'_>) -> Vec<String> {
    match make.order.kind.as_str() {
        KIND_SHEET => SheetBrief::from_map(&make.order.brief, make.order.rough)
            .map(|b| b.sheets.into_iter().map(|s| s.name).collect())
            .unwrap_or_default(),
        KIND_MODEL => ModelBrief::from_map(&make.order.brief, make.order.rough)
            .map(|b| {
                let mut names = vec!["Assumptions".to_owned()];
                names.extend(b.sheets.into_iter().map(|s| s.name));
                if !b.checks.is_empty() {
                    names.push("Checks".to_owned());
                }
                if !b.scenarios.is_empty() {
                    names.push("Scenarios".to_owned());
                }
                names
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn extract_attr_values(xml: &str, tag_prefix: &str, attr_prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(idx) = rest.find(tag_prefix) {
        rest = &rest[idx + tag_prefix.len()..];
        let tag_end = rest.find('>').unwrap_or(rest.len());
        let tag_body = &rest[..tag_end];
        if let Some(a_idx) = tag_body.find(attr_prefix) {
            let val_rest = &tag_body[a_idx + attr_prefix.len()..];
            if let Some(end_q) = val_rest.find('"') {
                out.push(val_rest[..end_q].to_owned());
            }
        }
    }
    out
}

fn extract_argb_colors(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    for attr in ["rgb=\"", "color=\"", "fill=\"", "stroke=\""] {
        let mut rest = xml;
        while let Some(idx) = rest.find(attr) {
            rest = &rest[idx + attr.len()..];
            let Some(end_q) = rest.find('"') else {
                break;
            };
            let raw = &rest[..end_q];
            if raw.len() == 8 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
                out.push(format!("#{}", raw[2..].to_ascii_uppercase()));
            } else if raw.starts_with('#') && raw.len() == 7 {
                out.push(raw.to_ascii_uppercase());
            }
        }
    }
    out
}

fn faults_to_finding(faults: Vec<Fault>) -> Finding {
    if faults.is_empty() {
        Finding::Pass
    } else {
        Finding::Faults(faults)
    }
}

struct StyleFont {
    bold: bool,
    size_pt: Option<f64>,
    color_hex: Option<String>,
    name: Option<String>,
}

struct StyleFill {
    solid_fg_hex: Option<String>,
}

struct StyleBorder {
    colors_hex: Vec<String>,
}

struct StyleXf {
    font_id: usize,
    fill_id: usize,
    border_id: usize,
}

#[derive(Default)]
struct StylesSheet {
    fonts: Vec<StyleFont>,
    fills: Vec<StyleFill>,
    borders: Vec<StyleBorder>,
    cell_xfs: Vec<StyleXf>,
}

fn parse_styles_sheet(xml: &str) -> StylesSheet {
    let mut out = StylesSheet::default();
    if let Some(sec) = section_slice(xml, "<fonts", "</fonts>") {
        for block in element_blocks(sec, "font") {
            let bold = block.contains("<b/>") || block.contains("<b>");
            let size_pt = extract_attr_values(block, "<sz ", "val=\"")
                .into_iter()
                .next()
                .and_then(|s| s.parse::<f64>().ok());
            let color_hex = extract_argb_colors(block).into_iter().next();
            let name = extract_attr_values(block, "<name ", "val=\"")
                .into_iter()
                .next()
                .map(|s| unescape_xml(&s));
            out.fonts.push(StyleFont {
                bold,
                size_pt,
                color_hex,
                name,
            });
        }
    }
    if let Some(sec) = section_slice(xml, "<fills", "</fills>") {
        for block in element_blocks(sec, "fill") {
            let solid = block.contains("patternType=\"solid\"");
            let solid_fg_hex = if solid {
                extract_argb_colors(block).into_iter().next()
            } else {
                None
            };
            out.fills.push(StyleFill { solid_fg_hex });
        }
    }
    if let Some(sec) = section_slice(xml, "<borders", "</borders>") {
        for block in element_blocks(sec, "border") {
            out.borders.push(StyleBorder {
                colors_hex: extract_argb_colors(block),
            });
        }
    }
    if let Some(sec) = section_slice(xml, "<cellXfs", "</cellXfs>") {
        let mut rest = sec;
        while let Some(idx) = rest.find("<xf ") {
            rest = &rest[idx..];
            let end = rest.find('>').unwrap_or(rest.len());
            let tag = &rest[..end];
            let font_id = extract_attr_single(tag, "fontId=\"")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let fill_id = extract_attr_single(tag, "fillId=\"")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let border_id = extract_attr_single(tag, "borderId=\"")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            out.cell_xfs.push(StyleXf {
                font_id,
                fill_id,
                border_id,
            });
            rest = &rest[end..];
        }
    }
    out
}

fn section_slice<'a>(xml: &'a str, open_prefix: &str, close_tag: &str) -> Option<&'a str> {
    let start = xml.find(open_prefix)?;
    let rest = &xml[start..];
    let end = rest.find(close_tag)?;
    Some(&rest[..end + close_tag.len()])
}

fn element_blocks<'a>(sec: &'a str, tag: &str) -> Vec<&'a str> {
    let mut blocks = Vec::new();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut rest = sec;
    while let Some(idx) = rest.find(&open) {
        let candidate = &rest[idx..];
        let next_ch = candidate.as_bytes().get(open.len()).copied();
        if !matches!(next_ch, Some(b'>' | b' ' | b'/')) {
            rest = &candidate[open.len()..];
            continue;
        }
        let gt = match candidate.find('>') {
            Some(g) => g,
            None => break,
        };
        if candidate[..gt].ends_with('/') {
            blocks.push(&candidate[..gt + 1]);
            rest = &candidate[gt + 1..];
        } else if let Some(end_idx) = candidate.find(&close) {
            let block_end = end_idx + close.len();
            blocks.push(&candidate[..block_end]);
            rest = &candidate[block_end..];
        } else {
            break;
        }
    }
    blocks
}

fn extract_attr_single<'a>(tag: &'a str, attr_prefix: &str) -> Option<&'a str> {
    let idx = tag.find(attr_prefix)?;
    let val = &tag[idx + attr_prefix.len()..];
    let end = val.find('"')?;
    Some(&val[..end])
}

fn scan_table_formula_errors(tbl: &MadeOutput, faults: &mut Vec<Fault>) {
    match tbl.media_type.as_str() {
        "application/json" => {
            if let Ok(doc) = serde_json::from_slice::<Value>(&tbl.bytes)
                && let Some(sheets) = doc.get("sheets").and_then(Value::as_array)
            {
                for s in sheets {
                    if let Some(cells) = s.get("cells").and_then(Value::as_array) {
                        for c in cells {
                            if c.get("value")
                                .and_then(|v| v.get("type"))
                                .and_then(Value::as_str)
                                == Some("error")
                            {
                                let err = c["value"]["value"].as_str().unwrap_or("#VALUE!");
                                faults.push(Fault::new(
                                    format!("table JSON cell evaluates to formula error {err}"),
                                    "fix cell references, denominators, or circular dependencies",
                                ));
                            }
                        }
                    }
                }
            }
        }
        _ => {
            let text = String::from_utf8_lossy(&tbl.bytes);
            for record in parse_csv_records(&text) {
                if record.len() == 1 && record[0].starts_with("# Sheet:") {
                    continue;
                }
                for field in record {
                    let trimmed = field.trim();
                    if EXCEL_ERRORS.contains(&trimmed) {
                        faults.push(Fault::new(
                            format!("table CSV contains formula evaluation error {trimmed}"),
                            "fix cell references, denominators, or circular dependencies",
                        ));
                    }
                }
            }
        }
    }
}

fn parse_csv_records(text: &str) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' => in_quotes = true,
                ',' => record.push(std::mem::take(&mut field)),
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    record.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut record));
                }
                '\n' => {
                    record.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut record));
                }
                _ => field.push(ch),
            }
        }
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    records
}

fn scan_worksheet_formula_errors(name: &str, xml: &str, faults: &mut Vec<Fault>) {
    for cell in element_blocks(xml, "c") {
        let open_end = cell.find('>').unwrap_or(cell.len());
        let open_tag = &cell[..open_end];
        let is_error_type = extract_attr_single(open_tag, "t=\"") == Some("e");
        let val_text = inner_tag_text(cell, "<v>", "</v>")
            .or_else(|| inner_tag_text(cell, "<t>", "</t>"))
            .map(unescape_xml);
        if let Some(txt) = val_text {
            let trimmed = txt.trim();
            if EXCEL_ERRORS.contains(&trimmed) {
                faults.push(Fault::new(
                    format!("{name} contains formula error cell {trimmed}"),
                    "fix formula expression or referenced cell",
                ));
            } else if is_error_type {
                faults.push(Fault::new(
                    format!("{name} contains t=\"e\" error cell {trimmed:?}"),
                    "fix formula expression or referenced cell",
                ));
            }
        } else if is_error_type {
            faults.push(Fault::new(
                format!("{name} contains t=\"e\" error cell"),
                "fix formula expression or referenced cell",
            ));
        }
    }
}

fn inner_tag_text<'a>(block: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = block.find(open)? + open.len();
    let end = block[start..].find(close)? + start;
    Some(&block[start..end])
}

fn unescape_xml(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';')
            && semi <= 10
        {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}
