use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use cgs::kit::{Check, Finding, Generator, Made, Make};
use cgs::noun::{Declaration, Order, OrderId};
use cgs::reason::ReasonCode;
use cgs::store::OrderState;
use cgs::{Result, descriptions::Uses};
use cgsx::brief::KIND_SHEET;
use cgsx::checks;
use cgsx::generator::Excel;
use serde_json::{Map, json};

use crate::common::{
    StaticDoor, World, bundle_with_entries, entry_from_toml, pack_stored_zip, pack_zip_with_methods,
};

struct RecordingCheck {
    inner: Box<dyn Check>,
    log: Arc<Mutex<BTreeMap<String, Finding>>>,
}

impl Check for RecordingCheck {
    fn id(&self) -> &str {
        self.inner.id()
    }
    fn code(&self) -> ReasonCode {
        self.inner.code()
    }
    fn commit(&self) -> Option<String> {
        self.inner.commit()
    }
    fn run(&self, made: &Made, make: &Make<'_>) -> Finding {
        let f = self.inner.run(made, make);
        self.log
            .lock()
            .unwrap()
            .insert(self.inner.id().to_owned(), f.clone());
        f
    }
}

struct PatchGen {
    inner: Excel,
    patch: Box<dyn Fn(&mut Made) + Send + Sync>,
    log: Arc<Mutex<BTreeMap<String, Finding>>>,
}

impl Generator for PatchGen {
    fn declaration(&self) -> Declaration {
        self.inner.declaration()
    }
    fn corrects_itself(&self) -> bool {
        self.inner.corrects_itself()
    }
    fn uses(&self) -> Result<Option<Uses>> {
        self.inner.uses()
    }
    fn tools(&self) -> Result<Option<cgs::tools::ToolCatalog>> {
        self.inner.tools()
    }
    fn mistakes(&self) -> Result<Option<String>> {
        self.inner.mistakes()
    }
    fn checks(&self) -> Vec<Box<dyn Check>> {
        self.inner
            .checks()
            .into_iter()
            .map(|c| {
                Box::new(RecordingCheck {
                    inner: c,
                    log: Arc::clone(&self.log),
                }) as Box<dyn Check>
            })
            .collect()
    }
    fn assemble(&self, make: &Make<'_>) -> Result<Made> {
        let mut made = self.inner.assemble(make)?;
        (self.patch)(&mut made);
        Ok(made)
    }
}

fn styled_bundle(display_name: &str) -> cgs::door::Bundle {
    let mut entries_map = Map::new();
    entries_map.insert(
        "brand".to_owned(),
        entry_from_toml(
            "cdsb",
            "harbor",
            &format!(
                r##"
contract = 1
about = "Brand"
[fields]
display-name = {display_name:?}
slogan = "Exact numbers"
short-name = "CL"
"##
            ),
        ),
    );
    entries_map.insert(
        "look".to_owned(),
        entry_from_toml(
            "cdsl",
            "light-look",
            r##"
contract = 1
about = "Look"
[fields]
polarity = "light"
ground = "#FFFFFF"
surface = "#F8FAFC"
surface-alt = "#F1F5F9"
ink = "#0F172A"
ink-muted = "#475569"
accent = "#1D4ED8"
accent-ink = "#FFFFFF"
border = "#64748B"
palette = ["#1E3A8A", "#D97706"]
info = "#0369A1"
success = "#0F766E"
warning = "#B45309"
danger = "#991B1B"
contrast-min = 4.5
display-face = ["Inter"]
body-face = ["Inter"]
mono-face = ["JetBrains Mono"]
type-base = 13
weight-display = 700
weight-body = 400
"##,
        ),
    );
    entries_map.insert(
        "graphic".to_owned(),
        entry_from_toml(
            "cdsg",
            "tbl-gfx",
            r##"
contract = 1
about = "Graphic"
[fields]
mark-contrast-min = 3.0
"##,
        ),
    );
    bundle_with_entries(entries_map)
}

fn styled_order() -> Order {
    serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": { "brand": "harbor", "look": "light-look", "graphic": "tbl-gfx" },
        "brief": {
            "title": "Check suite",
            "summary": "Verify code checks",
            "sheets": [{
                "id": "s1",
                "name": "Summary",
                "columns": [
                    { "id": "item", "header": "Item", "kind": "text" },
                    { "id": "val", "header": "Val", "kind": "number" }
                ],
                "rows": [
                    { "item": "A", "val": 100.0 },
                    { "item": "B", "val": "=B2*2" }
                ]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap()
}

fn run_with_patch<F>(
    label: &str,
    bundle: &cgs::door::Bundle,
    patch: F,
) -> (cgs::kit::Outcome, BTreeMap<String, Finding>)
where
    F: Fn(&mut Made) + Send + Sync + 'static,
{
    let world = World::new(label);
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());
    let order = styled_order();
    let log = Arc::new(Mutex::new(BTreeMap::new()));
    let patch_gen = PatchGen {
        inner: Excel::new(),
        patch: Box::new(patch),
        log: Arc::clone(&log),
    };
    let out = cgs::kit::run(&patch_gen, &order, &world.env(&order, &door)).unwrap();
    let recorded = log.lock().unwrap().clone();
    (out, recorded)
}

#[test]
fn cdsq_answers_match_measured_outputs_only() {
    let contrast_ans = checks::cdsq_answers("x.contrast");
    assert!(
        !contrast_ans
            .iter()
            .any(|a| a.measure.as_deref() == Some("colour.contrast_composited"))
    );
    let palette_ans = checks::cdsq_answers("x.palette");
    assert!(
        palette_ans
            .iter()
            .any(|a| a.field == "palette" && a.measure.as_deref() == Some("colour.palette"))
    );
}

#[test]
fn checks_pass_on_valid_outputs_including_xml_escaped_brand_text() {
    let bundle = styled_bundle("Harbor & Co");
    let (out, recorded) = run_with_patch("chk-good", &bundle, |made| {
        assert!(made.settings.contains_key("tool"));
        assert!(made.settings.contains_key("sheets"));
        assert!(!made.settings.contains_key("plan"));
    });
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
    assert_eq!(recorded.len(), checks::CHECKS.len());
    for (id, finding) in &recorded {
        assert_eq!(finding, &Finding::Pass, "check {id} failed");
    }
}

#[test]
fn checks_fail_on_each_measured_defect() {
    let bundle = styled_bundle("Harbor Ledger");

    // 1. Corrupt workbook ZIP fails x.format
    let (out, rec) = run_with_patch("chk-fmt", &bundle, |made| {
        made.outputs[1].bytes = b"not a zip".to_vec();
    });
    assert_eq!(out.state, OrderState::Abandoned);
    assert!(matches!(rec.get("x.format"), Some(Finding::Faults(_))));

    // 2. Duplicate sheet name fails x.bounds; omitting ordered sheet ("Summary") also fails x.bounds
    let dup_zip = pack_stored_zip(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        (
            "xl/workbook.xml".to_owned(),
            br#"<workbook><sheets><sheet name="Summary" sheetId="1"/><sheet name="summary" sheetId="2"/></sheets></workbook>"#.to_vec(),
        ),
        ("xl/worksheets/sheet1.xml".to_owned(), b"<worksheet/>".to_vec()),
    ]);
    let (_, rec) = run_with_patch("chk-bounds", &bundle, move |made| {
        made.outputs[1].bytes = dup_zip.clone();
    });
    assert!(matches!(rec.get("x.bounds"), Some(Finding::Faults(_))));

    let missing_sheet_zip = pack_stored_zip(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        (
            "xl/workbook.xml".to_owned(),
            br#"<workbook><sheets><sheet name="Other" sheetId="1"/></sheets></workbook>"#.to_vec(),
        ),
        (
            "xl/worksheets/sheet1.xml".to_owned(),
            b"<worksheet/>".to_vec(),
        ),
    ]);
    let (_, rec_missing) = run_with_patch("chk-bounds-missing", &bundle, move |made| {
        made.outputs[1].bytes = missing_sheet_zip.clone();
    });
    assert!(
        matches!(rec_missing.get("x.bounds"), Some(Finding::Faults(f)) if f.iter().any(|x| x.note.contains("omits ordered worksheet"))),
        "{rec_missing:?}"
    );

    // 3. Missing per-sheet mark (keeping declared summary marks) fails x.marks
    let (_, rec) = run_with_patch("chk-marks", &bundle, |made| {
        made.marks.retain(|m| !m.id.starts_with("sheet:"));
    });
    assert!(matches!(rec.get("x.marks"), Some(Finding::Faults(_))));

    // 4. Formula error in table CSV fails x.formulas
    let (_, rec) = run_with_patch("chk-formulas", &bundle, |made| {
        made.outputs[0].bytes = b"Item,Val\nA,#DIV/0!\n".to_vec();
    });
    assert!(matches!(rec.get("x.formulas"), Some(Finding::Faults(_))));

    // 5. White-on-white in xl/styles.xml cellXfs fails x.contrast (and border fails mark-contrast-min)
    let white_on_white = pack_stored_zip(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        ("xl/workbook.xml".to_owned(), br#"<workbook><sheets><sheet name="Summary" sheetId="1"/></sheets></workbook>"#.to_vec()),
        ("xl/worksheets/sheet1.xml".to_owned(), b"<worksheet/>".to_vec()),
        ("xl/styles.xml".to_owned(), br#"<styleSheet>
            <fonts count="1"><font><sz val="9.8"/><color rgb="FFFFFFFF"/><name val="Inter"/></font></fonts>
            <fills count="1"><fill><patternFill patternType="solid"><fgColor rgb="FFFFFFFF"/></patternFill></fill></fills>
            <borders count="1"><border><bottom style="thin"><color rgb="FFFEFEFE"/></bottom></border></borders>
            <cellXfs count="1"><xf fontId="0" fillId="0" borderId="0"/></cellXfs>
        </styleSheet>"#.to_vec()),
    ]);
    let (_, rec) = run_with_patch("chk-contrast", &bundle, move |made| {
        made.outputs[1].bytes = white_on_white.clone();
    });
    assert!(
        matches!(rec.get("x.contrast"), Some(Finding::Faults(_))),
        "{rec:?}"
    );

    // 6. Palette check catches missing series palette, inverted cellXfs[0] polarity, and CVD collapse
    let bad_palette_zip = pack_stored_zip(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        ("xl/workbook.xml".to_owned(), br#"<workbook><sheets><sheet name="Summary" sheetId="1"/></sheets></workbook>"#.to_vec()),
        ("xl/worksheets/sheet1.xml".to_owned(), b"<worksheet/>".to_vec()),
        ("xl/styles.xml".to_owned(), br#"<styleSheet>
            <fonts count="1"><font><sz val="9.8"/><color rgb="FF0F172A"/><name val="Inter"/></font></fonts>
            <fills count="3">
              <fill><patternFill patternType="solid"><fgColor rgb="FF0B1120"/></patternFill></fill>
              <fill><patternFill patternType="solid"><fgColor rgb="FF0F766E"/></patternFill></fill>
              <fill><patternFill patternType="solid"><fgColor rgb="FF991B1B"/></patternFill></fill>
            </fills>
            <borders count="1"><border/></borders>
            <cellXfs count="1"><xf fontId="0" fillId="0" borderId="0"/></cellXfs>
        </styleSheet>"#.to_vec()),
    ]);
    let (_, rec) = run_with_patch("chk-pal", &bundle, move |made| {
        made.outputs[1].bytes = bad_palette_zip.clone();
    });
    assert!(
        matches!(rec.get("x.palette"), Some(Finding::Faults(f)) if f.iter().any(|x| x.note.contains("polarity")) && f.iter().any(|x| x.note.contains("palette"))),
        "{rec:?}"
    );

    // Colours the brand itself says alike are its choice: the workbook is made with them. That no
    // others end up alike is what `cgs-design` sees to.
    let mut alike = Map::new();
    alike.insert(
        "look".to_owned(),
        entry_from_toml(
            "cdsl",
            "alike",
            r##"
contract = 1
about = "Says two colours twice"
[fields]
palette = ["#B91C1C", "#B91C1D"]
success = "#B91C1C"
danger = "#B91C1D"
"##,
        ),
    );
    let alike = bundle_with_entries(alike);
    let mut alike_order = styled_order();
    alike_order.entries = BTreeMap::from([("look".to_owned(), "alike".to_owned())]);
    let alike_world = World::new("chk-alike");
    let alike_door = StaticDoor(serde_json::to_value(alike.value()).unwrap());
    let env = alike_world.env(&alike_order, &alike_door);
    let out = cgs::kit::run(&Excel::new(), &alike_order, &env).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);

    // Neutral default border (#64748B) satisfies mark-contrast-min = 3.0 cleanly
    let mut def_border_entries = Map::new();
    def_border_entries.insert(
        "graphic".to_owned(),
        entry_from_toml(
            "cdsg",
            "strict-mark",
            r##"
contract = 1
about = "Requires 3:1 mark contrast against neutral default border"
[fields]
mark-contrast-min = 3.0
"##,
        ),
    );
    let def_border_bundle = bundle_with_entries(def_border_entries);
    let mut def_ord = styled_order();
    def_ord.entries = BTreeMap::from([("graphic".to_owned(), "strict-mark".to_owned())]);
    let world_def = World::new("chk-default-border");
    let door_def = StaticDoor(serde_json::to_value(def_border_bundle.value()).unwrap());
    let out_def =
        cgs::kit::run(&Excel::new(), &def_ord, &world_def.env(&def_ord, &door_def)).unwrap();
    assert_eq!(out_def.state, OrderState::Made, "{:?}", out_def.reasons);

    // 7. Wrong weight-body (<b/> on cellXfs[0] font when weight-body=400) & missing display bold fail x.typography
    let bad_typo_zip = pack_stored_zip(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        (
            "xl/workbook.xml".to_owned(),
            br#"<workbook><sheets><sheet name="Summary" sheetId="1"/></sheets></workbook>"#
                .to_vec(),
        ),
        (
            "xl/worksheets/sheet1.xml".to_owned(),
            b"<worksheet/>".to_vec(),
        ),
        (
            "xl/styles.xml".to_owned(),
            br#"<styleSheet>
            <fonts count="2">
              <font><b/><sz val="12"/><color rgb="FF0F172A"/><name val="Inter"/></font>
              <font><sz val="12"/><color rgb="FFFFFFFF"/><name val="Inter"/></font>
            </fonts>
            <fills count="2">
              <fill><patternFill patternType="solid"><fgColor rgb="FFFFFFFF"/></patternFill></fill>
              <fill><patternFill patternType="solid"><fgColor rgb="FF1D4ED8"/></patternFill></fill>
            </fills>
            <borders count="1"><border/></borders>
            <cellXfs count="2">
              <xf fontId="0" fillId="0" borderId="0"/>
              <xf fontId="1" fillId="1" borderId="0"/>
            </cellXfs>
        </styleSheet>"#
                .to_vec(),
        ),
    ]);
    let (_, rec) = run_with_patch("chk-typo", &bundle, move |made| {
        made.outputs[1].bytes = bad_typo_zip.clone();
    });
    assert!(
        matches!(rec.get("x.typography"), Some(Finding::Faults(f)) if f.iter().any(|x| x.note.contains("weight-body")) && f.iter().any(|x| x.note.contains("weight-display"))),
        "{rec:?}"
    );

    // 8. Missing brand text fails x.brand_text
    let no_brand_zip = pack_stored_zip(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec()),
        (
            "xl/workbook.xml".to_owned(),
            b"<workbook><sheets><sheet name=\"Summary\" sheetId=\"1\"/></sheets></workbook>"
                .to_vec(),
        ),
        (
            "xl/worksheets/sheet1.xml".to_owned(),
            b"<worksheet/>".to_vec(),
        ),
        (
            "docProps/core.xml".to_owned(),
            b"<coreProperties><title>Other</title></coreProperties>".to_vec(),
        ),
    ]);
    let (_, rec) = run_with_patch("chk-brand", &bundle, move |made| {
        made.outputs[1].bytes = no_brand_zip.clone();
    });
    assert!(matches!(rec.get("x.brand_text"), Some(Finding::Faults(_))));

    // 9. Rough chart in finished order fails x.charts
    let (_, rec) = run_with_patch("chk-charts", &bundle, |made| {
        made.settings.insert(
            "charts".to_owned(),
            json!([{
                "role": "c1",
                "sheet": "Summary",
                "work": "c1-work",
                "version": 1,
                "rough": true,
                "mediaType": "image/svg+xml",
                "assetPath": "assets/c1.svg",
                "anchorRange": "A1:B3"
            }]),
        );
    });
    assert!(matches!(rec.get("x.charts"), Some(Finding::Faults(_))));
}

#[test]
fn deflated_xlsx_returns_unproven_never_pass_for_bounds_and_formulas() {
    use std::io::Write as _;
    use zip::CompressionMethod;
    use zip::write::{SimpleFileOptions, ZipWriter};

    let pack_real_deflate = |entries: &[(&str, &[u8])]| -> Vec<u8> {
        let mut cur = std::io::Cursor::new(Vec::new());
        {
            let mut w = ZipWriter::new(&mut cur);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            for &(name, data) in entries {
                w.start_file(name, opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        cur.into_inner()
    };

    // 1. Corrupt Deflate payload (uncompressed XML bytes tagged method 8) -> Faults (never Unproven/Pass).
    let corrupt_deflate = pack_zip_with_methods(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec(), 0),
        (
            "xl/workbook.xml".to_owned(),
            br#"<workbook><sheets><sheet name="Dup" sheetId="1"/><sheet name="dup" sheetId="2"/></sheets></workbook>"#.to_vec(),
            8,
        ),
        (
            "xl/worksheets/sheet1.xml".to_owned(),
            b"<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>#REF!</v></c></row></sheetData></worksheet>".to_vec(),
            8,
        ),
    ]);

    let world = World::new("chk-corrupt-deflate");
    let bundle = styled_bundle("Harbor");
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());
    let order = styled_order();
    let log = Arc::new(Mutex::new(BTreeMap::new()));
    let patch_gen = PatchGen {
        inner: Excel::new(),
        patch: Box::new(move |made| {
            made.outputs[1].bytes = corrupt_deflate.clone();
        }),
        log: Arc::clone(&log),
    };
    let _ = cgs::kit::run(&patch_gen, &order, &world.env(&order, &door)).unwrap();
    let rec = log.lock().unwrap().clone();
    assert!(
        matches!(rec.get("x.format"), Some(Finding::Faults(_))),
        "corrupt Deflate must fault x.format, got {:?}",
        rec.get("x.format")
    );
    assert!(
        matches!(rec.get("x.bounds"), Some(Finding::Faults(_))),
        "corrupt Deflate must fault x.bounds, got {:?}",
        rec.get("x.bounds")
    );
    assert!(
        matches!(rec.get("x.formulas"), Some(Finding::Faults(_))),
        "corrupt Deflate must fault x.formulas, got {:?}",
        rec.get("x.formulas")
    );

    // 2. Real Deflate-compressed defective workbook -> x.bounds and x.formulas detect defects & Fault.
    let bad_deflated = pack_real_deflate(&[
        ("[Content_Types].xml", b"<Types/>"),
        ("xl/_rels/workbook.xml.rels", b"<Relationships/>"),
        (
            "xl/workbook.xml",
            br#"<workbook><sheets><sheet name="Dup" sheetId="1"/><sheet name="dup" sheetId="2"/></sheets></workbook>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            b"<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>#REF!</v></c></row></sheetData></worksheet>",
        ),
    ]);
    let world_bd = World::new("chk-real-deflate-bad");
    let log_bd = Arc::new(Mutex::new(BTreeMap::new()));
    let pg_bd = PatchGen {
        inner: Excel::new(),
        patch: Box::new(move |made| {
            made.outputs[1].bytes = bad_deflated.clone();
        }),
        log: Arc::clone(&log_bd),
    };
    let _ = cgs::kit::run(&pg_bd, &order, &world_bd.env(&order, &door)).unwrap();
    let rec_bd = log_bd.lock().unwrap().clone();
    assert!(matches!(rec_bd.get("x.bounds"), Some(Finding::Faults(_))));
    assert!(matches!(rec_bd.get("x.formulas"), Some(Finding::Faults(_))));

    // 3. Genuine unsupported compression method (method 99) -> Unproven (never Pass).
    let unsupported = pack_zip_with_methods(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec(), 0),
        (
            "xl/workbook.xml".to_owned(),
            br#"<workbook><sheets><sheet name="Dup" sheetId="1"/><sheet name="dup" sheetId="2"/></sheets></workbook>"#.to_vec(),
            99,
        ),
        (
            "xl/worksheets/sheet1.xml".to_owned(),
            b"<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>#REF!</v></c></row></sheetData></worksheet>".to_vec(),
            99,
        ),
    ]);
    let world_un = World::new("chk-unsupported-comp");
    let log_un = Arc::new(Mutex::new(BTreeMap::new()));
    let pg_un = PatchGen {
        inner: Excel::new(),
        patch: Box::new(move |made| {
            made.outputs[1].bytes = unsupported.clone();
        }),
        log: Arc::clone(&log_un),
    };
    let _ = cgs::kit::run(&pg_un, &order, &world_un.env(&order, &door)).unwrap();
    let rec_un = log_un.lock().unwrap().clone();
    assert!(
        matches!(rec_un.get("x.bounds"), Some(Finding::Unproven { .. })),
        "unsupported compression must return Unproven for x.bounds, got {:?}",
        rec_un.get("x.bounds")
    );
    assert!(
        matches!(rec_un.get("x.formulas"), Some(Finding::Unproven { .. })),
        "unsupported compression must return Unproven for x.formulas, got {:?}",
        rec_un.get("x.formulas")
    );

    // Partial unsupported compression: core.xml uncompressed (without slogan), sharedStrings.xml method 99
    // must return Unproven for x.brand_text rather than Faults.
    let partial_brand = pack_zip_with_methods(&[
        ("[Content_Types].xml".to_owned(), b"<Types/>".to_vec(), 0),
        (
            "xl/workbook.xml".to_owned(),
            br#"<workbook><sheets><sheet name="Summary" sheetId="1"/></sheets></workbook>"#
                .to_vec(),
            0,
        ),
        (
            "xl/worksheets/sheet1.xml".to_owned(),
            b"<worksheet><sheetData/></worksheet>".to_vec(),
            0,
        ),
        (
            "docProps/core.xml".to_owned(),
            b"<coreProperties><creator>Other</creator></coreProperties>".to_vec(),
            0,
        ),
        (
            "xl/sharedStrings.xml".to_owned(),
            b"<sst><si><t>Exact numbers</t></si></sst>".to_vec(),
            99,
        ),
    ]);
    let world_pb = World::new("chk-partial-brand");
    let log_pb = Arc::new(Mutex::new(BTreeMap::new()));
    let pg_pb = PatchGen {
        inner: Excel::new(),
        patch: Box::new(move |made| {
            made.outputs[1].bytes = partial_brand.clone();
        }),
        log: Arc::clone(&log_pb),
    };
    let _ = cgs::kit::run(&pg_pb, &order, &world_pb.env(&order, &door)).unwrap();
    let rec_pb = log_pb.lock().unwrap().clone();
    assert!(
        matches!(rec_pb.get("x.brand_text"), Some(Finding::Unproven { .. })),
        "partial unsupported compression must return Unproven for x.brand_text, got {:?}",
        rec_pb.get("x.brand_text")
    );

    // Prose mentioning "#DIV/0!" inside literal cell text (including multiline quoted CSV) must NOT trigger x.formulas false positive.
    let world_lit = World::new("chk-literal-err-text");
    let mut ord_lit = styled_order();
    ord_lit.brief = json!({
        "title": "Literal text test",
        "summary": "Check prose mentioning error tokens does not fail x.formulas",
        "tableFormat": "csv",
        "sheets": [{
            "id": "s1",
            "name": "Summary",
            "columns": [
                { "id": "item", "header": "Item", "kind": "text" },
                { "id": "val", "header": "Val", "kind": "number" }
            ],
            "rows": [
                { "item": "Note:\n#DIV/0!", "val": 100.0 }
            ]
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    })
    .as_object()
    .unwrap()
    .clone();
    let out_lit = cgs::kit::run(&Excel::new(), &ord_lit, &world_lit.env(&ord_lit, &door)).unwrap();
    assert_eq!(out_lit.state, OrderState::Made, "{:?}", out_lit.reasons);

    // Opaque solid fill in cellXfs[0] under brand.polarity = "substrate" fails x.palette.
    let mut sub_entries = Map::new();
    sub_entries.insert(
        "brand".to_owned(),
        entry_from_toml(
            "cdsb",
            "sub-brand",
            r##"
contract = 1
about = "Substrate polarity"
[fields]
polarity = "substrate"
"##,
        ),
    );
    let sub_bundle = bundle_with_entries(sub_entries);
    let mut sub_ord = styled_order();
    sub_ord.entries = BTreeMap::from([("brand".to_owned(), "sub-brand".to_owned())]);
    let world_sub = World::new("chk-substrate-opaque");
    let door_sub = StaticDoor(serde_json::to_value(sub_bundle.value()).unwrap());
    let out_sub =
        cgs::kit::run(&Excel::new(), &sub_ord, &world_sub.env(&sub_ord, &door_sub)).unwrap();
    assert_eq!(out_sub.state, OrderState::Abandoned);
    assert!(
        out_sub
            .reasons
            .iter()
            .any(|r| r.code == ReasonCode::Palette),
        "{:?}",
        out_sub.reasons
    );
}

#[test]
fn tone_check_measures_rendered_workbook_and_tables_keep_plain_numbers() {
    for (check_id, field) in [
        ("x.tone.language_tag", "language-tag"),
        ("x.tone.prefer_words", "prefer-words"),
        ("x.tone.heading_case", "heading-case"),
        ("x.tone.exclamation_marks", "exclamation-marks"),
        ("x.tone.emoji", "emoji"),
    ] {
        let tone_ans = checks::cdsq_answers(check_id);
        assert_eq!(tone_ans.len(), 1, "{check_id}: {tone_ans:?}");
        assert!(
            tone_ans
                .iter()
                .any(|a| a.category == "tone" && a.field == field),
            "missing cdsq answer for {check_id} -> tone.{field}: {tone_ans:?}"
        );
    }

    let mut entries = Map::new();
    entries.insert(
        "tone".to_owned(),
        entry_from_toml(
            "cdst",
            "house-tone",
            r##"
contract = 1
about = "Clean upper house tone"
[fields]
prefer-words = ["utilize -> use"]
heading-case = "upper"
exclamation-marks = "never"
emoji = "never"
"##,
        ),
    );
    entries.insert(
        "graphic".to_owned(),
        entry_from_toml(
            "cdsg",
            "grouped-gfx",
            r##"
contract = 1
about = "Grouped"
[fields]
number-format = "grouped"
"##,
        ),
    );
    let bundle = bundle_with_entries(entries);
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());

    for (fmt, check_plain) in [("csv", true), ("json", false)] {
        let ord: Order = serde_json::from_value(json!({
            "contract": 1,
            "order": OrderId::mint().unwrap(),
            "kind": KIND_SHEET,
            "entries": { "tone": "house-tone", "graphic": "grouped-gfx" },
            "brief": {
                "title": "Utilize quarterly ARR!",
                "summary": "Reconciles Revenue!C5 cleanly!",
                "tableFormat": fmt,
                "sheets": [{
                    "id": "rev",
                    "name": "Revenue",
                    "columns": [
                        { "id": "item", "header": "utilize metric", "kind": "text" },
                        { "id": "amt", "header": "VALUE", "kind": "number" }
                    ],
                    "rows": [
                        { "item": "Base", "amt": 28800.0 },
                        { "item": "Scaled", "amt": "=B2*1.107" }
                    ]
                }],
                "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
            },
            "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
        }))
        .unwrap();
        let world = World::new(&format!("tone-plain-{fmt}"));
        let log = Arc::new(Mutex::new(BTreeMap::new()));
        let patch_gen = PatchGen {
            inner: Excel::new(),
            patch: Box::new(|_| {}),
            log: Arc::clone(&log),
        };
        let out = cgs::kit::run(&patch_gen, &ord, &world.env(&ord, &door)).unwrap();
        assert_eq!(out.state, OrderState::Made, "{fmt}: {:?}", out.reasons);
        let rec_val = log.lock().unwrap();
        for check_id in [
            "x.tone.prefer_words",
            "x.tone.heading_case",
            "x.tone.exclamation_marks",
            "x.tone.emoji",
        ] {
            assert_eq!(
                rec_val.get(check_id),
                Some(&Finding::Pass),
                "{check_id}: {rec_val:?}"
            );
        }

        let info = cgs::store::Store::info(
            &world.store,
            out.creations[0].creation,
            cgs::store::VersionQuery::Latest,
        )
        .unwrap();
        let tbl_digest = &info
            .outputs
            .iter()
            .find(|o| o.role == "table")
            .unwrap()
            .descriptor
            .digest;
        let tbl_str = String::from_utf8(
            cgs::store::Store::read_blob(&world.store, tbl_digest, 0, None).unwrap(),
        )
        .unwrap();
        assert!(
            tbl_str.contains("28800")
                && tbl_str.contains("31881.6")
                && !tbl_str.contains("28,800")
                && !tbl_str.contains("31,881.6"),
            "{fmt} table must contain plain values 28800 and 31881.6, never grouped strings (plain={check_plain}):\n{tbl_str}"
        );
    }

    // Defect in workbook text (lowercase title / avoided word / prose !) fails x.tone!
    let ord_bad: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": { "tone": "house-tone" },
        "brief": {
            "title": "Clean report",
            "summary": "Clean note",
            "sheets": [{
                "id": "rev",
                "name": "Revenue",
                "columns": [{ "id": "item", "header": "ITEM", "kind": "text" }],
                "rows": [{ "item": "Ok" }]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let w_bad = World::new("tone-fail");
    let log_bad = Arc::new(Mutex::new(BTreeMap::new()));
    let gen_bad = PatchGen {
        inner: Excel::new(),
        patch: Box::new(|made| {
            let zip = pack_stored_zip(&[
                ("docProps/core.xml".to_owned(), br#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>utilize lowercase title!</dc:title></cp:coreProperties>"#.to_vec()),
                ("xl/workbook.xml".to_owned(), br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Revenue" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_vec()),
                ("xl/_rels/workbook.xml.rels".to_owned(), br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_vec()),
                ("xl/worksheets/sheet1.xml".to_owned(), br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>ITEM</t></is></c></row></sheetData></worksheet>"#.to_vec()),
                ("[Content_Types].xml".to_owned(), br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#.to_vec()),
            ]);
            made.outputs[1].bytes = zip;
        }),
        log: Arc::clone(&log_bad),
    };
    let out_bad = cgs::kit::run(&gen_bad, &ord_bad, &w_bad.env(&ord_bad, &door)).unwrap();
    assert_eq!(out_bad.state, OrderState::Abandoned);
    let bad_rec = log_bad.lock().unwrap();
    for check_id in [
        "x.tone.prefer_words",
        "x.tone.heading_case",
        "x.tone.exclamation_marks",
    ] {
        assert!(
            matches!(bad_rec.get(check_id), Some(Finding::Faults(_))),
            "{check_id}: {bad_rec:?}"
        );
    }
    assert_eq!(bad_rec.get("x.tone.emoji"), Some(&Finding::Pass));
}

#[test]
fn tone_split_language_override_less_far_model_headers_and_unreadable_xml() {
    // 1. Per-field tone checks: language-tag = "en-GB" is Unproven, other 4 return Pass.
    let mut entries = Map::new();
    entries.insert(
        "tone".to_owned(),
        entry_from_toml(
            "cdst",
            "full-uk",
            r##"
contract = 1
about = "UK upper house"
[fields]
language-tag = "en-GB"
prefer-words = ["utilize -> use"]
heading-case = "upper"
exclamation-marks = "never"
emoji = "never"
"##,
        ),
    );
    entries.insert(
        "graphic".to_owned(),
        entry_from_toml(
            "cdsg",
            "bad-opacity",
            r##"
contract = 1
about = "Invalid less_far fill-opacity must not fail kit run"
[fields]
fill-opacity = 150
"##,
        ),
    );
    let bundle = bundle_with_entries(entries);
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());

    // Include model with assumptions, checks, scenarios under heading-case = "upper" + fill-opacity = 150
    let ord: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": cgsx::brief::KIND_MODEL,
        "entries": { "tone": "full-uk", "graphic": "bad-opacity" },
        "brief": {
            "title": "Utilize quarterly forecast!",
            "summary": "Clean model summary!",
            "currency": "CHF",
            "assumptions": [
                { "id": "base", "label": "Starting base", "value": 100.0, "unit": "CHF", "note": "Ok" }
            ],
            "sheets": [{
                "id": "rev",
                "name": "Revenue",
                "columns": [
                    { "id": "yr", "header": "Year", "kind": "integer" },
                    { "id": "amt", "header": "utilize amount", "kind": "currency" }
                ],
                "rows": [{ "yr": 1, "amt": "=base" }]
            }],
            "scenarios": [
                { "name": "Upside", "overrides": { "base": 120.0 } }
            ],
            "checks": [
                { "id": "pos", "label": "Positive", "formula": "=Revenue!B2>0", "expect": "true" }
            ],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let world = World::new("tone-split-model");
    let log = Arc::new(Mutex::new(BTreeMap::new()));
    let patch_gen = PatchGen {
        inner: Excel::new(),
        patch: Box::new(|_| {}),
        log: Arc::clone(&log),
    };
    let out = cgs::kit::run(&patch_gen, &ord, &world.env(&ord, &door)).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
    assert!(
        out.not_followed
            .iter()
            .filter(|nf| nf.category == "graphic" && nf.field == "fill-opacity")
            .count()
            == 1,
        "fill-opacity should be reported once via less_far: {:?}",
        out.not_followed
    );
    let rec = log.lock().unwrap();
    assert!(
        matches!(
            rec.get("x.tone.language_tag"),
            Some(Finding::Unproven { .. })
        ),
        "{rec:?}"
    );
    for id in [
        "x.tone.prefer_words",
        "x.tone.heading_case",
        "x.tone.exclamation_marks",
        "x.tone.emoji",
    ] {
        assert_eq!(rec.get(id), Some(&Finding::Pass), "{id}: {rec:?}");
    }

    // 2. order.language overrides tone.language-tag -> language-tag in not_followed, not used_fields
    let ord_lang: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "language": "de-CH",
        "entries": { "tone": "full-uk" },
        "brief": {
            "title": "Override language",
            "summary": "Summary",
            "sheets": [{
                "id": "s1",
                "name": "Sheet1",
                "columns": [{ "id": "k", "header": "ITEM", "kind": "text" }],
                "rows": [{ "k": "Ok" }]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let w_lang = World::new("tone-lang-override");
    let log_lang = Arc::new(Mutex::new(BTreeMap::new()));
    let pg_lang = PatchGen {
        inner: Excel::new(),
        patch: Box::new(|_| {}),
        log: Arc::clone(&log_lang),
    };
    let out_lang = cgs::kit::run(&pg_lang, &ord_lang, &w_lang.env(&ord_lang, &door)).unwrap();
    assert_eq!(out_lang.state, OrderState::Made, "{:?}", out_lang.reasons);
    assert!(
        out_lang.not_followed.iter().any(|nf| {
            nf.category == "tone"
                && nf.field == "language-tag"
                && nf
                    .reason
                    .as_deref()
                    .is_some_and(|r| r.contains("order.language"))
        }),
        "expected tone.language-tag overridden by order.language in notFollowed: {:?}",
        out_lang.not_followed
    );
    assert!(
        matches!(
            log_lang.lock().unwrap().get("x.tone.language_tag"),
            Some(Finding::Unproven { .. })
        ),
        "clean de-CH text under order.language override must be Unproven: {:?}",
        log_lang.lock().unwrap()
    );

    let mut ord_lang_bad_val: serde_json::Value = serde_json::to_value(&ord_lang).unwrap();
    ord_lang_bad_val["order"] = json!(OrderId::mint().unwrap());
    ord_lang_bad_val["brief"]["summary"] = json!("Große Straße");
    ord_lang_bad_val["brief"]["sheets"][0]["rows"] = json!([{ "k": "Große Straße" }]);
    let ord_lang_bad: Order = serde_json::from_value(ord_lang_bad_val).unwrap();
    let w_lang_bad = World::new("tone-lang-override-fault");
    let log_lang_bad = Arc::new(Mutex::new(BTreeMap::new()));
    let pg_lang_bad = PatchGen {
        inner: Excel::new(),
        patch: Box::new(|_| {}),
        log: Arc::clone(&log_lang_bad),
    };
    let out_lang_bad = cgs::kit::run(
        &pg_lang_bad,
        &ord_lang_bad,
        &w_lang_bad.env(&ord_lang_bad, &door),
    )
    .unwrap();
    assert_eq!(out_lang_bad.state, OrderState::Abandoned);
    assert!(
        out_lang_bad
            .reasons
            .iter()
            .any(|r| r.code == ReasonCode::Language),
        "expected ReasonCode::Language for eszett under de-CH override: {:?}",
        out_lang_bad.reasons
    );
    assert!(
        matches!(
            log_lang_bad.lock().unwrap().get("x.tone.language_tag"),
            Some(Finding::Faults(_))
        ),
        "expected Faults on x.tone.language_tag for Große Straße under de-CH: {:?}",
        log_lang_bad.lock().unwrap()
    );

    // 3. Compressed core.xml (method 99) yields Unproven on x.tone.prefer_words instead of Pass.
    let mut comp_entries = Map::new();
    comp_entries.insert(
        "tone".to_owned(),
        entry_from_toml(
            "cdst",
            "tone-req",
            r##"
contract = 1
about = "Prefer words"
[fields]
prefer-words = ["utilize -> use"]
"##,
        ),
    );
    let comp_bundle = bundle_with_entries(comp_entries);
    let comp_door = StaticDoor(serde_json::to_value(comp_bundle.value()).unwrap());
    let comp_ord: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": { "tone": "tone-req" },
        "brief": {
            "title": "Clean",
            "summary": "Clean",
            "sheets": [{
                "id": "s1",
                "name": "Sheet1",
                "columns": [{ "id": "k", "header": "Item", "kind": "text" }],
                "rows": [{ "k": "Ok" }]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let w_comp = World::new("tone-comp-core");
    let log_comp = Arc::new(Mutex::new(BTreeMap::new()));
    let gen_comp = PatchGen {
        inner: Excel::new(),
        patch: Box::new(|made| {
            made.outputs[1].bytes = pack_zip_with_methods(&[
                ("docProps/core.xml".to_owned(), br#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>utilize</dc:title></cp:coreProperties>"#.to_vec(), 99),
                ("xl/workbook.xml".to_owned(), br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_vec(), 0),
                ("xl/_rels/workbook.xml.rels".to_owned(), br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_vec(), 0),
                ("xl/worksheets/sheet1.xml".to_owned(), br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c></row></sheetData></worksheet>"#.to_vec(), 0),
                ("[Content_Types].xml".to_owned(), br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#.to_vec(), 0),
            ]);
        }),
        log: Arc::clone(&log_comp),
    };
    let _ = cgs::kit::run(&gen_comp, &comp_ord, &w_comp.env(&comp_ord, &comp_door)).unwrap();
    assert!(
        matches!(
            log_comp.lock().unwrap().get("x.tone.prefer_words"),
            Some(Finding::Unproven { .. })
        ),
        "compressed core.xml must make x.tone.prefer_words Unproven, not Pass: {:?}",
        log_comp.lock().unwrap()
    );
}
