//! `cgsx-xlsxwriter`: deterministic OOXML `.xlsx` writer adapter for `cgsx`.
//!
//! Speaks `facts` and `build --plan <plan.json> --out <dir>` using `rust_xlsxwriter`.
//! Never calls a model, never falls back to built-in default fonts, and normalizes ZIP
//! timestamps so identical plans yield byte-for-byte identical workbooks.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read as _, Write as _};
use std::path::{Path, PathBuf};

use cgs::tools::ToolFacts;
use cgs::{Refusal, Result};
use cgs_colour::Rgba;
use cgs_tone::WordSwap;
use cgsx::brief::{ColumnSpec, ColumnType, MarkRole, TableFormat};
use cgsx::eval::CellValue;
use cgsx::plan::{
    AttachedChart, PlannedCell, PlannedNamedRange, PlannedSheet, ToolMark, WorkbookPlan,
    XLSX_MEDIA_TYPE,
};
use cgsx::style::{BrandParams, GraphicParams, LookParams};
use rust_xlsxwriter::{
    Color, DocProperties, ExcelDateTime, Format, FormatAlign, FormatBorder, Formula, Image, Note,
    Workbook, Worksheet,
};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

const TOOL_NAME: &str = "xlsxwriter";
const TOOL_AUTHOR: &str = "cgsx-xlsxwriter";
const TOOL_VERSION: &str = "0.106.0";
const MAX_ASSET_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_ROW_PX: u32 = 20;
const EXCEL_MAX_ROW: u32 = 1_048_576;
const EXCEL_MAX_COL: u32 = 16_384;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildResult {
    workbook_path: String,
    workbook_media_type: String,
    marks: Vec<ToolMark>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DesignLayout {
    ground: Option<String>,
    title_pt: f64,
    header_pt: f64,
    body_pt: f64,
    orientation: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanTone {
    #[serde(default)]
    entry: Option<String>,
    #[serde(default)]
    character: Vec<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    never: Vec<String>,
    #[serde(default)]
    language_tag: Option<String>,
    #[serde(default)]
    prefer_words: Vec<WordSwap>,
    #[serde(default)]
    heading_case: Option<String>,
    #[serde(default)]
    exclamation_marks: Option<String>,
    #[serde(default)]
    emoji: Option<String>,
    #[serde(default)]
    words: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanDesign {
    description: String,
    brand: BrandParams,
    look: LookParams,
    graphic: GraphicParams,
    #[serde(default)]
    tone: Option<PlanTone>,
    #[serde(default)]
    entry_words: Vec<String>,
    layout: DesignLayout,
}

fn main() {
    if let Err(refusal) = run() {
        let _ = serde_json::to_writer(std::io::stderr(), &refusal);
        let _ = std::io::stderr().write_all(b"\n");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("facts") => {
            if args.len() != 1 {
                return Err(Refusal::invalid("usage: cgsx-xlsxwriter facts"));
            }
            let mut extra = serde_json::Map::new();
            extra.insert("format".to_owned(), serde_json::json!("ooxml-xlsx"));
            extra.insert("recalculates".to_owned(), serde_json::json!(false));
            let facts = ToolFacts {
                name: TOOL_NAME.to_owned(),
                version: TOOL_VERSION.to_owned(),
                extra,
            };
            let json = serde_json::to_string(&facts)
                .map_err(|e| Refusal::unavailable(format!("cannot serialize facts: {e}")))?;
            println!("{json}");
            Ok(())
        }
        Some("build") => {
            let (plan_path, out_dir) = parse_build_args(&args[1..])?;
            build_command(&plan_path, &out_dir)
        }
        _ => Err(Refusal::invalid(
            "usage: cgsx-xlsxwriter <facts | build --plan <plan.json> --out <dir>>",
        )),
    }
}

fn parse_build_args(args: &[String]) -> Result<(PathBuf, PathBuf)> {
    let mut plan = None;
    let mut out = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--plan" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| Refusal::invalid("--plan requires a path"))?;
                plan = Some(PathBuf::from(val));
                i += 2;
            }
            "--out" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| Refusal::invalid("--out requires a directory path"))?;
                out = Some(PathBuf::from(val));
                i += 2;
            }
            other => {
                return Err(Refusal::invalid(format!(
                    "unknown argument {other:?}; expected --plan and --out"
                )));
            }
        }
    }
    match (plan, out) {
        (Some(p), Some(o)) => Ok((p, o)),
        _ => Err(Refusal::invalid(
            "build requires both --plan <plan.json> and --out <dir>",
        )),
    }
}

fn build_command(plan_path: &Path, out_dir: &Path) -> Result<()> {
    let plan_bytes = std::fs::read(plan_path)
        .map_err(|e| Refusal::invalid(format!("cannot read plan {}: {e}", plan_path.display())))?;
    let plan: WorkbookPlan = serde_json::from_slice(&plan_bytes)
        .map_err(|e| Refusal::invalid(format!("invalid workbook plan JSON: {e}")))?;

    validate_plan(&plan)?;
    let design: PlanDesign = serde_json::from_value(plan.design.clone())
        .map_err(|e| Refusal::invalid(format!("invalid plan.design block: {e}")))?;
    let palette = StylePalette::resolve(&design)?;

    let plan_dir = plan_path.parent().unwrap_or_else(|| Path::new("."));
    let raw_xlsx = build_workbook(&plan, &design, &palette, plan_dir)?;
    let deterministic_xlsx = normalize_zip_timestamps(&raw_xlsx)?;

    std::fs::create_dir_all(out_dir)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", out_dir.display())))?;
    let wb_rel = "workbook.xlsx";
    let wb_path = out_dir.join(wb_rel);
    std::fs::write(&wb_path, &deterministic_xlsx)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", wb_path.display())))?;

    let mut marks = Vec::new();
    for s in &plan.sheets {
        marks.push(ToolMark {
            id: s.id.clone(),
            role: MarkRole::Sheet,
            sheet: s.name.clone(),
            range: s.data_range.clone(),
            length: Some(s.cells.len() as u64),
            words: s.purpose.clone(),
        });
        marks.push(ToolMark {
            id: s.id.clone(),
            role: MarkRole::CellRange,
            sheet: s.name.clone(),
            range: s.data_range.clone(),
            length: None,
            words: None,
        });
        if let Some(tr) = &s.total_range {
            marks.push(ToolMark {
                id: format!("total:{}", s.id),
                role: MarkRole::CellRange,
                sheet: s.name.clone(),
                range: tr.clone(),
                length: None,
                words: None,
            });
        }
    }

    let result = BuildResult {
        workbook_path: wb_rel.to_owned(),
        workbook_media_type: XLSX_MEDIA_TYPE.to_owned(),
        marks,
    };
    let result_bytes = serde_json::to_vec_pretty(&result)
        .map_err(|e| Refusal::unavailable(format!("cannot serialize result JSON: {e}")))?;
    let result_path = out_dir.join("result.json");
    std::fs::write(&result_path, result_bytes)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", result_path.display())))?;
    Ok(())
}

fn validate_plan(plan: &WorkbookPlan) -> Result<()> {
    if plan.contract != 1 {
        return Err(Refusal::invalid(format!(
            "unsupported workbook plan contract {}; expected 1",
            plan.contract
        )));
    }
    if plan.kind != "table.sheet" && plan.kind != "table.model" {
        return Err(Refusal::invalid(format!(
            "cgsx-xlsxwriter builds table.sheet and table.model, got {:?}",
            plan.kind
        )));
    }
    if plan.sheets.is_empty() {
        return Err(Refusal::invalid("workbook plan defines zero sheets"));
    }
    for (ii, inp) in plan.inputs.iter().enumerate() {
        if inp.role.trim().is_empty()
            || inp.media_type.trim().is_empty()
            || inp.path.trim().is_empty()
            || inp.digest.trim().is_empty()
        {
            return Err(Refusal::invalid(format!(
                "plan.inputs[{ii}] must declare non-empty role, mediaType, path, and digest"
            )));
        }
    }
    for mc in &plan.model_checks {
        if mc.id.trim().is_empty() || mc.label.trim().is_empty() || mc.formula.trim().is_empty() {
            return Err(Refusal::invalid(format!(
                "plan.modelChecks entries must have non-empty id, label, and formula (got {:?})",
                mc.id
            )));
        }
    }
    if !plan.model_checks.is_empty() && !plan.sheets.iter().any(|s| s.id == "checks") {
        return Err(Refusal::invalid(
            "plan.modelChecks is non-empty but plan.sheets omits \"checks\" worksheet",
        ));
    }
    for ch in &plan.charts {
        if !plan
            .sheets
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case(&ch.sheet))
        {
            return Err(Refusal::invalid(format!(
                "chart {:?} targets unknown worksheet {:?}",
                ch.role, ch.sheet
            )));
        }
        if ch.anchor_range.trim().is_empty() {
            return Err(Refusal::invalid(format!(
                "chart {:?} has empty anchorRange",
                ch.role
            )));
        }
    }
    Ok(())
}

struct StylePalette {
    display_font: String,
    body_font: String,
    mono_font: String,
    is_substrate: bool,
    ground: Option<Color>,
    surface: Color,
    surface_alt: Color,
    ink: Color,
    ink_muted: Color,
    accent: Color,
    accent_ink: Color,
    border: Color,
    info: Color,
    success: Color,
    _warning: Color,
    danger: Color,
    palette_colors: Vec<Color>,
    border_style: FormatBorder,
    dash_border: FormatBorder,
}

impl StylePalette {
    fn resolve(design: &PlanDesign) -> Result<Self> {
        let display_font = require_real_font(&design.look.display_face, "look.displayFace")?;
        let body_font = require_real_font(&design.look.body_face, "look.bodyFace")?;
        let mono_font = require_real_font(&design.look.mono_face, "look.monoFace")?;

        if !design.graphic.padding_px.is_finite() || design.graphic.padding_px < 0.0 {
            return Err(Refusal::invalid(format!(
                "invalid graphic.paddingPx: expected finite value >= 0, got {}",
                design.graphic.padding_px
            )));
        }

        let is_substrate = design.look.polarity == "substrate"
            || design.graphic.canvas_ground == "transparent"
            || design.layout.ground.is_none();
        let ground = match design.layout.ground.as_deref() {
            Some(hex) if !is_substrate => Some(parse_xlsx_color(hex, "layout.ground")?),
            _ if !is_substrate => Some(parse_xlsx_color(&design.look.ground, "look.ground")?),
            _ => None,
        };

        let border_style = map_border(&design.look.border_style, design.look.border_width_px);
        let dash_border = map_border(&design.graphic.dash_style, design.graphic.stroke_width_px);

        let mut palette_colors = Vec::with_capacity(design.look.palette.len());
        for (i, hex) in design.look.palette.iter().enumerate() {
            palette_colors.push(parse_xlsx_color(hex, &format!("look.palette[{i}]"))?);
        }

        Ok(Self {
            display_font,
            body_font,
            mono_font,
            is_substrate,
            ground,
            surface: parse_xlsx_color(&design.look.surface, "look.surface")?,
            surface_alt: parse_xlsx_color(&design.look.surface_alt, "look.surfaceAlt")?,
            ink: parse_xlsx_color(&design.look.ink, "look.ink")?,
            ink_muted: parse_xlsx_color(&design.look.ink_muted, "look.inkMuted")?,
            accent: parse_xlsx_color(&design.look.accent, "look.accent")?,
            accent_ink: parse_xlsx_color(&design.look.accent_ink, "look.accentInk")?,
            border: parse_xlsx_color(&design.look.border, "look.border")?,
            info: parse_xlsx_color(&design.look.info, "look.info")?,
            success: parse_xlsx_color(&design.look.success, "look.success")?,
            _warning: parse_xlsx_color(&design.look.warning, "look.warning")?,
            danger: parse_xlsx_color(&design.look.danger, "look.danger")?,
            palette_colors,
            border_style,
            dash_border,
        })
    }
}

fn require_real_font(stack: &[String], role: &str) -> Result<String> {
    let generic = [
        "sans-serif",
        "serif",
        "monospace",
        "cursive",
        "fantasy",
        "system-ui",
        "ui-sans-serif",
        "ui-serif",
        "ui-monospace",
    ];
    for entry in stack {
        let trimmed = entry.trim();
        if !trimmed.is_empty() && !generic.contains(&trimmed.to_ascii_lowercase().as_str()) {
            return Ok(trimmed.to_owned());
        }
    }
    Err(Refusal::invalid(format!(
        "missing real font family in {role} ({stack:?}); cgsx-xlsxwriter never substitutes a silent fallback font"
    )))
}

fn parse_xlsx_color(hex: &str, field: &str) -> Result<Color> {
    let rgba = Rgba::parse(hex)
        .map_err(|e| Refusal::invalid(format!("invalid colour in {field} ({hex:?}): {}", e.0)))?;
    let rgb = (u32::from(rgba.r) << 16) | (u32::from(rgba.g) << 8) | u32::from(rgba.b);
    Ok(Color::RGB(rgb))
}

fn map_border(style: &str, width_px: f64) -> FormatBorder {
    if width_px <= 0.0 {
        return FormatBorder::None;
    }
    match style {
        "dashed" => FormatBorder::Dashed,
        "dotted" => FormatBorder::Dotted,
        "dash-dot" => FormatBorder::DashDot,
        _ if width_px >= 2.0 => FormatBorder::Medium,
        _ if width_px < 0.75 => FormatBorder::Hair,
        _ => FormatBorder::Thin,
    }
}

fn default_col_width_px(space_base_px: f64, canvas_width_px: u32) -> u32 {
    if canvas_width_px >= 1400 || space_base_px >= 12.0 {
        104
    } else if canvas_width_px >= 1100 || space_base_px >= 10.0 {
        96
    } else if space_base_px >= 8.0 {
        80
    } else if space_base_px >= 6.0 {
        72
    } else {
        64
    }
}

fn apply_ground(fmt: Format, bg: Option<Color>) -> Format {
    match bg {
        Some(c) => fmt.set_background_color(c),
        None => fmt,
    }
}

fn build_workbook(
    plan: &WorkbookPlan,
    design: &PlanDesign,
    pal: &StylePalette,
    plan_dir: &Path,
) -> Result<Vec<u8>> {
    let mut workbook = Workbook::new();
    let created = ExcelDateTime::from_ymd(2026, 1, 1)
        .and_then(|d| d.and_hms(0, 0, 0))
        .map_err(|e| Refusal::unavailable(format!("fixed timestamp error: {e}")))?;

    let mut author_parts = Vec::new();
    if let Some(dn) = &design.brand.display_name {
        author_parts.push(dn.clone());
    }
    if let Some(sn) = &design.brand.short_name {
        author_parts.push(sn.clone());
    }
    let author = if author_parts.is_empty() {
        TOOL_AUTHOR.to_owned()
    } else {
        author_parts.join(" / ")
    };

    let mut keyword_parts = vec![
        plan.kind.clone(),
        design.description.clone(),
        match plan.table_format {
            TableFormat::Csv => "table:csv".to_owned(),
            TableFormat::Json => "table:json".to_owned(),
        },
    ];
    if let Some(c) = &plan.currency {
        keyword_parts.push(format!("currency:{c}"));
    }
    if plan.rough {
        keyword_parts.push("rough".to_owned());
    }
    if let Some(dn) = &design.brand.display_name {
        keyword_parts.push(dn.clone());
    }
    if let Some(sl) = &design.brand.slogan {
        keyword_parts.push(sl.clone());
    }
    if let Some(sn) = &design.brand.short_name {
        keyword_parts.push(sn.clone());
    }
    if let Some(sig) = &design.brand.signature {
        keyword_parts.push(sig.clone());
    }
    if let Some(tone) = &design.tone {
        if let Some(lang) = &tone.language_tag {
            keyword_parts.push(format!("lang:{lang}"));
        }
        if let Some(sig) = &tone.signature {
            keyword_parts.push(sig.clone());
        }
        if let Some(hc) = &tone.heading_case
            && !hc.is_empty()
        {
            keyword_parts.push(format!("case:{hc}"));
        }
        for w in &tone.words {
            keyword_parts.push(w.clone());
        }
        let _ = (
            &tone.entry,
            &tone.character,
            &tone.never,
            &tone.prefer_words,
            &tone.exclamation_marks,
            &tone.emoji,
        );
    }
    for w in &plan.words {
        keyword_parts.push(w.clone());
    }
    for w in &design.entry_words {
        keyword_parts.push(w.clone());
    }
    for inp in &plan.inputs {
        keyword_parts.push(format!(
            "input:{}:{}:{}:{}",
            inp.role, inp.media_type, inp.path, inp.digest
        ));
    }
    for mc in &plan.model_checks {
        keyword_parts.push(format!("check:{}:{}", mc.id, mc.passed));
    }
    for s in &plan.sheets {
        for nr in &s.named_ranges {
            if let Some(w) = &nr.words {
                keyword_parts.push(format!("range:{}:{w}", nr.name));
            }
        }
    }
    for ch in &plan.charts {
        keyword_parts.push(format!(
            "chart:{}:{}!{}",
            ch.role, ch.sheet, ch.anchor_range
        ));
    }

    let mut props = DocProperties::new()
        .set_creation_datetime(&created)
        .set_title(&plan.title)
        .set_subject(&plan.summary)
        .set_comment(&plan.summary)
        .set_author(&author)
        .set_category(&plan.kind)
        .set_keywords(keyword_parts.join(" | "));
    if let Some(dn) = &design.brand.display_name {
        props = props.set_company(dn);
    }
    workbook.set_properties(&props);

    let mut default_fmt = Format::new()
        .set_font_name(&pal.body_font)
        .set_font_size(design.layout.body_pt)
        .set_font_color(pal.ink)
        .set_align(FormatAlign::VerticalCenter);
    if design.look.weight_body >= 600.0 {
        default_fmt = default_fmt.set_bold();
    }
    default_fmt = apply_ground(default_fmt, pal.ground);

    let default_row_px = (((design.layout.body_pt * design.look.line_height) * (96.0 / 72.0))
        .round() as u32)
        .max(DEFAULT_ROW_PX);
    let default_col_px =
        default_col_width_px(design.look.space_base_px, design.graphic.canvas_width_px);
    workbook
        .set_default_format(&default_fmt, default_row_px, default_col_px)
        .map_err(|e| Refusal::unavailable(format!("cannot apply default workbook format: {e}")))?;

    let header_bg = match design.graphic.colour_strategy.as_str() {
        "monochrome" | "achromatic" => pal.ground.unwrap_or(pal.surface),
        "two-tone" => pal.surface,
        _ => pal.accent,
    };
    let header_fg = match design.graphic.colour_strategy.as_str() {
        "monochrome" | "achromatic" | "two-tone" => pal.ink,
        _ => pal.accent_ink,
    };

    let mut header_base = Format::new()
        .set_font_name(&pal.display_font)
        .set_font_size(design.layout.header_pt)
        .set_font_color(header_fg)
        .set_align(FormatAlign::VerticalCenter)
        .set_text_wrap();
    if !matches!(
        design.graphic.colour_strategy.as_str(),
        "monochrome" | "achromatic"
    ) || !pal.is_substrate
    {
        header_base = header_base.set_background_color(header_bg);
    }
    if design.look.weight_display >= 600.0 {
        header_base = header_base.set_bold();
    }
    if matches!(
        design.graphic.colour_strategy.as_str(),
        "monochrome" | "achromatic" | "two-tone"
    ) {
        header_base = header_base
            .set_border_bottom(pal.border_style)
            .set_border_bottom_color(pal.border);
    }

    let alt_bg = if design.graphic.fill_opacity >= 50.0 {
        Some(pal.surface_alt)
    } else {
        None
    };

    let mut defined_names: Vec<(String, String)> = Vec::new();
    let mut seen_names = BTreeSet::new();
    for s in &plan.sheets {
        for nr in &s.named_ranges {
            if nr.name.trim().is_empty() || nr.range.trim().is_empty() {
                return Err(Refusal::invalid(format!(
                    "sheet {:?} has blank named range entry",
                    s.name
                )));
            }
            let key = nr.name.to_ascii_lowercase();
            if !seen_names.insert(key) {
                return Err(Refusal::invalid(format!(
                    "duplicate defined name {:?} in workbook plan",
                    nr.name
                )));
            }
            defined_names.push((nr.name.clone(), normalize_defined_range(&s.name, nr)));
        }
    }

    let mut data_sheet_idx = 0usize;
    for sheet_plan in &plan.sheets {
        let worksheet = workbook.add_worksheet();
        worksheet.set_name(&sheet_plan.name).map_err(|e| {
            Refusal::invalid(format!("invalid sheet name {:?}: {e}", sheet_plan.name))
        })?;

        apply_sheet_chrome(
            worksheet,
            &mut data_sheet_idx,
            sheet_plan,
            plan,
            design,
            pal,
        )?;

        let col_widths = compute_column_widths(sheet_plan, design)?;
        for (ci, width) in col_widths.iter().enumerate() {
            let col16 = u16::try_from(ci).map_err(|_| {
                Refusal::invalid(format!("column index {ci} exceeds Excel column limit"))
            })?;
            worksheet
                .set_column_width(col16, *width)
                .map_err(|e| Refusal::unavailable(format!("column width error: {e}")))?;
        }

        let mut by_pos: BTreeMap<(u32, u32), &PlannedCell> = BTreeMap::new();
        let mut max_row = 1u32;
        for cell in &sheet_plan.cells {
            if cell.row == 0
                || cell.row > EXCEL_MAX_ROW
                || cell.col == 0
                || cell.col > EXCEL_MAX_COL
            {
                return Err(Refusal::invalid(format!(
                    "cell {:?} on {:?} has out-of-range Excel coordinates ({}, {})",
                    cell.a1, sheet_plan.name, cell.row, cell.col
                )));
            }
            max_row = max_row.max(cell.row);
            if by_pos.insert((cell.row, cell.col), cell).is_some() {
                return Err(Refusal::invalid(format!(
                    "duplicate cell coordinates ({}, {}) on sheet {:?}",
                    cell.row, cell.col, sheet_plan.name
                )));
            }
        }

        let mut max_col = sheet_plan.columns.len().max(1) as u32;
        for &(_, c) in by_pos.keys() {
            max_col = max_col.max(c);
        }

        let header_row_h = (design.layout.header_pt * design.look.line_height_display
            + design.look.space_base_px * 0.6)
            .max(20.0);
        let base_row_h = (design.layout.body_pt * design.look.line_height
            + design.look.space_base_px * 0.3)
            .max(16.0);

        for r in 1..=max_row {
            let mut line_count = 1usize;
            for c in 1..=max_col {
                if let Some(cell) = by_pos.get(&(r, c)) {
                    let col_spec = sheet_plan.columns.get((c - 1) as usize);
                    let w = col_widths.get((c - 1) as usize).copied().unwrap_or(14.0);
                    let txt = cell_measure_text(cell);
                    let explicit_lines = txt.lines().count().max(1);
                    let wrapped =
                        ((txt.chars().count() as f64) / (w - 2.0).max(8.0)).ceil() as usize;
                    let fmt = build_cell_format(
                        sheet_plan,
                        col_spec,
                        cell,
                        r,
                        plan,
                        design,
                        pal,
                        &header_base,
                        alt_bg,
                    );
                    let col0 = u16::try_from(c - 1).map_err(|_| {
                        Refusal::invalid(format!(
                            "cell {:?} column {} exceeds Excel column limit",
                            cell.a1, cell.col
                        ))
                    })?;
                    write_planned_cell(worksheet, r - 1, col0, cell, col_spec, &fmt)?;
                    line_count = line_count.max(explicit_lines).max(wrapped.max(1));
                }
            }
            let target_h = if r == 1 {
                header_row_h * (line_count as f64)
            } else {
                base_row_h * (line_count as f64)
            };
            worksheet
                .set_row_height(r - 1, target_h)
                .map_err(|e| Refusal::unavailable(format!("row height error: {e}")))?;
        }

        // Embed attached charts safely from plan_dir below table data without overlapping cells.
        let gap_rows = ((design.graphic.element_gap_px / 16.0).round() as u32).max(1);
        let mut next_chart_row = max_row + gap_rows;
        for ch in plan
            .charts
            .iter()
            .filter(|c| c.sheet.eq_ignore_ascii_case(&sheet_plan.name))
        {
            let inserted_rows =
                insert_chart_image(worksheet, ch, plan_dir, next_chart_row, default_row_px)?;
            next_chart_row += inserted_rows + gap_rows;
        }
    }

    for (name, formula) in &defined_names {
        workbook.define_name(name, formula).map_err(|e| {
            Refusal::invalid(format!("invalid defined name {name:?} ({formula}): {e}"))
        })?;
    }

    workbook
        .save_to_buffer()
        .map_err(|e| Refusal::unavailable(format!("xlsx serialization failed: {e}")))
}

fn apply_sheet_chrome(
    worksheet: &mut Worksheet,
    data_sheet_idx: &mut usize,
    sheet_plan: &PlannedSheet,
    plan: &WorkbookPlan,
    design: &PlanDesign,
    pal: &StylePalette,
) -> Result<()> {
    if sheet_plan.freeze_row >= EXCEL_MAX_ROW || sheet_plan.freeze_col >= EXCEL_MAX_COL {
        return Err(Refusal::invalid(format!(
            "sheet {:?} freeze panes ({}, {}) exceed Excel worksheet limits",
            sheet_plan.name, sheet_plan.freeze_row, sheet_plan.freeze_col
        )));
    }
    if sheet_plan.freeze_row > 0 || sheet_plan.freeze_col > 0 {
        let f_col = u16::try_from(sheet_plan.freeze_col)
            .map_err(|_| Refusal::invalid("freezeCol exceeds Excel column limit"))?;
        worksheet
            .set_freeze_panes(sheet_plan.freeze_row, f_col)
            .map_err(|e| {
                Refusal::invalid(format!(
                    "cannot set freeze panes on {:?}: {e}",
                    sheet_plan.name
                ))
            })?;
    }

    let strat = design.graphic.colour_strategy.as_str();
    if !matches!(strat, "monochrome" | "achromatic") {
        let tab_color = if strat == "two-tone" {
            pal.accent
        } else if sheet_plan.id == "checks" {
            pal.info
        } else if sheet_plan.id == "assumptions" {
            pal.accent
        } else if !pal.palette_colors.is_empty() {
            let c = pal.palette_colors[*data_sheet_idx % pal.palette_colors.len()];
            *data_sheet_idx += 1;
            c
        } else {
            pal.accent
        };
        worksheet.set_tab_color(tab_color);
    }

    if design.layout.orientation == "portrait" {
        worksheet.set_portrait();
    } else {
        worksheet.set_landscape();
    }

    let margin_in = design.graphic.padding_px / 96.0;
    worksheet.set_margins(margin_in, margin_in, margin_in, margin_in, 0.25, 0.25);

    match design.graphic.gridlines.as_str() {
        "none" => {
            worksheet.set_screen_gridlines(false);
            worksheet.set_print_gridlines(false);
        }
        "both" | "major-and-minor" => {
            worksheet.set_screen_gridlines(true);
            worksheet.set_print_gridlines(true);
        }
        _ => {
            worksheet.set_screen_gridlines(true);
            worksheet.set_print_gridlines(false);
        }
    }

    let title_pt_int = design.layout.title_pt.round().clamp(6.0, 72.0) as u32;
    let title_font = pal.display_font.replace('"', "");
    let title_text = if plan.rough {
        format!("{} [ROUGH]", plan.title)
    } else {
        plan.title.clone()
    };
    let title_header = match design.graphic.title_align.as_str() {
        "none" => String::new(),
        "centre" => format!(
            "&C&\"{title_font},Bold\"&{title_pt_int}{}",
            escape_header_footer(&title_text)
        ),
        "right" => format!(
            "&R&\"{title_font},Bold\"&{title_pt_int}{}",
            escape_header_footer(&title_text)
        ),
        _ => format!(
            "&L&\"{title_font},Bold\"&{title_pt_int}{}",
            escape_header_footer(&title_text)
        ),
    };
    if !title_header.is_empty() {
        worksheet.set_header(&title_header);
    }

    let brand_left = match (&design.brand.display_name, &design.brand.slogan) {
        (Some(dn), Some(sl)) => format!("{dn} — {sl}"),
        (Some(dn), None) => dn.clone(),
        (None, Some(sl)) => sl.clone(),
        (None, None) => String::new(),
    };
    let short_or_sheet = match (&design.brand.short_name, &sheet_plan.purpose) {
        (Some(sn), Some(p)) => format!("{sn} | {p}"),
        (Some(sn), None) => sn.clone(),
        (None, Some(p)) => p.clone(),
        (None, None) => sheet_plan.name.clone(),
    };
    let footer = match design.graphic.source_line.as_str() {
        "omitted" => String::new(),
        "footer-left" => {
            if brand_left.is_empty() {
                format!("&L{}", escape_header_footer(&short_or_sheet))
            } else {
                format!(
                    "&L{} — {}",
                    escape_header_footer(&brand_left),
                    escape_header_footer(&short_or_sheet)
                )
            }
        }
        _ => {
            if brand_left.is_empty() {
                format!("&L{}&RPage &P of &N", escape_header_footer(&short_or_sheet))
            } else {
                format!(
                    "&L{}&R{}",
                    escape_header_footer(&brand_left),
                    escape_header_footer(&short_or_sheet)
                )
            }
        }
    };
    if !footer.is_empty() {
        worksheet.set_footer(&footer);
    }
    Ok(())
}

fn escape_header_footer(s: &str) -> String {
    s.replace('&', "&&")
}

fn compute_column_widths(sheet_plan: &PlannedSheet, design: &PlanDesign) -> Result<Vec<f64>> {
    let col_count = sheet_plan.columns.len().max(1);
    let pad = (design.look.space_base_px / 8.0) * 2.0 + 5.0;
    let font_scale = (design.layout.body_pt / 10.0).max(1.0);
    let mut widths = vec![10.0f64; col_count];

    for (ci, col) in sheet_plan.columns.iter().enumerate() {
        if let Some(spec_w) = col.width {
            if !spec_w.is_finite() || spec_w <= 0.0 {
                return Err(Refusal::invalid(format!(
                    "column {:?} on {:?} has invalid width {spec_w:?}",
                    col.id, sheet_plan.name
                )));
            }
            widths[ci] = spec_w;
            continue;
        }
        let mut max_chars = col.header.chars().count() as f64 * 1.12;
        for cell in sheet_plan.cells.iter().filter(|c| c.col == ci as u32 + 1) {
            let txt = cell_measure_text(cell);
            let longest_line = txt.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
            max_chars = max_chars.max(longest_line);
        }
        widths[ci] = (max_chars * font_scale + pad).clamp(10.0, 56.0);
    }
    Ok(widths)
}

fn cell_measure_text(cell: &PlannedCell) -> &str {
    if !cell.display.is_empty() {
        &cell.display
    } else if let CellValue::Text(s) = &cell.value {
        s
    } else {
        ""
    }
}

#[allow(clippy::too_many_arguments)]
fn build_cell_format(
    sheet_plan: &PlannedSheet,
    col_spec: Option<&ColumnSpec>,
    cell: &PlannedCell,
    row: u32,
    plan: &WorkbookPlan,
    design: &PlanDesign,
    pal: &StylePalette,
    header_base: &Format,
    alt_bg: Option<Color>,
) -> Format {
    if cell.is_header {
        return header_base.clone();
    }

    let is_checks_formula = sheet_plan.id == "checks" && cell.col == 3;
    let is_checks_status = sheet_plan.id == "checks" && cell.col == 5;
    let is_mono_id = sheet_plan.id == "assumptions" && matches!(cell.col, 1 | 4);
    let is_note_or_unit = (sheet_plan.id == "assumptions" && cell.col == 5) || cell.note.is_some();

    let mut fmt = Format::new().set_align(FormatAlign::VerticalCenter);

    if cell.is_total {
        fmt = fmt
            .set_font_name(&pal.display_font)
            .set_font_size(design.layout.body_pt)
            .set_font_color(pal.ink);
        if design.look.weight_display >= 600.0 {
            fmt = fmt.set_bold();
        }
        if !pal.is_substrate {
            fmt = fmt.set_background_color(pal.surface);
        }
        fmt = fmt
            .set_border_top(pal.border_style)
            .set_border_top_color(pal.border)
            .set_border_bottom(FormatBorder::Double)
            .set_border_bottom_color(pal.border);
    } else {
        let font_name = if is_checks_formula || is_mono_id {
            &pal.mono_font
        } else {
            &pal.body_font
        };
        let font_color = if is_checks_status {
            match &cell.value {
                CellValue::Text(s) if s == "PASS" => pal.success,
                CellValue::Text(s) if s == "FAIL" => pal.danger,
                _ => pal.ink,
            }
        } else if is_checks_formula || is_note_or_unit {
            pal.ink_muted
        } else {
            pal.ink
        };

        fmt = fmt
            .set_font_name(font_name)
            .set_font_size(design.layout.body_pt)
            .set_font_color(font_color);
        if design.look.weight_body >= 600.0 || is_checks_status {
            fmt = fmt.set_bold();
        }

        let is_even_data = row >= 2 && (row - 2) % 2 == 1;
        let bg = if !pal.is_substrate && is_even_data {
            alt_bg.or(pal.ground)
        } else {
            pal.ground
        };
        fmt = apply_ground(fmt, bg);

        if matches!(
            design.graphic.gridlines.as_str(),
            "value-axis" | "category-axis" | "both" | "major-and-minor"
        ) {
            fmt = fmt
                .set_border_bottom(pal.dash_border)
                .set_border_bottom_color(pal.border);
        }
    }

    if let Some(num_fmt) = resolve_num_format(
        cell,
        col_spec,
        plan.currency.as_deref(),
        &design.graphic.number_format,
    ) {
        fmt = fmt.set_num_format(num_fmt);
    }

    let is_numeric = matches!(
        col_spec.map(|c| c.kind),
        Some(ColumnType::Number | ColumnType::Currency | ColumnType::Percent | ColumnType::Integer)
    ) || matches!(cell.value, CellValue::Number(_));
    if is_numeric {
        fmt = fmt.set_align(FormatAlign::Right);
    } else if is_checks_status
        || matches!(
            col_spec.map(|c| c.kind),
            Some(ColumnType::Boolean | ColumnType::Date)
        )
    {
        fmt = fmt.set_align(FormatAlign::Center);
    } else {
        fmt = fmt.set_text_wrap();
    }

    fmt
}

fn resolve_num_format(
    cell: &PlannedCell,
    col_spec: Option<&ColumnSpec>,
    currency: Option<&str>,
    number_format: &str,
) -> Option<String> {
    if let Some(explicit) = cell
        .format
        .as_deref()
        .or_else(|| col_spec.and_then(|c| c.format.as_deref()))
    {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() && !matches!(trimmed, "auto" | "general") {
            return Some(match trimmed {
                "currency" => currency_num_format(currency),
                "percent" => "0.0%".to_owned(),
                "integer" => "#,##0".to_owned(),
                other => other.to_owned(),
            });
        }
    }

    let kind = col_spec.map(|c| c.kind);
    if number_format == "scientific"
        && matches!(
            kind,
            Some(ColumnType::Number | ColumnType::Currency | ColumnType::Integer) | None
        )
        && matches!(cell.value, CellValue::Number(_))
    {
        return Some("0.00E+00".to_owned());
    }

    match kind {
        Some(ColumnType::Currency) => Some(currency_num_format(currency)),
        Some(ColumnType::Percent) => Some("0.0%".to_owned()),
        Some(ColumnType::Integer) => Some(if number_format == "plain" {
            "0".to_owned()
        } else {
            "#,##0".to_owned()
        }),
        Some(ColumnType::Number) => {
            if matches!(cell.value, CellValue::Number(_)) {
                Some(if number_format == "plain" {
                    "0.####".to_owned()
                } else {
                    "#,##0.00##".to_owned()
                })
            } else {
                None
            }
        }
        Some(ColumnType::Date) => Some("yyyy-mm-dd".to_owned()),
        _ => None,
    }
}

fn currency_num_format(currency: Option<&str>) -> String {
    match currency.map(str::trim) {
        Some("USD") => "$#,##0.00".to_owned(),
        Some("EUR") => "€#,##0.00".to_owned(),
        Some("GBP") => "£#,##0.00".to_owned(),
        Some("JPY") => "¥#,##0".to_owned(),
        Some(code) if !code.is_empty() => {
            let escaped = code.replace('"', "");
            format!("\"{escaped}\" #,##0.00")
        }
        _ => "#,##0.00".to_owned(),
    }
}

fn write_planned_cell(
    worksheet: &mut Worksheet,
    row0: u32,
    col0: u16,
    cell: &PlannedCell,
    col_spec: Option<&ColumnSpec>,
    fmt: &Format,
) -> Result<()> {
    if let Some(expr) = &cell.formula {
        let mut f = Formula::new(expr);
        if let Some(res) = formula_cached_result(&cell.value) {
            f = f.set_result(res);
        }
        worksheet
            .write_formula_with_format(row0, col0, f, fmt)
            .map_err(|e| {
                Refusal::unavailable(format!("formula write error at {}: {e}", cell.a1))
            })?;
    } else {
        match &cell.value {
            CellValue::Empty => {
                worksheet
                    .write_blank(row0, col0, fmt)
                    .map_err(|e| Refusal::unavailable(format!("blank write error: {e}")))?;
            }
            CellValue::Bool(b) => {
                worksheet
                    .write_boolean_with_format(row0, col0, *b, fmt)
                    .map_err(|e| Refusal::unavailable(format!("bool write error: {e}")))?;
            }
            CellValue::Number(n) => {
                if !n.is_finite() {
                    return Err(Refusal::invalid(format!(
                        "non-finite numeric value at {}: {n}",
                        cell.a1
                    )));
                }
                worksheet
                    .write_number_with_format(row0, col0, *n, fmt)
                    .map_err(|e| Refusal::unavailable(format!("number write error: {e}")))?;
            }
            CellValue::Text(s) => {
                worksheet
                    .write_string_with_format(row0, col0, s, fmt)
                    .map_err(|e| Refusal::unavailable(format!("string write error: {e}")))?;
            }
            CellValue::Error(e) => {
                return Err(Refusal::invalid(format!(
                    "planned literal cell {} holds formula error {e:?}",
                    cell.a1
                )));
            }
        }
    }

    let note_body = match (
        cell.note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        cell.is_header
            .then(|| col_spec.and_then(|c| c.unit.as_deref()).map(str::trim))
            .flatten()
            .filter(|s| !s.is_empty()),
    ) {
        (Some(n), Some(u)) => Some(format!("{n} (Unit: {u})")),
        (Some(n), None) => Some(n.to_owned()),
        (None, Some(u)) => Some(format!("Unit: {u}")),
        (None, None) => None,
    };

    if let Some(text) = note_body {
        let mut note = Note::new(text);
        note = note.set_author("cgsx");
        worksheet
            .insert_note(row0, col0, &note)
            .map_err(|e| Refusal::unavailable(format!("note error at {}: {e}", cell.a1)))?;
    }

    Ok(())
}

fn formula_cached_result(val: &CellValue) -> Option<String> {
    match val {
        CellValue::Empty => None,
        CellValue::Bool(true) => Some("TRUE".to_owned()),
        CellValue::Bool(false) => Some("FALSE".to_owned()),
        CellValue::Number(n) if n.is_finite() => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                Some(format!("{n:.0}"))
            } else {
                Some(format!("{n}"))
            }
        }
        CellValue::Number(_) => None,
        CellValue::Text(s) => Some(s.clone()),
        CellValue::Error(e) => Some(e.clone()),
    }
}

fn normalize_defined_range(default_sheet: &str, nr: &PlannedNamedRange) -> String {
    let (sheet_part, rect_part) = match nr.range.split_once('!') {
        Some((s, r)) => (s.trim_matches('\'').replace("''", "'"), r),
        None => (default_sheet.to_owned(), nr.range.as_str()),
    };
    let quoted_sheet = quote_excel_sheet(&sheet_part);
    let abs_rect = if let Some((a, b)) = rect_part.split_once(':') {
        format!("{}:{}", absolutize_a1(a), absolutize_a1(b))
    } else {
        absolutize_a1(rect_part)
    };
    format!("={quoted_sheet}!{abs_rect}")
}

fn quote_excel_sheet(name: &str) -> String {
    format!("'{}'", name.replace('\'', "''"))
}

fn absolutize_a1(a1: &str) -> String {
    let clean = a1.trim().trim_start_matches('$');
    let split = clean
        .bytes()
        .position(|b| b.is_ascii_digit())
        .unwrap_or(clean.len());
    let (col, row) = clean.split_at(split);
    if col.is_empty() || row.is_empty() {
        a1.to_owned()
    } else {
        format!(
            "${}${}",
            col.trim_matches('$').to_ascii_uppercase(),
            row.trim_matches('$')
        )
    }
}

fn insert_chart_image(
    worksheet: &mut Worksheet,
    ch: &AttachedChart,
    plan_dir: &Path,
    row0_offset: u32,
    default_row_px: u32,
) -> Result<u32> {
    match ch.media_type.as_str() {
        "image/png" | "image/jpeg" | "image/gif" | "image/bmp" => {}
        other => {
            return Err(Refusal::invalid(format!(
                "chart {:?} has mediaType {other:?}; cgsx-xlsxwriter requires raster image output (image/png, image/jpeg, image/gif, or image/bmp)",
                ch.role
            )));
        }
    }

    let bytes = cgs::models::read_below(plan_dir, &ch.asset_path)?.ok_or_else(|| {
        Refusal::invalid(format!(
            "chart {:?} asset {:?} is missing",
            ch.role, ch.asset_path
        ))
    })?;
    if bytes.len() > MAX_ASSET_BYTES {
        return Err(Refusal::invalid(format!(
            "chart {:?} asset {:?} exceeds maximum size {} bytes",
            ch.role, ch.asset_path, MAX_ASSET_BYTES
        )));
    }
    let mut image = Image::new_from_buffer(&bytes).map_err(|e| {
        Refusal::invalid(format!(
            "chart {:?} image {:?} is invalid: {e}",
            ch.role, ch.asset_path
        ))
    })?;

    let mut target_height_px = image.height();
    if let Some(mark) = &ch.canvas
        && let cgs::noun::MarkPosition::Coords(coords) = &mark.position
        && coords.len() >= 4
    {
        let w = (coords[2] - coords[0]).unsigned_abs();
        let h = (coords[3] - coords[1]).unsigned_abs();
        if let (Ok(w32), Ok(h32)) = (u32::try_from(w), u32::try_from(h))
            && w32 > 0
            && h32 > 0
        {
            image = image.set_width(w32).set_height(h32);
            target_height_px = h32 as f64;
        }
    }

    worksheet
        .insert_image(row0_offset, 0, &image)
        .map_err(|e| Refusal::unavailable(format!("cannot insert chart {:?}: {e}", ch.role)))?;

    let spanned_rows = ((target_height_px / default_row_px.max(1) as f64).ceil() as u32).max(1);
    Ok(spanned_rows)
}

fn normalize_zip_timestamps(raw: &[u8]) -> Result<Vec<u8>> {
    let mut reader = ZipArchive::new(Cursor::new(raw))
        .map_err(|e| Refusal::unavailable(format!("generated workbook ZIP invalid: {e}")))?;
    let mut out = Cursor::new(Vec::with_capacity(raw.len()));
    {
        let mut writer = ZipWriter::new(&mut out);
        let fixed_time = DateTime::default();
        for idx in 0..reader.len() {
            let mut entry = reader
                .by_index(idx)
                .map_err(|e| Refusal::unavailable(format!("ZIP entry error: {e}")))?;
            let name = entry
                .name()
                .map(|s| s.into_owned())
                .map_err(|e| Refusal::unavailable(format!("ZIP entry name error: {e}")))?;
            if entry.is_dir() {
                let opts = SimpleFileOptions::default().last_modified_time(fixed_time);
                writer
                    .add_directory(name, opts)
                    .map_err(|e| Refusal::unavailable(format!("ZIP dir error: {e}")))?;
                continue;
            }
            let mut contents = Vec::new();
            entry
                .read_to_end(&mut contents)
                .map_err(|e| Refusal::unavailable(format!("ZIP read error: {e}")))?;
            let opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .last_modified_time(fixed_time);
            writer
                .start_file(name, opts)
                .map_err(|e| Refusal::unavailable(format!("ZIP write error: {e}")))?;
            writer
                .write_all(&contents)
                .map_err(|e| Refusal::unavailable(format!("ZIP data error: {e}")))?;
        }
        writer
            .finish()
            .map_err(|e| Refusal::unavailable(format!("ZIP finish error: {e}")))?;
    }
    Ok(out.into_inner())
}
