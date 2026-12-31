//! The `cgsx` implementation of `cgs::kit::Generator`.

use std::collections::BTreeMap;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cgs::descriptions::Uses;
use cgs::kit::{Check, Generator, Made, MadeOutput, Make};
use cgs::noun::{By, Declaration, Determinism, KindDecl, MarkDecl, MarkKind, Styles};
use cgs::tools::ToolCatalog;
use cgs::{CONTRACT, Refusal, Result};
use serde_json::{Map, json};

use crate::brief::{self, KIND_MODEL, KIND_SHEET, ModelBrief, SheetBrief};
use crate::checks;
use crate::plan::{self, ToolMark, ToolResult};
use crate::style::ResolvedTableStyle;

pub const USES_TOML: &str = include_str!("../uses.toml");
pub const MISTAKES_MD: &str = include_str!("../skill/mistakes.md");
pub const TOOLS_DEFAULT_TOML: &str = include_str!("../tools/default.toml");
pub const XLSXWRITER_TOOL_TOML: &str = include_str!("../tools/xlsxwriter/tool.toml");

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for _ in 0..64 {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!(
                "cgsx-{label}-{}-{stamp:x}-{id}",
                std::process::id()
            ));
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(Refusal::unavailable(format!("{}: {e}", path.display())));
                }
            }
        }
        Err(Refusal::unavailable(
            "could not allocate an exclusive temporary directory",
        ))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Exact tables and financial models (`table.sheet`, `table.model`). Numbers and formulas are
/// computed by code; the `.xlsx` workbook file is built through the root's `ToolsPort`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Excel;

impl Excel {
    pub fn new() -> Self {
        Self
    }
}

impl Generator for Excel {
    fn declaration(&self) -> Declaration {
        let marks = vec![
            MarkDecl::new("sheet", MarkKind::Place),
            MarkDecl::new("cell-range", MarkKind::Place),
        ];
        let kind = |name: &str| KindDecl {
            kind: name.to_owned(),
            brief: brief::schema_for(name).expect("valid brief schema"),
            styles: Styles::none(),
            presets: BTreeMap::new(),
            determinism: Determinism::Repeatable,
            needs: vec!["graphic.chart".to_owned()],
            marks: marks.clone(),
            rough: true,
        };
        Declaration {
            contract: CONTRACT,
            letter: "x".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            kinds: vec![kind(KIND_SHEET), kind(KIND_MODEL)],
            checks: checks::declared(),
        }
    }

    fn corrects_itself(&self) -> bool {
        false
    }

    fn uses(&self) -> Result<Option<Uses>> {
        Uses::from_toml(USES_TOML).map(Some)
    }

    fn tools(&self) -> Result<Option<ToolCatalog>> {
        ToolCatalog::from_texts(TOOLS_DEFAULT_TOML, &[("xlsxwriter", XLSXWRITER_TOOL_TOML)])
            .map(Some)
    }

    fn mistakes(&self) -> Result<Option<String>> {
        Ok(Some(MISTAKES_MD.to_owned()))
    }

    fn build_commit(&self) -> Option<&'static str> {
        option_env!("CGS_BUILD_COMMIT")
    }

    fn checks(&self) -> Vec<Box<dyn Check>> {
        checks::all()
    }

    fn assemble(&self, make: &Make<'_>) -> Result<Made> {
        let tool = make.tool.ok_or_else(|| {
            Refusal::unavailable("workbook generation requires a configured tool in tools/")
        })?;
        let mut style = ResolvedTableStyle::resolve_for_order(
            make.entries,
            make.person_words,
            make.order.language.as_deref(),
            make.design.usual(),
        );
        style.colours.refuse_contradictions()?;
        for key in tool.spec().uses.less_far.keys() {
            if let Some((cat, field)) = key.split_once('.') {
                if let Some(fields) = style.used_fields.get_mut(cat) {
                    fields.retain(|f| f != field);
                    if fields.is_empty() {
                        style.used_fields.remove(cat);
                    }
                }
                style
                    .not_followed
                    .retain(|nf| !(nf.category == cat && nf.field == field));
            }
        }

        let rights = match make.order.kind.as_str() {
            KIND_SHEET => SheetBrief::from_map(&make.order.brief, make.order.rough)?
                .rights
                .to_cgs_rights(),
            KIND_MODEL => ModelBrief::from_map(&make.order.brief, make.order.rough)?
                .rights
                .to_cgs_rights(),
            other => return Err(Refusal::invalid(format!("cgsx makes no kind {other:?}"))),
        };

        let work = TempDir::new("work")?;
        let compiled = plan::compile(make, &style, work.path())?;
        let built = tool.build(&compiled.workbook_plan, work.path())?;
        let result: ToolResult = built.parse_result()?;
        let workbook_bytes = built.read_file(&result.workbook_path)?;

        let mut marks = compiled.marks;
        for tm in &result.marks {
            let mark = tool_mark_to_cgs(tm);
            if !marks.iter().any(|m| m.id == mark.id) {
                marks.push(mark);
            }
        }

        let lang = make
            .order
            .language
            .clone()
            .or_else(|| style.tone.language_tag.clone())
            .unwrap_or_else(|| "und".to_owned());
        let alt = match compiled.brief_alt {
            Some(map) if !map.is_empty() => map,
            _ => BTreeMap::from([(
                lang.clone(),
                format!(
                    "{}: {} ({} sheets)",
                    compiled.workbook_plan.title,
                    compiled.workbook_plan.summary,
                    compiled.workbook_plan.sheets.len()
                ),
            )]),
        };

        let mut settings = Map::new();
        settings.insert("tool".to_owned(), json!(tool.facts()));
        settings.insert("rough".to_owned(), json!(make.order.rough));
        settings.insert("description".to_owned(), json!(style.description_name));
        settings.insert(
            "modelChecks".to_owned(),
            json!(compiled.workbook_plan.model_checks),
        );
        settings.insert("charts".to_owned(), json!(compiled.workbook_plan.charts));
        let sheet_summary: Vec<_> = compiled
            .workbook_plan
            .sheets
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "name": s.name,
                    "dataRange": s.data_range,
                    "totalRange": s.total_range,
                    "cellCount": s.cells.len(),
                })
            })
            .collect();
        settings.insert("title".to_owned(), json!(compiled.workbook_plan.title));
        settings.insert(
            "numberFormat".to_owned(),
            json!(style.graphic.number_format),
        );
        settings.insert("sheets".to_owned(), json!(sheet_summary));

        let mut answered = BTreeMap::new();
        for &(cid, _) in &checks::CHECKS {
            for a in checks::cdsq_answers(cid) {
                answered.insert((a.category, a.field), cid);
            }
        }
        let answered_ref: BTreeMap<(&str, &str), &str> = answered
            .iter()
            .map(|((c, f), &id)| ((c.as_str(), f.as_str()), id))
            .collect();
        let check_results = checks::unmeasured_entry_checks(make.entry_checks, &answered_ref);

        Ok(Made {
            outputs: vec![
                MadeOutput {
                    role: "table".to_owned(),
                    bytes: compiled.table_bytes,
                    media_type: compiled.table_media_type,
                    pixels: None,
                    duration_ms: None,
                },
                MadeOutput {
                    role: "workbook".to_owned(),
                    bytes: workbook_bytes,
                    media_type: result.workbook_media_type,
                    pixels: None,
                    duration_ms: None,
                },
            ],
            alt,
            captions: Vec::new(),
            language: make
                .order
                .language
                .clone()
                .or_else(|| style.tone.language_tag.clone()),
            rights,
            people: compiled.people,
            settings,
            prompt: None,
            seed: None,
            by: By::CODE,
            adjustments: style.adjustments(!compiled.workbook_plan.model_checks.is_empty()),
            used_fields: style.used_fields,
            not_followed: style.not_followed,
            check_results,
            marks,
        })
    }
}

fn tool_mark_to_cgs(m: &ToolMark) -> cgs::noun::Mark {
    let prefix = match m.role {
        crate::brief::MarkRole::Sheet => "sheet:",
        crate::brief::MarkRole::CellRange => "cell-range:",
    };
    let id = if m.id.starts_with(prefix) {
        m.id.clone()
    } else {
        format!("{prefix}{}", m.id)
    };
    let pos = if m.range.trim().is_empty() {
        m.sheet.clone()
    } else if m.range.contains('!') {
        m.range.clone()
    } else {
        format!("{}!{}", m.sheet, m.range)
    };
    cgs::noun::Mark {
        id,
        kind: MarkKind::Place,
        position: cgs::noun::MarkPosition::Text(pos),
        length: m.length,
        words: m.words.clone(),
    }
}
