use std::collections::BTreeMap;
use std::io::Cursor;
use std::process::Command;
use std::sync::{Arc, Mutex};

use calamine::{Data, Reader as _, Xlsx, open_workbook_from_rs};
use cgs::Code;
use cgs::kit::{Check, Finding, Generator, Made, MadeOutput, Make};
use cgs::noun::{
    By, Declaration, Determinism, KindDecl, Mark, MarkDecl, MarkKind, MarkPosition, Order, OrderId,
    Pixels, Rights, Styles,
};
use cgs::parts::LocalParts;
use cgs::reason::ReasonCode;
use cgs::store::{OrderState, Store as _, VersionQuery};
use cgs::tools::{CliTools, LocalTools, ToolCatalog, ToolsPort as _};
use cgsx::brief::KIND_SHEET;
use cgsx::checks::{self, verify_workbook_against_plan, verify_workbook_with_formualizer};
use cgsx::generator::Excel;
use cgsx::plan::{PlannedSheet, ToolResult, WorkbookPlan};
use serde_json::{Map, Value, json};
use zip::ZipArchive;

use crate::common::{
    StaticDoor, World, build_stand_in_tool_output, bundle_with_entries, entry_from_toml,
    stand_in_facts_for, temp_dir, write_program,
};

fn real_xlsx_tools() -> CliTools {
    CliTools::new()
        .with_letter("x")
        .with_program("xlsxwriter", env!("CARGO_BIN_EXE_cgsx-xlsxwriter"))
}

fn real_tool_build(plan: &WorkbookPlan, work_dir: &std::path::Path) -> cgs::Result<Vec<u8>> {
    let tools = real_xlsx_tools();
    let val = serde_json::to_value(plan).unwrap();
    let built = tools.build_raw("xlsxwriter", None, &val, work_dir, None)?;
    let res: ToolResult = built.parse_result()?;
    built.read_file(&res.workbook_path)
}

fn minimal_valid_png() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0B, b'I', b'D', b'A', b'T', 0x78, 0x9C, 0x63, 0x60,
        0x00, 0x02, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00,
        b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
    ]
}

struct RecordingExcel {
    inner: Excel,
    findings: Arc<Mutex<BTreeMap<String, Finding>>>,
}

impl RecordingExcel {
    fn new() -> (Self, Arc<Mutex<BTreeMap<String, Finding>>>) {
        let log = Arc::new(Mutex::new(BTreeMap::new()));
        (
            Self {
                inner: Excel::new(),
                findings: Arc::clone(&log),
            },
            log,
        )
    }
}

impl Generator for RecordingExcel {
    fn declaration(&self) -> Declaration {
        self.inner.declaration()
    }
    fn corrects_itself(&self) -> bool {
        self.inner.corrects_itself()
    }
    fn uses(&self) -> cgs::Result<Option<cgs::descriptions::Uses>> {
        self.inner.uses()
    }
    fn tools(&self) -> cgs::Result<Option<ToolCatalog>> {
        self.inner.tools()
    }
    fn mistakes(&self) -> cgs::Result<Option<String>> {
        self.inner.mistakes()
    }
    fn checks(&self) -> Vec<Box<dyn Check>> {
        struct Rec(Box<dyn Check>, Arc<Mutex<BTreeMap<String, Finding>>>);
        impl Check for Rec {
            fn id(&self) -> &str {
                self.0.id()
            }
            fn code(&self) -> ReasonCode {
                self.0.code()
            }
            fn commit(&self) -> Option<String> {
                self.0.commit()
            }
            fn run(&self, made: &Made, make: &Make<'_>) -> Finding {
                let f = self.0.run(made, make);
                self.1
                    .lock()
                    .unwrap()
                    .insert(self.0.id().to_owned(), f.clone());
                f
            }
        }
        self.inner
            .checks()
            .into_iter()
            .map(|c| Box::new(Rec(c, Arc::clone(&self.findings))) as Box<dyn Check>)
            .collect()
    }
    fn assemble(&self, make: &Make<'_>) -> cgs::Result<Made> {
        self.inner.assemble(make)
    }
}

fn first_cell_xf(styles_xml: &str) -> &str {
    let after_xfs = styles_xml
        .split("<cellXfs")
        .nth(1)
        .expect("missing <cellXfs in styles.xml");
    let xf_start = after_xfs.find("<xf").expect("missing <xf in cellXfs");
    let xf_rest = &after_xfs[xf_start..];
    let xf_end = xf_rest.find('>').expect("unterminated <xf");
    &xf_rest[..=xf_end]
}

fn assert_all_checks_pass(log: &Arc<Mutex<BTreeMap<String, Finding>>>, ctx: &str) {
    let rec = log.lock().unwrap();
    assert_eq!(rec.len(), checks::CHECKS.len(), "{ctx}: {rec:?}");
    for &(id, _) in &checks::CHECKS {
        assert_eq!(
            rec.get(id),
            Some(&Finding::Pass),
            "{ctx}: check {id} did not return Pass: {:?}",
            rec.get(id)
        );
    }
}

fn styled_bundle() -> cgs::door::Bundle {
    let mut entries = Map::new();
    entries.insert(
        "brand".to_owned(),
        entry_from_toml(
            "cdsb",
            "harbor",
            r##"
contract = 1
about = "Harbor Ledger"
[fields]
display-name = "Harbor & Co"
slogan = "Numbers checked twice"
short-name = "CL"
"##,
        ),
    );
    entries.insert(
        "look".to_owned(),
        entry_from_toml(
            "cdsl",
            "ledger-light",
            r##"
contract = 1
about = "Ledger Light"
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
palette = ["#1E3A8A", "#0EA5E9", "#FBBF24"]
info = "#0369A1"
success = "#0F766E"
warning = "#B45309"
danger = "#991B1B"
contrast-min = 4.5
display-face = ["Inter"]
body-face = ["Inter"]
mono-face = ["JetBrains Mono"]
type-base = 13
type-ratio = 1.25
weight-display = 700
weight-body = 400
line-height = 1.4
line-height-display = 1.2
border-width = 1
border-style = "solid"
space-base = 8
"##,
        ),
    );
    entries.insert(
        "graphic".to_owned(),
        entry_from_toml(
            "cdsg",
            "ledger-gfx",
            r##"
contract = 1
about = "Ledger Graphic"
[fields]
mark-contrast-min = 3.0
title-align = "left"
source-line = "footer-split"
number-format = "grouped"
gridlines = "value-axis"
"##,
        ),
    );
    bundle_with_entries(entries)
}

fn read_zip_entry(bytes: &[u8], name: &str) -> Option<String> {
    let mut arch = ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut file = arch.by_name(name).ok()?;
    let mut s = String::new();
    std::io::Read::read_to_string(&mut file, &mut s).ok()?;
    Some(s)
}

#[test]
fn sibling_engine_runs_when_env_unset_for_sheet_and_model() {
    let dir = temp_dir("xlsx-sibling");
    let cgsx_bin = env!("CARGO_BIN_EXE_cgsx");
    let door_path = dir.join("door.json");
    std::fs::write(
        &door_path,
        serde_json::to_vec(styled_bundle().value()).unwrap(),
    )
    .unwrap();

    let dummy_chart = dir.join("dummy-chart");
    let chart_decl = serde_json::to_string(&Declaration {
        contract: cgs::CONTRACT,
        letter: "g".to_owned(),
        version: "0.1.0".to_owned(),
        kinds: vec![KindDecl {
            kind: "graphic.chart".to_owned(),
            brief: json!({ "type": "object" }),
            styles: Styles::none(),
            presets: BTreeMap::new(),
            determinism: Determinism::Repeatable,
            needs: Vec::new(),
            marks: Vec::new(),
            rough: true,
        }],
        checks: Vec::new(),
    })
    .unwrap();
    write_program(
        &dummy_chart,
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n  declaration) printf '%s\\n' '{}' ;;\n  *) exit 0 ;;\nesac\n",
            chart_decl.replace('\'', "'\\''")
        ),
    );
    let chart_store = dir.join("chart-store");
    std::fs::create_dir_all(&chart_store).unwrap();
    let routes_path = dir.join("routes.json");
    std::fs::write(
        &routes_path,
        serde_json::to_vec(&json!([{
            "kind": "graphic.chart",
            "program": dummy_chart,
            "store": chart_store
        }]))
        .unwrap(),
    )
    .unwrap();

    for (idx, order_file) in [
        "orders/01-quarterly-revenue-sheet.json",
        "orders/09-loan-amortization-model.json",
    ]
    .iter()
    .enumerate()
    {
        let store = dir.join(format!("store-{idx}"));
        let run = Command::new(cgsx_bin)
            .env_remove("CGSX_ENGINE")
            .env_remove("CGSX_TOOL_XLSXWRITER")
            .args([
                "run",
                "--order",
                order_file,
                "--store",
                store.to_str().unwrap(),
                "--door",
                door_path.to_str().unwrap(),
                "--routes",
                routes_path.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "cgsx run failed on {order_file} (code {:?})\nstdout:\n{}\nstderr:\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        let res_json: Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(res_json["state"], "made", "{order_file}: {res_json:#?}");
    }
}

#[test]
fn real_sheet_and_model_roundtrip_via_calamine_and_formualizer() {
    let tools = real_xlsx_tools();
    let facts = tools.facts_raw("xlsxwriter", None).unwrap();
    assert_eq!(facts.name, "xlsxwriter");
    assert_eq!(facts.extra["format"], "ooxml-xlsx");

    let door = StaticDoor(serde_json::to_value(styled_bundle().value()).unwrap());

    // 1. table.sheet order -> store -> all checks Pass + currency numFmt CHF + calamine & formualizer
    let sheet_order: Order =
        serde_json::from_slice(&std::fs::read("orders/01-quarterly-revenue-sheet.json").unwrap())
            .unwrap();
    let w1 = World::new("xlsx-real-sheet");
    let (gen1, log1) = RecordingExcel::new();
    let mut env1 = w1.env(&sheet_order, &door);
    env1.tools = Some(&tools);
    let out1 = cgs::kit::run(&gen1, &sheet_order, &env1).unwrap();
    assert_eq!(out1.state, OrderState::Made, "{:?}", out1.reasons);
    assert_all_checks_pass(&log1, "01-quarterly-revenue-sheet");

    let created1 = out1.creations[0];
    let info1 = w1
        .store
        .info(created1.creation, VersionQuery::Version(created1.version))
        .unwrap();
    let wb1_digest = &info1
        .outputs
        .iter()
        .find(|o| o.role == "workbook")
        .unwrap()
        .descriptor
        .digest;
    let wb1 = w1.store.read_blob(wb1_digest, 0, None).unwrap();
    let styles1 = read_zip_entry(&wb1, "xl/styles.xml").unwrap();
    assert!(
        styles1.contains("CHF") && styles1.contains("#,##0.00"),
        "expected CHF currency numFmt in xl/styles.xml:\n{styles1}"
    );
    let mut cal1: Xlsx<Cursor<Vec<u8>>> = open_workbook_from_rs(Cursor::new(wb1.clone())).unwrap();
    assert_eq!(cal1.sheet_names(), &["Revenue"]);
    let rev = cal1.worksheet_range("Revenue").unwrap();
    assert_eq!(
        rev.get_value((0, 0)),
        Some(&Data::String("Region".to_owned()))
    );
    assert_eq!(
        rev.get_value((4, 0)),
        Some(&Data::String("Total".to_owned()))
    );
    assert_eq!(rev.get_value((4, 1)), Some(&Data::Float(232000.0)));
    assert_eq!(rev.get_value((4, 5)), Some(&Data::Float(1078500.0)));

    let rep1 = verify_workbook_with_formualizer(&wb1).unwrap();
    assert!(rep1.checked_formulas >= 6, "{}", rep1.checked_formulas);
    assert!(rep1.mismatches.is_empty(), "{:?}", rep1.mismatches);
    assert!(rep1.unsupported.is_empty(), "{:?}", rep1.unsupported);

    // 2. table.model order 09 (EUR) -> store -> all 9 checks Pass (even with only passing checks)
    let model_order: Order =
        serde_json::from_slice(&std::fs::read("orders/09-loan-amortization-model.json").unwrap())
            .unwrap();
    let w2 = World::new("xlsx-real-model");
    let (gen2, log2) = RecordingExcel::new();
    let mut env2 = w2.env(&model_order, &door);
    env2.tools = Some(&tools);
    let out2 = cgs::kit::run(&gen2, &model_order, &env2).unwrap();
    assert_eq!(out2.state, OrderState::Made, "{:?}", out2.reasons);
    assert_all_checks_pass(&log2, "09-loan-amortization-model");

    let created2 = out2.creations[0];
    let info2 = w2
        .store
        .info(created2.creation, VersionQuery::Version(created2.version))
        .unwrap();
    let wb2_digest = &info2
        .outputs
        .iter()
        .find(|o| o.role == "workbook")
        .unwrap()
        .descriptor
        .digest;
    let wb2 = w2.store.read_blob(wb2_digest, 0, None).unwrap();
    let styles2 = read_zip_entry(&wb2, "xl/styles.xml").unwrap();
    assert!(
        styles2.contains("€#,##0.00"),
        "expected EUR currency numFmt in xl/styles.xml:\n{styles2}"
    );
    let mut cal2: Xlsx<Cursor<Vec<u8>>> = open_workbook_from_rs(Cursor::new(wb2.clone())).unwrap();
    assert_eq!(
        cal2.sheet_names(),
        &["Assumptions", "DebtService", "Checks", "Scenarios"]
    );
    let ds = cal2.worksheet_range("DebtService").unwrap();
    let Data::Float(monthly) = ds.get_value((1, 1)).cloned().unwrap() else {
        panic!("expected float PMT in DebtService!B2");
    };
    assert!((monthly - 2590.96).abs() < 0.05, "got {monthly}");
    let chk = cal2.worksheet_range("Checks").unwrap();
    assert_eq!(
        chk.get_value((1, 4)),
        Some(&Data::String("PASS".to_owned()))
    );

    let rep2 = verify_workbook_with_formualizer(&wb2).unwrap();
    assert!(rep2.checked_formulas >= 5, "{}", rep2.checked_formulas);
    assert!(rep2.mismatches.is_empty(), "{:?}", rep2.mismatches);
    assert!(rep2.unsupported.is_empty(), "{:?}", rep2.unsupported);

    // 3. table.model order 08 (NPV/IRR) -> Number precision `#,##0.00##` reached + all checks Pass
    let irr_order: Order =
        serde_json::from_slice(&std::fs::read("orders/08-project-npv-irr-model.json").unwrap())
            .unwrap();
    let w3 = World::new("xlsx-real-irr");
    let (gen3, log3) = RecordingExcel::new();
    let mut env3 = w3.env(&irr_order, &door);
    env3.tools = Some(&tools);
    let out3 = cgs::kit::run(&gen3, &irr_order, &env3).unwrap();
    assert_eq!(out3.state, OrderState::Made, "{:?}", out3.reasons);
    assert_all_checks_pass(&log3, "08-project-npv-irr-model");
    let created3 = out3.creations[0];
    let info3 = w3
        .store
        .info(created3.creation, VersionQuery::Version(created3.version))
        .unwrap();
    let wb3 = w3
        .store
        .read_blob(
            &info3
                .outputs
                .iter()
                .find(|o| o.role == "workbook")
                .unwrap()
                .descriptor
                .digest,
            0,
            None,
        )
        .unwrap();
    let styles3 = read_zip_entry(&wb3, "xl/styles.xml").unwrap();
    assert!(
        styles3.contains("#,##0.00##"),
        "expected #,##0.00## precision numFmt for Number column in 08-project-npv-irr-model:\n{styles3}"
    );

    // 4. verify_workbook_against_plan catches corrupt literal (25000 vs 250000 in Assumptions!C2)
    // and missing formulas even if workbook XML & formualizer are internally consistent!
    let mut wrong_sheets: Vec<PlannedSheet> = vec![serde_json::from_value(json!({
        "id": "assumptions",
        "name": "Assumptions",
        "freezeRow": 1,
        "freezeCol": 1,
        "columns": [
            { "id": "id", "header": "Driver ID", "kind": "text" },
            { "id": "label", "header": "Assumption", "kind": "text" },
            { "id": "value", "header": "Value", "kind": "number" }
        ],
        "dataRange": "A1:C2",
        "cells": [
            { "row": 1, "col": 1, "a1": "A1", "value": { "type": "text", "value": "Driver ID" }, "display": "Driver ID", "isHeader": true, "isTotal": false },
            { "row": 1, "col": 2, "a1": "B1", "value": { "type": "text", "value": "Assumption" }, "display": "Assumption", "isHeader": true, "isTotal": false },
            { "row": 1, "col": 3, "a1": "C1", "value": { "type": "text", "value": "Value" }, "display": "Value", "isHeader": true, "isTotal": false },
            { "row": 2, "col": 1, "a1": "A2", "value": { "type": "text", "value": "principal" }, "display": "principal", "isHeader": false, "isTotal": false },
            { "row": 2, "col": 2, "a1": "B2", "value": { "type": "text", "value": "Loan principal" }, "display": "Loan principal", "isHeader": false, "isTotal": false },
            { "row": 2, "col": 3, "a1": "C2", "value": { "type": "number", "value": 25000.0 }, "display": "25,000", "isHeader": false, "isTotal": false }
        ],
        "namedRanges": []
    }))
    .unwrap()];
    wrong_sheets[0].cells.push(serde_json::from_value(json!({
        "row": 2, "col": 4, "a1": "D2", "formula": "=C2*2", "value": { "type": "number", "value": 50000.0 }, "display": "50,000", "isHeader": false, "isTotal": false
    })).unwrap());
    let cmp_rep = verify_workbook_against_plan(&wb2, Some(&wrong_sheets)).unwrap();
    assert!(
        cmp_rep
            .mismatches
            .iter()
            .any(|m| m.contains("Assumptions!C2")),
        "expected literal value mismatch caught against plan: {cmp_rep:?}"
    );
    assert!(
        cmp_rep
            .mismatches
            .iter()
            .any(|m| m.contains("Assumptions!D2")),
        "expected dropped formula mismatch caught against plan: {cmp_rep:?}"
    );
}

#[test]
fn real_xlsxwriter_all_style_variants_pass_every_check() {
    let base_order: Order =
        serde_json::from_slice(&std::fs::read("orders/01-quarterly-revenue-sheet.json").unwrap())
            .unwrap();

    let make_variant_bundle = |brand_extra: &str, look_extra: &str, gfx_extra: &str| {
        let mut entries = Map::new();
        entries.insert(
            "brand".to_owned(),
            entry_from_toml(
                "cdsb",
                "harbor",
                &format!(
                    r##"
contract = 1
about = "Harbor"
[fields]
display-name = "Harbor"
{brand_extra}
"##
                ),
            ),
        );
        entries.insert(
            "look".to_owned(),
            entry_from_toml(
                "cdsl",
                "variant-look",
                &format!(
                    r##"
contract = 1
about = "Variant look"
[fields]
{look_extra}
surface = "#F8FAFC"
surface-alt = "#F1F5F9"
ink = "#0F172A"
ink-muted = "#475569"
accent = "#1D4ED8"
accent-ink = "#FFFFFF"
border = "#64748B"
palette = ["#1E3A8A", "#0EA5E9"]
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
"##
                ),
            ),
        );
        entries.insert(
            "graphic".to_owned(),
            entry_from_toml(
                "cdsg",
                "variant-gfx",
                &format!(
                    r##"
contract = 1
about = "Variant gfx"
[fields]
mark-contrast-min = 3.0
{gfx_extra}
"##
                ),
            ),
        );
        bundle_with_entries(entries)
    };

    let real_tools = real_xlsx_tools();
    for (label, brand_extra, look_extra, gfx_extra) in [
        (
            "two-tone",
            "",
            "polarity = \"light\"\nground = \"#FFFFFF\"",
            "colour-strategy = \"two-tone\"",
        ),
        (
            "monochrome",
            "",
            "polarity = \"light\"\nground = \"#FFFFFF\"",
            "colour-strategy = \"monochrome\"",
        ),
        (
            "look-surface",
            "",
            "polarity = \"light\"\nground = \"#FFFFFF\"",
            "canvas-ground = \"look-surface\"",
        ),
        (
            "substrate",
            "polarity = \"substrate\"",
            "ground = \"#FFFFFF\"",
            "colour-strategy = \"accent-highlight\"",
        ),
    ] {
        let mut ord = base_order.clone();
        ord.entries = BTreeMap::from([
            ("brand".to_owned(), "harbor".to_owned()),
            ("look".to_owned(), "variant-look".to_owned()),
            ("graphic".to_owned(), "variant-gfx".to_owned()),
        ]);
        let bundle = make_variant_bundle(brand_extra, look_extra, gfx_extra);
        let world = World::new(&format!("variant-{label}"));
        let (rec_gen, log) = RecordingExcel::new();
        let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());
        let mut env = world.env(&ord, &door);
        env.tools = Some(&real_tools);
        let out = cgs::kit::run(&rec_gen, &ord, &env).unwrap();
        assert!(
            out.not_followed.is_empty(),
            "{label}: unexpected not_followed: {:?}",
            out.not_followed
        );
        if label == "substrate" {
            let rec = log.lock().unwrap();
            assert_eq!(rec.len(), checks::CHECKS.len(), "{label}: {rec:?}");
            assert_eq!(rec.get("x.palette"), Some(&Finding::Pass), "{rec:?}");
            assert!(
                matches!(rec.get("x.contrast"), Some(Finding::Unproven { .. })),
                "substrate without solid border fill should yield Unproven for mark-contrast-min: {:?}",
                rec.get("x.contrast")
            );
            for &(id, _) in &checks::CHECKS {
                if !matches!(id, "x.contrast") {
                    assert_eq!(rec.get(id), Some(&Finding::Pass), "{label} {id}: {rec:?}");
                }
            }
            drop(rec);
            assert_eq!(out.state, OrderState::Made, "{label}: {:?}", out.reasons);
            let created = out.creations[0];
            let info = world
                .store
                .info(created.creation, VersionQuery::Version(created.version))
                .unwrap();
            let wb_digest = &info
                .outputs
                .iter()
                .find(|o| o.role == "workbook")
                .unwrap()
                .descriptor
                .digest;
            let wb = world.store.read_blob(wb_digest, 0, None).unwrap();
            let styles = read_zip_entry(&wb, "xl/styles.xml").unwrap();
            assert!(
                first_cell_xf(&styles).contains("fillId=\"0\""),
                "substrate cellXfs[0] must have no solid fill (fillId=0): {}",
                first_cell_xf(&styles)
            );
        } else {
            assert_eq!(out.state, OrderState::Made, "{label}: {:?}", out.reasons);
            assert_all_checks_pass(&log, label);
        }
    }

    let mut model_order: Order =
        serde_json::from_slice(&std::fs::read("orders/09-loan-amortization-model.json").unwrap())
            .unwrap();
    model_order.entries = BTreeMap::from([
        ("brand".to_owned(), "harbor".to_owned()),
        ("look".to_owned(), "variant-look".to_owned()),
        ("graphic".to_owned(), "variant-gfx".to_owned()),
    ]);
    let model_bundle = make_variant_bundle(
        "",
        "polarity = \"light\"\nground = \"#FFFFFF\"",
        "colour-strategy = \"two-tone\"",
    );
    let w_model = World::new("variant-model-two-tone");
    let (rec_model, log_model) = RecordingExcel::new();
    let door_model = StaticDoor(serde_json::to_value(model_bundle.value()).unwrap());
    let mut env_model = w_model.env(&model_order, &door_model);
    env_model.tools = Some(&real_tools);
    let out_model = cgs::kit::run(&rec_model, &model_order, &env_model).unwrap();
    assert!(
        out_model.not_followed.is_empty(),
        "model-two-tone: unexpected not_followed: {:?}",
        out_model.not_followed
    );
    assert_eq!(
        out_model.state,
        OrderState::Made,
        "model-two-tone: {:?}",
        out_model.reasons
    );
    assert_all_checks_pass(&log_model, "09-loan-amortization-model-two-tone");
}

#[test]
fn real_xlsxwriter_is_deterministic_across_paths() {
    let dir_a = temp_dir("xlsx-det-a");
    let dir_b = temp_dir("xlsx-det-b");
    let tmp_parent = dir_a.parent().unwrap().to_str().unwrap().to_owned();
    std::fs::create_dir_all(dir_a.join("assets")).unwrap();
    std::fs::create_dir_all(dir_b.join("assets")).unwrap();
    std::fs::write(dir_a.join("assets/chart.png"), minimal_valid_png()).unwrap();
    std::fs::write(dir_b.join("assets/chart.png"), minimal_valid_png()).unwrap();

    let mut plan = base_test_plan();
    plan.charts = vec![
        serde_json::from_value(json!({
            "role": "c1",
            "sheet": "MainSheet",
            "work": "w1",
            "version": 1,
            "rough": false,
            "mediaType": "image/png",
            "assetPath": "assets/chart.png",
            "anchorRange": "A1:B2",
            "canvas": { "id": "canvas", "kind": "place", "position": [0, 0, 120, 80] }
        }))
        .unwrap(),
    ];

    let bytes_a = real_tool_build(&plan, &dir_a).unwrap();
    let bytes_b = real_tool_build(&plan, &dir_b).unwrap();
    assert_eq!(
        bytes_a, bytes_b,
        "identical plan + chart PNG built across distinct dirs must be byte-identical"
    );

    let mut arch = ZipArchive::new(Cursor::new(bytes_a)).unwrap();
    let dir_a_str = dir_a.to_str().unwrap();
    let dir_b_str = dir_b.to_str().unwrap();
    for i in 0..arch.len() {
        let mut f = arch.by_index(i).unwrap();
        let name = f.name().unwrap().into_owned();
        let dt = f.last_modified().unwrap();
        assert_eq!(
            (dt.year(), dt.month(), dt.day()),
            (1980, 1, 1),
            "entry {name} had non-default timestamp"
        );
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut bytes).unwrap();
        let lossy = String::from_utf8_lossy(&bytes);
        assert!(!lossy.contains(dir_a_str), "{name} leaked dir_a path");
        assert!(!lossy.contains(dir_b_str), "{name} leaked dir_b path");
        assert!(
            !lossy.contains(&tmp_parent),
            "{name} leaked CARGO_TARGET_TMPDIR"
        );
    }
}

fn base_test_plan() -> WorkbookPlan {
    let look_json = json!({
        "brand": null,
        "character": ["neutral"],
        "signature": null,
        "never": [],
        "polarity": "light",
        "ground": "#FFFFFF",
        "surface": "#F8FAFC",
        "surfaceAlt": "#F1F5F9",
        "ink": "#0F172A",
        "inkMuted": "#475569",
        "accent": "#1D4ED8",
        "accentInk": "#FFFFFF",
        "border": "#64748B",
        "palette": ["#1E3A8A"],
        "info": "#0369A1",
        "success": "#0F766E",
        "warning": "#B45309",
        "danger": "#991B1B",
        "contrastMin": 4.5,
        "displayFace": ["Inter"],
        "bodyFace": ["IBM Plex Sans"],
        "monoFace": ["JetBrains Mono"],
        "typeBasePx": 13.0,
        "typeRatio": 1.25,
        "typeStepsPx": null,
        "weightDisplay": 700.0,
        "weightBody": 400.0,
        "lineHeight": 1.4,
        "lineHeightDisplay": 1.2,
        "borderWidthPx": 1.0,
        "borderStyle": "solid",
        "spaceBasePx": 8.0
    });
    let graphic_json = json!({
        "lookRef": null,
        "character": ["editorial"],
        "signature": null,
        "never": [],
        "colourStrategy": "accent-highlight",
        "polarity": null,
        "canvasGround": "look-ground",
        "markContrastMin": 3.0,
        "titleAlign": "left",
        "sourceLine": "footer-split",
        "numberFormat": "grouped",
        "gridlines": "value-axis",
        "strokeWidthPx": 1.5,
        "dashStyle": "solid",
        "fillOpacity": 100.0,
        "canvasWidthPx": 960,
        "aspect": "16:9",
        "paddingPx": 24.0,
        "elementGapPx": 16.0
    });
    let tone_json = json!({
        "entry": "house-tone",
        "character": ["factual"],
        "signature": "numbers first",
        "never": ["hype"],
        "languageTag": "en-GB",
        "preferWords": [{ "avoid": "sales", "prefer": "revenue" }],
        "headingCase": "sentence",
        "exclamationMarks": "never",
        "emoji": "never",
        "words": ["plain"]
    });
    let design_json = json!({
        "description": "test",
        "brand": {
            "character": ["factual"],
            "never": [],
            "palette": [],
            "displayFace": [],
            "bodyFace": [],
            "monoFace": [],
            "displayName": "Test House",
            "slogan": "Exact",
            "shortName": "TH"
        },
        "look": look_json,
        "graphic": graphic_json,
        "tone": tone_json,
        "entryWords": ["concise"],
        "layout": {
            "ground": "#FFFFFF",
            "titlePt": 15.2,
            "headerPt": 12.2,
            "bodyPt": 9.8,
            "orientation": "landscape"
        }
    });
    serde_json::from_value(json!({
        "contract": 1,
        "kind": KIND_SHEET,
        "rough": false,
        "title": "Field Verification",
        "summary": "Verify every WorkbookPlan field alters output",
        "currency": "USD",
        "tableFormat": "csv",
        "sheets": [{
            "id": "main",
            "name": "MainSheet",
            "purpose": "Primary revenue",
            "freezeRow": 1,
            "freezeCol": 1,
            "columns": [
                { "id": "item", "header": "Item", "kind": "text", "width": 18.0 },
                { "id": "rev", "header": "Revenue", "kind": "currency", "unit": "USD", "width": 20.0 }
            ],
            "dataRange": "A1:B3",
            "totalRange": null,
            "cells": [
                { "row": 1, "col": 1, "a1": "A1", "value": { "type": "text", "value": "Item" }, "display": "Item", "isHeader": true, "isTotal": false },
                { "row": 1, "col": 2, "a1": "B1", "value": { "type": "text", "value": "Revenue" }, "display": "Revenue", "isHeader": true, "isTotal": false },
                { "row": 2, "col": 1, "a1": "A2", "value": { "type": "text", "value": "Alpha" }, "display": "Alpha", "note": "Verified note", "isHeader": false, "isTotal": false },
                { "row": 2, "col": 2, "a1": "B2", "value": { "type": "number", "value": 1250.5 }, "display": "1,250.50", "isHeader": false, "isTotal": false },
                { "row": 3, "col": 1, "a1": "A3", "value": { "type": "text", "value": "Beta" }, "display": "Beta", "isHeader": false, "isTotal": false },
                { "row": 3, "col": 2, "a1": "B3", "value": { "type": "number", "value": 800.0 }, "display": "800.00", "isHeader": false, "isTotal": false }
            ],
            "namedRanges": [{ "name": "AlphaRev", "range": "B2", "words": "Alpha revenue anchor" }]
        }],
        "modelChecks": [],
        "charts": [],
        "design": design_json,
        "words": ["house words"],
        "inputs": [{ "role": "source", "mediaType": "text/csv", "path": "in/raw.csv", "digest": "sha256:abc" }]
    }))
    .unwrap()
}

#[test]
fn real_xlsxwriter_plan_fields_affect_output_and_charts_embed() {
    let mut base_plan = base_test_plan();
    base_plan.charts = vec![
        serde_json::from_value(json!({
            "role": "trend",
            "sheet": "MainSheet",
            "work": "chart-1",
            "version": 1,
            "rough": false,
            "mediaType": "image/png",
            "assetPath": "assets/trend.png",
            "anchorRange": "A1:B3",
            "canvas": { "id": "canvas", "kind": "place", "position": [0, 0, 120, 80] }
        }))
        .unwrap(),
        serde_json::from_value(json!({
            "role": "share",
            "sheet": "MainSheet",
            "work": "chart-2",
            "version": 1,
            "rough": false,
            "mediaType": "image/png",
            "assetPath": "assets/trend.png",
            "anchorRange": "A1:B3",
            "canvas": { "id": "canvas", "kind": "place", "position": [0, 0, 120, 80] }
        }))
        .unwrap(),
    ];

    let work = temp_dir("xlsx-fields-base");
    std::fs::create_dir_all(work.join("assets")).unwrap();
    std::fs::write(work.join("assets/trend.png"), minimal_valid_png()).unwrap();
    let base_bytes = real_tool_build(&base_plan, &work).unwrap();

    // Base invariants verified via calamine & OOXML XML:
    let cal: Xlsx<Cursor<Vec<u8>>> =
        open_workbook_from_rs(Cursor::new(base_bytes.clone())).unwrap();
    assert!(
        cal.defined_names()
            .iter()
            .any(|(n, f)| n == "AlphaRev" && f.contains("'MainSheet'!$B$2")),
        "{:?}",
        cal.defined_names()
    );
    let base_sheet = read_zip_entry(&base_bytes, "xl/worksheets/sheet1.xml").unwrap();
    let base_styles = read_zip_entry(&base_bytes, "xl/styles.xml").unwrap();
    let base_comments = read_zip_entry(&base_bytes, "xl/comments1.xml").unwrap();
    let base_drawing = read_zip_entry(&base_bytes, "xl/drawings/drawing1.xml").unwrap();
    assert!(base_sheet.contains("orientation=\"landscape\""));
    assert!(base_sheet.contains("<pane "));
    assert!(base_comments.contains("Verified note"));
    assert!(base_comments.contains("Unit: USD"));
    assert!(base_styles.contains("IBM Plex Sans"));
    assert!(base_styles.contains("$#,##0.00"));
    // Two stacked charts produce two drawing anchors separated cleanly without overlapping row 0..3.
    assert_eq!(
        base_drawing.matches("<xdr:from>").count(),
        2,
        "{base_drawing}"
    );

    // Single-field mutations (one field changed per assertion):
    let build_single = |label: &str, mutate: &dyn Fn(&mut WorkbookPlan)| -> Vec<u8> {
        let mut p = base_plan.clone();
        p.charts.clear();
        mutate(&mut p);
        let d = temp_dir(&format!("xlsx-mut-{label}"));
        real_tool_build(&p, &d).unwrap()
    };

    let wb_eur = build_single("currency", &|p| p.currency = Some("EUR".to_owned()));
    assert!(
        read_zip_entry(&wb_eur, "xl/styles.xml")
            .unwrap()
            .contains("€#,##0.00")
    );

    let wb_rough = build_single("rough", &|p| p.rough = true);
    assert!(
        read_zip_entry(&wb_rough, "xl/worksheets/sheet1.xml")
            .unwrap()
            .contains("[ROUGH]")
    );

    let wb_portrait = build_single("orient", &|p| {
        p.design["layout"]["orientation"] = json!("portrait")
    });
    assert!(
        read_zip_entry(&wb_portrait, "xl/worksheets/sheet1.xml")
            .unwrap()
            .contains("orientation=\"portrait\"")
    );

    let wb_nogrid = build_single("nogrid", &|p| {
        p.design["graphic"]["gridlines"] = json!("none")
    });
    assert!(
        read_zip_entry(&wb_nogrid, "xl/worksheets/sheet1.xml")
            .unwrap()
            .contains("showGridLines=\"0\"")
    );

    let wb_title_r = build_single("titler", &|p| {
        p.design["graphic"]["titleAlign"] = json!("right")
    });
    assert!(
        read_zip_entry(&wb_title_r, "xl/worksheets/sheet1.xml")
            .unwrap()
            .contains("<oddHeader>&amp;R")
    );

    let wb_nofooter = build_single("nofoot", &|p| {
        p.design["graphic"]["sourceLine"] = json!("omitted")
    });
    assert!(
        !read_zip_entry(&wb_nofooter, "xl/worksheets/sheet1.xml")
            .unwrap()
            .contains("<oddFooter>")
    );

    let wb_sci = build_single("sci", &|p| {
        p.design["graphic"]["numberFormat"] = json!("scientific")
    });
    assert!(
        read_zip_entry(&wb_sci, "xl/styles.xml")
            .unwrap()
            .contains("0.00E+00")
    );

    let wb_pad = build_single("pad", &|p| p.design["graphic"]["paddingPx"] = json!(48.0));
    assert!(
        read_zip_entry(&wb_pad, "xl/worksheets/sheet1.xml")
            .unwrap()
            .contains("left=\"0.5\"")
    );

    let wb_colw = build_single("colw", &|p| p.sheets[0].columns[0].width = Some(33.5));
    let colw_xml = read_zip_entry(&wb_colw, "xl/worksheets/sheet1.xml").unwrap();
    let parsed_w: f64 = colw_xml
        .split("<col min=\"1\" max=\"1\" width=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .and_then(|s| s.parse().ok())
        .expect("missing col 1 width in sheet1.xml");
    assert!(
        (33.5..36.0).contains(&parsed_w),
        "unexpected col 1 width {parsed_w}: {colw_xml}"
    );

    let wb_q1 = build_single("q1quote", &|p| p.sheets[0].name = "Q1".to_owned());
    let wb_q1_xml = read_zip_entry(&wb_q1, "xl/workbook.xml").unwrap();
    assert!(wb_q1_xml.contains("'Q1'!$B$2"), "{wb_q1_xml}");

    let wb_sub = build_single("substrate", &|p| {
        p.design["look"]["polarity"] = json!("substrate");
        p.design["layout"]["ground"] = Value::Null;
    });
    let base_first_xf = first_cell_xf(&base_styles);
    assert!(
        !base_first_xf.contains("fillId=\"0\""),
        "expected opaque #FFFFFF ground fill on base cellXfs[0]: {base_first_xf}"
    );
    let sub_styles = read_zip_entry(&wb_sub, "xl/styles.xml").unwrap();
    let sub_first_xf = first_cell_xf(&sub_styles);
    assert!(
        sub_first_xf.contains("fillId=\"0\""),
        "expected none fill (fillId=0) on substrate cellXfs[0]: {sub_first_xf}"
    );
}

#[test]
fn real_xlsxwriter_refuses_missing_font_bad_plan_and_special_files() {
    let mut plan = base_test_plan();

    // 1. Generic-only font stack must refuse, never silently substitute Calibri.
    plan.design["look"]["displayFace"] = json!(["sans-serif"]);
    let err = real_tool_build(&plan, &temp_dir("xlsx-no-font")).unwrap_err();
    assert_eq!(err.code, Code::Invalid);
    assert!(err.reason.contains("font"), "{}", err.reason);
    plan.design["look"]["displayFace"] = json!(["Inter"]);

    // 2. Invalid look.warning colour -> Invalid.
    plan.design["look"]["warning"] = json!("not-a-color");
    assert_eq!(
        real_tool_build(&plan, &temp_dir("xlsx-bad-warn"))
            .unwrap_err()
            .code,
        Code::Invalid
    );
    plan.design["look"]["warning"] = json!("#B45309");

    // 3. Unmatched charts[].sheet -> Invalid.
    plan.charts = vec![
        serde_json::from_value(json!({
            "role": "bad",
            "sheet": "NonExistent",
            "work": "w1",
            "version": 1,
            "rough": false,
            "mediaType": "image/png",
            "assetPath": "assets/missing.png",
            "anchorRange": "A1:A1"
        }))
        .unwrap(),
    ];
    assert_eq!(
        real_tool_build(&plan, &temp_dir("xlsx-bad-csheet"))
            .unwrap_err()
            .code,
        Code::Invalid
    );

    // 4. Duplicate (row, col) cell -> Invalid.
    let mut dup_plan = base_test_plan();
    let dup_cell = dup_plan.sheets[0].cells[0].clone();
    dup_plan.sheets[0].cells.push(dup_cell);
    assert_eq!(
        real_tool_build(&dup_plan, &temp_dir("xlsx-dup-cell"))
            .unwrap_err()
            .code,
        Code::Invalid
    );

    // 5. Out-of-range coordinate & invalid column width -> Invalid.
    let mut oob_plan = base_test_plan();
    oob_plan.sheets[0].cells[0].row = 2_000_000;
    assert_eq!(
        real_tool_build(&oob_plan, &temp_dir("xlsx-oob"))
            .unwrap_err()
            .code,
        Code::Invalid
    );
    let mut badw_plan = base_test_plan();
    badw_plan.sheets[0].columns[0].width = Some(-3.0);
    assert_eq!(
        real_tool_build(&badw_plan, &temp_dir("xlsx-badw"))
            .unwrap_err()
            .code,
        Code::Invalid
    );

    // 6. Missing / traversal / directory / FIFO chart asset refusals.
    plan.charts[0].sheet = "MainSheet".to_owned();
    assert_eq!(
        real_tool_build(&plan, &temp_dir("xlsx-miss-chart"))
            .unwrap_err()
            .code,
        Code::Invalid
    );

    plan.charts[0].asset_path = "../escape.png".to_owned();
    assert_eq!(
        real_tool_build(&plan, &temp_dir("xlsx-esc-chart"))
            .unwrap_err()
            .code,
        Code::Conflict
    );

    let dir_work = temp_dir("xlsx-dir-chart");
    std::fs::create_dir_all(dir_work.join("assets/adir")).unwrap();
    plan.charts[0].asset_path = "assets/adir".to_owned();
    assert_eq!(
        real_tool_build(&plan, &dir_work).unwrap_err().code,
        Code::Conflict
    );

    let fifo_work = temp_dir("xlsx-fifo-chart");
    std::fs::create_dir_all(fifo_work.join("assets")).unwrap();
    let fifo_path = fifo_work.join("assets/pipe.png");
    let mk = Command::new("mkfifo").arg(&fifo_path).status().unwrap();
    assert!(mk.success());
    plan.charts[0].asset_path = "assets/pipe.png".to_owned();
    assert_eq!(
        real_tool_build(&plan, &fifo_work).unwrap_err().code,
        Code::Conflict
    );
}

#[test]
fn real_chart_part_png_end_to_end_via_store() {
    struct PngChartGen;
    impl Generator for PngChartGen {
        fn declaration(&self) -> Declaration {
            Declaration {
                contract: cgs::CONTRACT,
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
        fn checks(&self) -> Vec<Box<dyn Check>> {
            Vec::new()
        }
        fn assemble(&self, _make: &Make<'_>) -> cgs::Result<Made> {
            Ok(Made {
                outputs: vec![MadeOutput {
                    role: "png".to_owned(),
                    bytes: minimal_valid_png(),
                    media_type: "image/png".to_owned(),
                    pixels: Some(Pixels {
                        width: 120,
                        height: 80,
                    }),
                    duration_ms: None,
                }],
                alt: BTreeMap::from([("en".to_owned(), "PNG chart".to_owned())]),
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
                    position: MarkPosition::Coords(vec![0, 0, 120, 80]),
                    length: None,
                    words: None,
                }],
            })
        }
    }

    let mut world = World::new("xlsx-png-chart-e2e");
    world.parts =
        LocalParts::new().register("png-cgsg", world.dir.join("chart-parts"), PngChartGen);
    let door_path = world.dir.join("door.json");
    std::fs::write(
        &door_path,
        serde_json::to_vec(styled_bundle().value()).unwrap(),
    )
    .unwrap();
    let door = cgs::door::FileDoor::new(&door_path);
    let order: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": { "brand": "harbor", "look": "ledger-light", "graphic": "ledger-gfx" },
        "brief": {
            "title": "Revenue with PNG chart",
            "summary": "Table with embedded graphic.chart PNG part.",
            "sheets": [{
                "id": "rev",
                "name": "Revenue",
                "columns": [
                    { "id": "q", "header": "Quarter", "kind": "text" },
                    { "id": "amt", "header": "Amount", "kind": "currency" }
                ],
                "rows": [
                    { "q": "Q1", "amt": 100.0 },
                    { "q": "Q2", "amt": 140.0 }
                ]
            }],
            "charts": [{
                "role": "trend",
                "sheet": "Revenue",
                "chart": "bar",
                "title": "Quarterly Trend",
                "takeaway": "Q2 rose cleanly.",
                "xColumn": "q",
                "series": [{ "name": "Amount", "yColumn": "amt" }]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();

    let real_tools = real_xlsx_tools();
    let (rec_gen, log) = RecordingExcel::new();
    let mut env = world.env(&order, &door);
    env.tools = Some(&real_tools);
    let out = cgs::kit::run(&rec_gen, &order, &env).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
    assert_all_checks_pass(&log, "real_chart_part_png_end_to_end");

    let created = out.creations[0];
    let info = world
        .store
        .info(created.creation, VersionQuery::Version(created.version))
        .unwrap();
    let wb_bytes = world
        .store
        .read_blob(
            &info
                .outputs
                .iter()
                .find(|o| o.role == "workbook")
                .unwrap()
                .descriptor
                .digest,
            0,
            None,
        )
        .unwrap();
    let mut arch = ZipArchive::new(Cursor::new(wb_bytes)).unwrap();
    assert!(
        arch.by_name("xl/media/image1.png").is_ok(),
        "embedded chart PNG missing from stored xlsx"
    );
}

#[test]
fn formualizer_reports_mismatch_and_unsupported_formulas_explicitly() {
    let mut wb_mis = rust_xlsxwriter::Workbook::new();
    let ws = wb_mis.add_worksheet();
    ws.write_formula(
        0,
        0,
        rust_xlsxwriter::Formula::new("10+5").set_result("999"),
    )
    .unwrap();
    let bytes_mis = wb_mis.save_to_buffer().unwrap();
    let rep_mis = verify_workbook_with_formualizer(&bytes_mis).unwrap();
    assert_eq!(rep_mis.checked_formulas, 1);
    assert_eq!(rep_mis.mismatches.len(), 1, "{rep_mis:?}");
    assert!(rep_mis.mismatches[0].contains("Sheet1!A1"));

    let mut wb_nimpl = rust_xlsxwriter::Workbook::new();
    let ws2 = wb_nimpl.add_worksheet();
    ws2.write_string(0, 0, "URL").unwrap();
    ws2.write_string(0, 1, "Body").unwrap();
    ws2.write_string(1, 0, "https://example.com").unwrap();
    ws2.write_formula(
        1,
        1,
        rust_xlsxwriter::Formula::new("WEBSERVICE(A2)").set_result("https://example.com"),
    )
    .unwrap();
    let bytes_nimpl = wb_nimpl.save_to_buffer().unwrap();
    let rep_nimpl = verify_workbook_with_formualizer(&bytes_nimpl).unwrap();
    assert_eq!(rep_nimpl.checked_formulas, 1);
    assert_eq!(rep_nimpl.unsupported.len(), 1, "{rep_nimpl:?}");
    assert!(rep_nimpl.unsupported[0].contains("Sheet1!B2"));
    assert!(rep_nimpl.unsupported[0].contains("WEBSERVICE"));

    struct UnsupportedCheckGen(Vec<u8>, Arc<Mutex<Option<Finding>>>);
    impl Generator for UnsupportedCheckGen {
        fn declaration(&self) -> Declaration {
            Excel::new().declaration()
        }
        fn corrects_itself(&self) -> bool {
            false
        }
        fn uses(&self) -> cgs::Result<Option<cgs::descriptions::Uses>> {
            Excel::new().uses()
        }
        fn tools(&self) -> cgs::Result<Option<ToolCatalog>> {
            Excel::new().tools()
        }
        fn checks(&self) -> Vec<Box<dyn Check>> {
            struct Wrap(Box<dyn Check>, Arc<Mutex<Option<Finding>>>);
            impl Check for Wrap {
                fn id(&self) -> &str {
                    self.0.id()
                }
                fn code(&self) -> ReasonCode {
                    self.0.code()
                }
                fn commit(&self) -> Option<String> {
                    self.0.commit()
                }
                fn run(&self, made: &Made, make: &Make<'_>) -> Finding {
                    let f = self.0.run(made, make);
                    if self.0.id() == "x.formulas" {
                        *self.1.lock().unwrap() = Some(f.clone());
                    }
                    f
                }
            }
            checks::all()
                .into_iter()
                .map(|c| Box::new(Wrap(c, Arc::clone(&self.1))) as Box<dyn Check>)
                .collect()
        }
        fn assemble(&self, make: &Make<'_>) -> cgs::Result<Made> {
            let mut made = Excel::new().assemble(make)?;
            if let Some(wb_out) = made.outputs.iter_mut().find(|o| o.role == "workbook") {
                wb_out.bytes = self.0.clone();
            }
            Ok(made)
        }
    }
    let order: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "brief": {
            "title": "WEBSERVICE unproven test",
            "summary": "Check formualizer limitation is reported as unproven",
            "sheets": [{
                "id": "m",
                "name": "Sheet1",
                "columns": [
                    { "id": "k", "header": "URL", "kind": "text" },
                    { "id": "v", "header": "Body", "kind": "text" }
                ],
                "rows": [{ "k": "https://example.com", "v": "=A2" }]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let w_n = World::new("ws-check");
    let door_n = StaticDoor(serde_json::to_value(crate::common::empty_bundle().value()).unwrap());
    let slot = Arc::new(Mutex::new(None));
    let tools_n = real_xlsx_tools();
    let mut env_n = w_n.env(&order, &door_n);
    env_n.tools = Some(&tools_n);
    let _ = cgs::kit::run(
        &UnsupportedCheckGen(bytes_nimpl, Arc::clone(&slot)),
        &order,
        &env_n,
    )
    .unwrap();
    let finding = slot.lock().unwrap().take().unwrap();
    assert!(
        matches!(finding, Finding::Unproven { ref note } if note.contains("WEBSERVICE")),
        "expected Unproven naming WEBSERVICE from check_formulas: {finding:?}"
    );
}

#[test]
fn invented_second_tool_and_candidates_work_without_src_knowing_names() {
    struct TwoToolExcel(ToolCatalog);
    impl Generator for TwoToolExcel {
        fn declaration(&self) -> Declaration {
            Excel::new().declaration()
        }
        fn corrects_itself(&self) -> bool {
            false
        }
        fn uses(&self) -> cgs::Result<Option<cgs::descriptions::Uses>> {
            Excel::new().uses()
        }
        fn tools(&self) -> cgs::Result<Option<ToolCatalog>> {
            Ok(Some(self.0.clone()))
        }
        fn checks(&self) -> Vec<Box<dyn Check>> {
            Excel::new().checks()
        }
        fn assemble(&self, make: &Make<'_>) -> cgs::Result<Made> {
            Excel::new().assemble(make)
        }
    }

    let alt_toml = r#"
contract = 1
name = "mini-xlsx"
version = "0.2.0"
license = "MIT"
state = "ready"
needs = []
kinds = ["table.sheet", "table.model"]
"#;
    let catalog = ToolCatalog::from_texts(
        cgsx::generator::TOOLS_DEFAULT_TOML,
        &[
            ("xlsxwriter", cgsx::generator::XLSXWRITER_TOOL_TOML),
            ("mini-xlsx", alt_toml),
        ],
    )
    .unwrap();

    let invoked: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let inv1 = Arc::clone(&invoked);
    let inv2 = Arc::clone(&invoked);
    let tools = LocalTools::new()
        .register(
            "xlsxwriter",
            Ok(stand_in_facts_for("xlsxwriter")),
            move |plan_val, out_dir| {
                inv1.lock().unwrap().push("xlsxwriter".to_owned());
                let plan: WorkbookPlan = serde_json::from_value(plan_val.clone()).unwrap();
                build_stand_in_tool_output(&plan, out_dir)
            },
        )
        .register(
            "mini-xlsx",
            Ok(stand_in_facts_for("mini-xlsx")),
            move |plan_val, out_dir| {
                inv2.lock().unwrap().push("mini-xlsx".to_owned());
                let plan: WorkbookPlan = serde_json::from_value(plan_val.clone()).unwrap();
                build_stand_in_tool_output(&plan, out_dir)
            },
        );

    let door = StaticDoor(serde_json::to_value(crate::common::empty_bundle().value()).unwrap());
    let sheet_brief = json!({
        "title": "Second tool sheet",
        "summary": "Exercises invented second tool through make.tool",
        "sheets": [{
            "id": "s1",
            "name": "Data",
            "columns": [
                { "id": "k", "header": "Key", "kind": "text" },
                { "id": "v", "header": "Value", "kind": "number" }
            ],
            "rows": [{ "k": "Alpha", "v": 28800 }]
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    });

    // 1. Order explicitly naming the invented second tool `"mini-xlsx"`
    let w1 = World::new("second-tool-single");
    let ord1: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "tool": "mini-xlsx",
        "brief": sheet_brief,
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let mut env1 = w1.env(&ord1, &door);
    env1.tools = Some(&tools);
    let out1 = cgs::kit::run(&TwoToolExcel(catalog.clone()), &ord1, &env1).unwrap();
    assert_eq!(out1.state, OrderState::Made, "{:?}", out1.reasons);
    assert_eq!(
        out1.tool.as_ref().map(|t| t.name.as_str()),
        Some("mini-xlsx")
    );
    assert_eq!(invoked.lock().unwrap().as_slice(), &["mini-xlsx"]);

    // 2. Side-by-side candidates comparing both tools (`tools: ["xlsxwriter", "mini-xlsx"]`)
    invoked.lock().unwrap().clear();
    let w2 = World::new("second-tool-candidates");
    let ord2: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "candidates": 2,
        "tools": ["xlsxwriter", "mini-xlsx"],
        "pick": "person",
        "brief": sheet_brief,
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let mut env2 = w2.env(&ord2, &door);
    env2.tools = Some(&tools);
    let out2 = cgs::kit::run(&TwoToolExcel(catalog), &ord2, &env2).unwrap();
    assert_eq!(out2.state, OrderState::NeedsChoice, "{:?}", out2.reasons);
    assert_eq!(out2.candidates.len(), 2);
    let called = invoked.lock().unwrap().clone();
    assert_eq!(called.len(), 2, "{called:?}");
    assert!(called.contains(&"xlsxwriter".to_owned()), "{called:?}");
    assert!(called.contains(&"mini-xlsx".to_owned()), "{called:?}");
}
