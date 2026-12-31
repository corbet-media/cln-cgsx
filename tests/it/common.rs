use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use cgs::cal::convention::agent::{Context, IdempotencyKey};
use cgs::cal::convention::envelope::{Actor, Cause};
use cgs::cal::convention::external::External;
use cgs::door::{Bundle, Door, Query};
use cgs::kit::{Check, Env, Generator, Made, MadeOutput, Make};
use cgs::noun::{
    By, Declaration, Determinism, Digest, KindDecl, Mark, MarkDecl, MarkKind, MarkPosition, Order,
    OrderId, Pixels, Rights, Styles,
};
use cgs::parts::LocalParts;
use cgs::sink::MemorySink;
use cgs::store::FsStore;
use cgs::tools::{LocalTools, ToolBuilt, ToolFacts};
use cgs::{CONTRACT, Refusal, Result};
use cgsx::brief::MarkRole;
use cgsx::eval::CellValue;
use cgsx::plan::{ToolMark, WorkbookPlan, XLSX_MEDIA_TYPE};
use serde_json::{Map, Value, json};

pub fn temp_dir(label: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{label}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn empty_bundle() -> Bundle {
    bundle_with_entries(Map::new())
}

pub fn bundle_with_entries(entries: Map<String, Value>) -> Bundle {
    Bundle::from_value(json!({
        "contract": 1,
        "query": { "kind": "table.sheet" },
        "loading": { "piece": "cdsa", "commit": "1111111111111111111111111111111111111111" },
        "layers": [
            { "kind": "own", "source": "cdsb", "commit": "2222222222222222222222222222222222222222" },
            { "kind": "own", "source": "cdsg", "commit": "3333333333333333333333333333333333333333" },
            { "kind": "own", "source": "cdst", "commit": "4444444444444444444444444444444444444444" },
            { "kind": "own", "source": "cdsl", "commit": "5555555555555555555555555555555555555555" }
        ],
        "pieces": [
            { "piece": "cdsb", "commit": "2222222222222222222222222222222222222222" },
            { "piece": "cdsg", "commit": "3333333333333333333333333333333333333333" },
            { "piece": "cdst", "commit": "4444444444444444444444444444444444444444" },
            { "piece": "cdsl", "commit": "5555555555555555555555555555555555555555" }
        ],
        "rules": {},
        "provenance": {},
        "entries": entries
    }))
    .unwrap()
}

pub struct StaticDoor(pub Value);

impl Door for StaticDoor {
    fn bundle(&self, _query: &Query) -> cgs::Result<Bundle> {
        Bundle::from_value(self.0.clone())
    }
}

pub struct World {
    pub dir: PathBuf,
    pub store: FsStore,
    pub sink: MemorySink,
    pub parts: LocalParts,
    pub tools: LocalTools,
}

impl World {
    pub fn new(label: &str) -> Self {
        let dir = temp_dir(label);
        let store = FsStore::new(dir.clone());
        let sink = MemorySink::default();
        let parts = default_chart_parts(&dir.join("default-chart-store"));
        let tools = stand_in_tools();
        Self {
            dir,
            store,
            sink,
            parts,
            tools,
        }
    }

    pub fn env<'a>(&'a self, order: &Order, door: &'a dyn Door) -> Env<'a> {
        let context = Context {
            actor: Actor::rule("cgs.x.test"),
            cause: Cause::Outside(
                External::new("test", "order", &order.order.to_string()).unwrap(),
            ),
            run: None,
            key: IdempotencyKey::new(&format!("test/{}", order.order)).unwrap(),
        };
        let mut env = Env::new(&self.store, &self.sink, door, context);
        env.parts = Some(&self.parts);
        env.tools = Some(&self.tools);
        env
    }
}

pub struct NullChartGen;

impl Generator for NullChartGen {
    fn declaration(&self) -> Declaration {
        Declaration {
            contract: CONTRACT,
            letter: "g".to_owned(),
            version: "0.1.0".to_owned(),
            kinds: vec![KindDecl {
                kind: "graphic.chart".to_owned(),
                brief: json!({ "type": "object" }),
                styles: Styles::none(),
                presets: BTreeMap::new(),
                determinism: Determinism::Repeatable,
                needs: Vec::new(),
                marks: vec![MarkDecl::new("canvas", MarkKind::Place)],
                rough: true,
            }],
            checks: Vec::new(),
        }
    }

    fn corrects_itself(&self) -> bool {
        false
    }

    fn build_commit(&self) -> Option<&'static str> {
        Some("1111111111111111111111111111111111111111")
    }

    fn checks(&self) -> Vec<Box<dyn Check>> {
        Vec::new()
    }

    fn assemble(&self, _make: &Make<'_>) -> Result<Made> {
        Ok(Made {
            outputs: vec![MadeOutput {
                role: "svg".to_owned(),
                bytes: b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"/>"
                    .to_vec(),
                media_type: "image/svg+xml".to_owned(),
                pixels: Some(Pixels {
                    width: 10,
                    height: 10,
                }),
                duration_ms: None,
            }],
            alt: BTreeMap::from([("en".to_owned(), "chart".to_owned())]),
            captions: Vec::new(),
            language: Some("en".to_owned()),
            rights: Rights {
                holder: "House".to_owned(),
                license: "CC-BY-4.0".to_owned(),
                territories: vec!["001".to_owned()],
                audience: "general".to_owned(),
                third_party: Vec::new(),
            },
            people: Vec::new(),
            settings: Map::new(),
            prompt: None,
            seed: None,
            by: By::CODE,
            used_fields: BTreeMap::new(),
            not_followed: Vec::new(),
            adjustments: Vec::new(),
            check_results: Vec::new(),
            marks: vec![Mark {
                id: "canvas".to_owned(),
                kind: MarkKind::Place,
                position: MarkPosition::Coords(vec![0, 0, 10, 10]),
                length: None,
                words: None,
            }],
        })
    }
}

pub fn default_chart_parts(store: &Path) -> LocalParts {
    LocalParts::new().register("null-cgsg", store, NullChartGen)
}

#[allow(dead_code)]
pub fn make_order(kind: &str, brief: Value) -> Order {
    let id = OrderId::mint().unwrap();
    serde_json::from_value(json!({
        "contract": 1,
        "order": id,
        "kind": kind,
        "brief": brief,
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap()
}

pub fn entry_from_toml(piece: &str, name: &str, toml_text: &str) -> Value {
    entry_from_toml_with_refs(piece, name, toml_text, Map::new())
}

pub fn entry_from_toml_with_refs(
    piece: &str,
    name: &str,
    toml_text: &str,
    references: Map<String, Value>,
) -> Value {
    let table: toml::Table = toml_text.parse().unwrap();
    let about = table.get("about").and_then(|v| v.as_str()).unwrap_or(name);
    let fields_tbl = table
        .get("fields")
        .and_then(|v| v.as_table())
        .cloned()
        .unwrap_or_default();
    let mut fields = Vec::new();
    for (fid, val) in fields_tbl {
        let jval = toml_to_json(val);
        fields.push(json!({
            "id": fid,
            "value": jval,
            "level": name,
            "about": format!("field {fid}")
        }));
    }
    let digest = Digest::of(toml_text.as_bytes());
    json!({
        "piece": piece,
        "commit": "abcdef1234567890abcdef1234567890abcdef12",
        "digest": digest.as_str(),
        "asked": name,
        "resolved": name,
        "about": about,
        "state": "agreed",
        "fallbacks": [],
        "fields": fields,
        "words": [],
        "examples": [],
        "references": references
    })
}

fn toml_to_json(v: toml::Value) -> Value {
    match v {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => json!(i),
        toml::Value::Float(f) => json!(f),
        toml::Value::Boolean(b) => json!(b),
        toml::Value::Array(a) => Value::Array(a.into_iter().map(toml_to_json).collect()),
        toml::Value::Table(t) => {
            Value::Object(t.into_iter().map(|(k, v)| (k, toml_to_json(v))).collect())
        }
        toml::Value::Datetime(d) => Value::String(d.to_string()),
    }
}

/// Wraps any `Generator` to record the last assembled `Made` output for assertions.
pub struct CaptureMade<G> {
    pub inner: G,
    pub last_made: Arc<Mutex<Option<Made>>>,
}

impl<G: Generator> CaptureMade<G> {
    pub fn new(inner: G) -> (Self, Arc<Mutex<Option<Made>>>) {
        let slot = Arc::new(Mutex::new(None));
        (
            Self {
                inner,
                last_made: Arc::clone(&slot),
            },
            slot,
        )
    }
}

impl<G: Generator> Generator for CaptureMade<G> {
    fn declaration(&self) -> Declaration {
        self.inner.declaration()
    }
    fn corrects_itself(&self) -> bool {
        self.inner.corrects_itself()
    }
    fn uses(&self) -> Result<Option<cgs::descriptions::Uses>> {
        self.inner.uses()
    }
    fn tools(&self) -> Result<Option<cgs::tools::ToolCatalog>> {
        self.inner.tools()
    }
    fn mistakes(&self) -> Result<Option<String>> {
        self.inner.mistakes()
    }
    fn checks(&self) -> Vec<Box<dyn Check>> {
        self.inner.checks()
    }
    fn assemble(&self, make: &Make<'_>) -> Result<Made> {
        let made = self.inner.assemble(make)?;
        *self.last_made.lock().unwrap() = Some(made.clone());
        Ok(made)
    }
}

pub fn stand_in_facts_for(tool_name: &str) -> ToolFacts {
    let mut extra = Map::new();
    extra.insert("format".to_owned(), json!("ooxml-xlsx"));
    extra.insert("recalculates".to_owned(), json!(false));
    ToolFacts {
        name: tool_name.to_owned(),
        version: "0.1.0".to_owned(),
        extra,
    }
}

pub fn build_stand_in_tool_output(plan: &WorkbookPlan, out_dir: &Path) -> Result<ToolBuilt> {
    std::fs::create_dir_all(out_dir)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", out_dir.display())))?;
    let bytes = build_xlsx_from_plan(plan);
    std::fs::write(out_dir.join("workbook.xlsx"), &bytes)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", out_dir.display())))?;
    let marks: Vec<ToolMark> = plan
        .sheets
        .iter()
        .map(|s| ToolMark {
            id: s.id.clone(),
            role: MarkRole::Sheet,
            sheet: s.name.clone(),
            range: s.data_range.clone(),
            length: None,
            words: s.purpose.clone(),
        })
        .collect();
    Ok(ToolBuilt {
        result: json!({
            "workbookPath": "workbook.xlsx",
            "workbookMediaType": XLSX_MEDIA_TYPE,
            "marks": marks,
        }),
        out_dir: out_dir.to_path_buf(),
    })
}

/// Pure-Rust stand-in workbook tool producing valid stored-ZIP OOXML `.xlsx` packages.
pub fn stand_in_tools() -> LocalTools {
    stand_in_tools_with(build_stand_in_tool_output)
}

pub fn stand_in_tools_with<F>(f: F) -> LocalTools
where
    F: Fn(&WorkbookPlan, &Path) -> Result<ToolBuilt> + Send + Sync + 'static,
{
    LocalTools::new().register(
        "xlsxwriter",
        Ok(stand_in_facts_for("xlsxwriter")),
        move |plan_val, out_dir| {
            let plan: WorkbookPlan = serde_json::from_value(plan_val.clone())
                .map_err(|e| Refusal::invalid(format!("invalid workbook plan JSON: {e}")))?;
            f(&plan, out_dir)
        },
    )
}

pub fn build_xlsx_from_plan(plan: &WorkbookPlan) -> Vec<u8> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();

    let mut content_types = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
  <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
"#,
    );
    for idx in 0..plan.sheets.len() {
        content_types.push_str(&format!(
            "  <Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\n",
            idx + 1
        ));
    }
    content_types.push_str("</Types>\n");
    entries.push(("[Content_Types].xml".to_owned(), content_types.into_bytes()));

    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>
"#;
    entries.push(("_rels/.rels".to_owned(), rels.as_bytes().to_vec()));

    let brand_name = plan.design["brand"]["displayName"]
        .as_str()
        .unwrap_or("House");
    let slogan = plan.design["brand"]["slogan"].as_str().unwrap_or("");
    let short = plan.design["brand"]["shortName"].as_str().unwrap_or("");
    let core_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:title>{}</dc:title>
  <dc:creator>{}</dc:creator>
  <dc:description>{} | {} | {}</dc:description>
</cp:coreProperties>
"#,
        xml_escape(&plan.title),
        xml_escape(brand_name),
        xml_escape(&plan.summary),
        xml_escape(slogan),
        xml_escape(short),
    );
    entries.push(("docProps/core.xml".to_owned(), core_xml.into_bytes()));

    entries.push((
        "xl/styles.xml".to_owned(),
        build_styles_xml(&plan.design).into_bytes(),
    ));

    let mut wb_xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
"#,
    );
    let mut wb_rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
"#,
    );
    for (idx, s) in plan.sheets.iter().enumerate() {
        let n = idx + 1;
        wb_xml.push_str(&format!(
            "    <sheet name=\"{}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>\n",
            xml_escape(&s.name)
        ));
        wb_rels.push_str(&format!(
            "  <Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>\n"
        ));
    }
    wb_xml.push_str("  </sheets>\n");
    let mut defined_xml = String::new();
    for s in &plan.sheets {
        for nr in &s.named_ranges {
            let range_str = if nr.range.contains('!') {
                nr.range.clone()
            } else {
                let q = if s
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    s.name.clone()
                } else {
                    format!("'{}'", s.name.replace('\'', "''"))
                };
                format!("{q}!{}", nr.range)
            };
            defined_xml.push_str(&format!(
                "    <definedName name=\"{}\">{}</definedName>\n",
                xml_escape(&nr.name),
                xml_escape(&range_str)
            ));
        }
    }
    if !defined_xml.is_empty() {
        wb_xml.push_str("  <definedNames>\n");
        wb_xml.push_str(&defined_xml);
        wb_xml.push_str("  </definedNames>\n");
    }
    wb_xml.push_str("</workbook>\n");
    wb_rels.push_str("</Relationships>\n");
    entries.push(("xl/workbook.xml".to_owned(), wb_xml.into_bytes()));
    entries.push((
        "xl/_rels/workbook.xml.rels".to_owned(),
        wb_rels.into_bytes(),
    ));

    for (idx, s) in plan.sheets.iter().enumerate() {
        let mut by_row: BTreeMap<u32, Vec<_>> = BTreeMap::new();
        for c in &s.cells {
            by_row.entry(c.row).or_default().push(c);
        }
        let mut sheet_xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
"#,
        );
        for (row_num, mut cells) in by_row {
            cells.sort_by_key(|c| c.col);
            sheet_xml.push_str(&format!("    <row r=\"{row_num}\">\n"));
            for c in cells {
                let f_xml = c
                    .formula
                    .as_deref()
                    .map(|f| format!("<f>{}</f>", xml_escape(f.strip_prefix('=').unwrap_or(f))))
                    .unwrap_or_default();
                let cell_xml = match &c.value {
                    CellValue::Empty => {
                        if f_xml.is_empty() {
                            String::new()
                        } else {
                            format!("      <c r=\"{}\">{f_xml}</c>\n", c.a1)
                        }
                    }
                    CellValue::Number(n) => {
                        format!("      <c r=\"{}\">{f_xml}<v>{n}</v></c>\n", c.a1)
                    }
                    CellValue::Bool(b) => {
                        let bval = if *b { 1 } else { 0 };
                        format!("      <c r=\"{}\" t=\"b\">{f_xml}<v>{bval}</v></c>\n", c.a1)
                    }
                    CellValue::Text(t) | CellValue::Error(t) => {
                        format!(
                            "      <c r=\"{}\" t=\"inlineStr\">{f_xml}<is><t>{}</t></is></c>\n",
                            c.a1,
                            xml_escape(t)
                        )
                    }
                };
                sheet_xml.push_str(&cell_xml);
            }
            sheet_xml.push_str("    </row>\n");
        }
        sheet_xml.push_str("  </sheetData>\n</worksheet>\n");
        entries.push((
            format!("xl/worksheets/sheet{}.xml", idx + 1),
            sheet_xml.into_bytes(),
        ));
    }

    pack_stored_zip(&entries)
}

fn argb(hex: &str) -> String {
    let trimmed = hex.trim().trim_start_matches('#');
    format!("FF{}", trimmed.to_ascii_uppercase())
}

fn build_styles_xml(design: &Value) -> String {
    let look = &design["look"];
    let display_face = look["displayFace"][0].as_str().unwrap_or("Inter");
    let body_face = look["bodyFace"][0].as_str().unwrap_or("Inter");
    let mono_face = look["monoFace"][0].as_str().unwrap_or("JetBrains Mono");
    let type_base_px = look["typeStepsPx"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(Value::as_f64)
        .unwrap_or_else(|| look["typeBasePx"].as_f64().unwrap_or(13.0));
    let body_pt = (type_base_px * 0.75 * 10.0).round() / 10.0;
    let bold_display = look["weightDisplay"].as_f64().unwrap_or(700.0) >= 600.0;
    let bold_body = look["weightBody"].as_f64().unwrap_or(400.0) >= 600.0;
    let bold_tag = if bold_display { "<b/>" } else { "" };
    let body_bold_tag = if bold_body { "<b/>" } else { "" };

    let ink = argb(look["ink"].as_str().unwrap_or("#0F172A"));
    let ink_muted = argb(look["inkMuted"].as_str().unwrap_or("#475569"));
    let accent_ink = argb(look["accentInk"].as_str().unwrap_or("#FFFFFF"));
    let ground = argb(look["ground"].as_str().unwrap_or("#FFFFFF"));
    let surface = argb(look["surface"].as_str().unwrap_or("#F8FAFC"));
    let surface_alt = argb(look["surfaceAlt"].as_str().unwrap_or("#F1F5F9"));
    let accent = argb(look["accent"].as_str().unwrap_or("#1D4ED8"));
    let border = argb(look["border"].as_str().unwrap_or("#CBD5E1"));
    let info = argb(look["info"].as_str().unwrap_or("#0369A1"));
    let success = argb(look["success"].as_str().unwrap_or("#15803D"));
    let warning = argb(look["warning"].as_str().unwrap_or("#B45309"));
    let danger = argb(look["danger"].as_str().unwrap_or("#B91C1C"));

    let mut palette_fills = String::new();
    let palette_items: Vec<String> = look["palette"]
        .as_array()
        .map(|arr| arr.iter().filter_map(Value::as_str).map(argb).collect())
        .unwrap_or_default();
    for p in &palette_items {
        palette_fills.push_str(&format!(
            "    <fill><patternFill patternType=\"solid\"><fgColor rgb=\"{p}\"/></patternFill></fill>\n"
        ));
    }
    let fill_count = 8 + palette_items.len();

    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="4">
    <font>{body_bold_tag}<sz val="{body_pt}"/><color rgb="{ink}"/><name val="{body_face}"/></font>
    <font>{bold_tag}<sz val="{body_pt}"/><color rgb="{accent_ink}"/><name val="{display_face}"/></font>
    <font><sz val="{body_pt}"/><color rgb="{ink_muted}"/><name val="{mono_face}"/></font>
    <font><sz val="{body_pt}"/><color rgb="{info}"/><name val="{body_face}"/></font>
  </fonts>
  <fills count="{fill_count}">
    <fill><patternFill patternType="none"/></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="{ground}"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="{surface}"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="{surface_alt}"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="{accent}"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="{success}"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="{warning}"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="{danger}"/></patternFill></fill>
{palette_fills}  </fills>
  <borders count="2">
    <border/>
    <border><bottom style="thin"><color rgb="{border}"/></bottom></border>
  </borders>
  <cellXfs count="5">
    <xf fontId="0" fillId="1" borderId="1"/>
    <xf fontId="1" fillId="4" borderId="0"/>
    <xf fontId="0" fillId="2" borderId="1"/>
    <xf fontId="0" fillId="3" borderId="1"/>
    <xf fontId="2" fillId="1" borderId="0"/>
  </cellXfs>
</styleSheet>
"#,
        display_face = xml_escape(display_face),
        body_face = xml_escape(body_face),
        mono_face = xml_escape(mono_face),
    )
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Packs `(name, bytes)` into an uncompressed (method 0) PKZIP archive.
pub fn pack_stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let items: Vec<(String, Vec<u8>, u16)> = entries
        .iter()
        .map(|(n, d)| (n.clone(), d.clone(), 0))
        .collect();
    pack_zip_with_methods(&items)
}

/// Packs `(name, bytes, compression_method)` into a PKZIP archive (e.g., method 8 to simulate
/// Deflate-compressed XLSX packages).
pub fn pack_zip_with_methods(entries: &[(String, Vec<u8>, u16)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();

    for (name, data, method) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let len = data.len() as u32;
        let name_bytes = name.as_bytes();
        let name_len = name_bytes.len() as u16;

        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&len.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);

    let count = entries.len() as u16;
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Puts a program at `at` that this process never had open for writing. The kernel refuses to start a file somebody holds open for
/// writing ("text file busy"), and while another test starts a process, that child holds every file open that was just being
/// written here. So the last copy is made by a process of its own.
pub fn install_program(from: &std::path::Path, at: &std::path::Path) {
    let done = std::process::Command::new("install")
        .args(["-m", "0755"])
        .args([from, at])
        .status()
        .unwrap();
    assert!(done.success(), "install {}", at.display());
}

/// The same for a program whose text is given.
pub fn write_program(at: &std::path::Path, text: &str) {
    let draft = at.with_extension("draft");
    std::fs::write(&draft, text).unwrap();
    install_program(&draft, at);
}
