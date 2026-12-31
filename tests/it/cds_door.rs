use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use cgs::cal::convention::agent::{Context, IdempotencyKey};
use cgs::cal::convention::envelope::{Actor, Cause};
use cgs::cal::convention::external::External;
use cgs::door::{Bundle, CommandDoor};
use cgs::kit::Env;
use cgs::noun::{Order, OrderId};
use cgs::sink::MemorySink;
use cgs::store::{FsStore, OrderState};
use cgsx::brief::{KIND_MODEL, KIND_SHEET};
use cgsx::generator::Excel;
use serde_json::json;

use crate::common::{
    CaptureMade, build_stand_in_tool_output, default_chart_parts, stand_in_tools,
    stand_in_tools_with, temp_dir,
};

fn pick_first_entry_slug(dir: &Path) -> Option<String> {
    let entries_dir = dir.join("entries");
    let rd = std::fs::read_dir(&entries_dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && p.join("entry.toml").is_file() {
            return p.file_name().map(|s| s.to_string_lossy().into_owned());
        }
    }
    None
}

#[test]
fn real_cds_door_for_table_sheet_and_table_model() {
    let Some(door_bin) = std::env::var_os("CDS_DOOR_BIN") else {
        eprintln!(
            "skipping real_cds_door_for_table_sheet_and_table_model: CDS_DOOR_BIN is not set"
        );
        return;
    };
    let Some(pieces_dir) = std::env::var_os("CDS_PIECES_DIR") else {
        eprintln!(
            "skipping real_cds_door_for_table_sheet_and_table_model: CDS_PIECES_DIR is not set"
        );
        return;
    };
    let door_path = PathBuf::from(door_bin);
    let pieces_path = PathBuf::from(pieces_dir);
    if !door_path.is_file() || !pieces_path.is_dir() {
        eprintln!(
            "skipping real_cds_door_for_table_sheet_and_table_model: {} or {} missing",
            door_path.display(),
            pieces_path.display()
        );
        return;
    }

    for kind in [KIND_SHEET, KIND_MODEL] {
        let out = Command::new(&door_path)
            .args(["door", "--kind", kind, "--pieces"])
            .arg(&pieces_path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "cds door --kind {kind} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Bundle::from_json(&out.stdout)
            .unwrap_or_else(|e| panic!("cds door --kind {kind} invalid JSON bundle: {e}"));
    }

    let tmp = temp_dir("cgsx-real-cds");
    let store = FsStore::new(tmp.join("store"));
    let sink = MemorySink::default();
    let door = CommandDoor::new(&door_path).with_pieces(&pieces_path);
    let parts = default_chart_parts(&tmp.join("chart-store"));
    let tools = stand_in_tools();
    let (excel, _cap) = CaptureMade::new(Excel::new());

    let mut entries_obj = BTreeMap::new();
    for (cat, piece) in [
        ("brand", "cdsb"),
        ("look", "cdsl"),
        ("graphic", "cdsg"),
        ("tone", "cdst"),
    ] {
        if let Some(slug) = pick_first_entry_slug(&pieces_path.join(piece)) {
            entries_obj.insert(cat.to_owned(), slug);
        }
    }

    let mut sheet_val = json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "brief": {
            "title": "Real door table sheet",
            "summary": "Verified through real cds door.",
            "sheets": [{
                "id": "main",
                "name": "Main",
                "columns": [
                    { "id": "item", "header": "Item", "kind": "text" },
                    { "id": "amount", "header": "Amount", "kind": "currency" }
                ],
                "rows": [
                    { "item": "Alpha", "amount": 100.0 },
                    { "item": "Beta", "amount": 250.0 }
                ],
                "totals": [
                    { "label": "Total", "cells": { "amount": "=SUM(B2:B3)" } }
                ]
            }],
            "rights": {
                "holder": "The test",
                "license": "LicenseRef-Test",
                "territories": ["001"],
                "audience": "general"
            }
        },
        "requestedAt": "2027-01-04T09:00:00.000Z[Europe/Zurich]"
    });
    if !entries_obj.is_empty() {
        sheet_val["entries"] = json!(entries_obj);
    }
    let sheet_order: Order = serde_json::from_value(sheet_val).unwrap();
    let mut env_sheet = Env::new(
        &store,
        &sink,
        &door,
        Context {
            actor: Actor::rule("cgs.x.test"),
            cause: Cause::Outside(External::new("test", "cds-door", "sheet").unwrap()),
            run: None,
            key: IdempotencyKey::new("real-cds/sheet").unwrap(),
        },
    );
    env_sheet.parts = Some(&parts);
    env_sheet.tools = Some(&tools);
    let made_sheet = cgs::kit::run(&excel, &sheet_order, &env_sheet).unwrap();
    assert_eq!(made_sheet.state, OrderState::Made);

    let model_order: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_MODEL,
        "brief": {
            "title": "Real door table model",
            "summary": "Verified through real cds door.",
            "currency": "CHF",
            "assumptions": [
                { "id": "units", "label": "Units", "value": 50.0 },
                { "id": "price", "label": "Price", "value": 20.0 }
            ],
            "sheets": [{
                "id": "forecast",
                "name": "Forecast",
                "columns": [
                    { "id": "year", "header": "Year", "kind": "integer" },
                    { "id": "rev", "header": "Revenue", "kind": "currency" }
                ],
                "rows": [
                    { "year": 1, "rev": "=units*price" },
                    { "year": 2, "rev": "=B2*1.1" }
                ]
            }],
            "checks": [
                { "id": "rev-positive", "label": "Revenue positive", "formula": "=Forecast!B3>0", "expect": "true" }
            ],
            "rights": {
                "holder": "The test",
                "license": "LicenseRef-Test",
                "territories": ["001"],
                "audience": "general"
            }
        },
        "requestedAt": "2027-01-04T09:01:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let mut env_model = Env::new(
        &store,
        &sink,
        &door,
        Context {
            actor: Actor::rule("cgs.x.test"),
            cause: Cause::Outside(External::new("test", "cds-door", "model").unwrap()),
            run: None,
            key: IdempotencyKey::new("real-cds/model").unwrap(),
        },
    );
    env_model.parts = Some(&parts);
    env_model.tools = Some(&tools);
    let made_model = cgs::kit::run(&excel, &model_order, &env_model).unwrap();
    assert_eq!(made_model.state, OrderState::Made);
}

fn init_git_repo(dir: &Path) {
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success());
    let add = Command::new("git")
        .args(["add", "-A"])
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(add.success());
    let commit = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-q",
            "-m",
            "init",
        ])
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(commit.success());
}

#[test]
fn real_cds_door_exercises_entries_references_and_cdsq() {
    let Some(door_bin) = std::env::var_os("CDS_DOOR_BIN") else {
        eprintln!("skipping: CDS_DOOR_BIN is not set");
        return;
    };
    let Some(pieces_dir) = std::env::var_os("CDS_PIECES_DIR") else {
        eprintln!("skipping: CDS_PIECES_DIR is not set");
        return;
    };
    let door_path = PathBuf::from(door_bin);
    let real_pieces = PathBuf::from(pieces_dir);
    if !door_path.is_file() || !real_pieces.is_dir() {
        eprintln!(
            "skipping real_cds_door_exercises_entries_references_and_cdsq: {} or {} missing",
            door_path.display(),
            real_pieces.display()
        );
        return;
    }

    let tmp = temp_dir("cgsx-real-cds-entries");
    let pieces = tmp.join("pieces");
    std::fs::create_dir_all(&pieces).unwrap();

    // Copy real cds forms & cdsq checks into isolated git-committed temp pieces and add test entries.
    for p in ["cdsa", "cdsb", "cdsl", "cdsg", "cdst", "cdsq"] {
        let src = real_pieces.join(p);
        let dst = pieces.join(p);
        let cp = Command::new("cp")
            .args(["-r"])
            .arg(&src)
            .arg(&dst)
            .status()
            .unwrap();
        assert!(cp.success(), "cp {p} failed");
    }

    std::fs::create_dir_all(pieces.join("cdsb/entries/house")).unwrap();
    std::fs::write(
        pieces.join("cdsb/entries/house/entry.toml"),
        r##"
contract = 1
about = "House brand"
[fields]
display-name = "House & Co"
slogan = "Numbers checked"
short-name = "HC"
"##,
    )
    .unwrap();
    std::fs::create_dir_all(pieces.join("cdsl/entries/house-light")).unwrap();
    std::fs::write(
        pieces.join("cdsl/entries/house-light/entry.toml"),
        r##"
contract = 1
about = "House light look"
[fields]
brand = "house"
polarity = "light"
ground = "#FFFFFF"
surface = "#F8FAFC"
surface-alt = "#F1F5F9"
ink = "#0F172A"
ink-muted = "#475569"
accent = "#1D4ED8"
accent-ink = "#FFFFFF"
border = "#CBD5E1"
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
    )
    .unwrap();
    std::fs::create_dir_all(pieces.join("cdsg/entries/house-chart")).unwrap();
    std::fs::write(
        pieces.join("cdsg/entries/house-chart/entry.toml"),
        r##"
contract = 1
about = "House graphic"
[fields]
look = "house-light"
number-format = "grouped"
label-placement = "direct"
"##,
    )
    .unwrap();
    for p in ["cdsa", "cdsb", "cdsl", "cdsg", "cdst", "cdsq"] {
        let git_dir = pieces.join(p).join(".git");
        if git_dir.exists() {
            let _ = std::fs::remove_dir_all(&git_dir);
        }
        init_git_repo(&pieces.join(p));
    }

    let store = FsStore::new(tmp.join("store"));
    let sink = MemorySink::default();
    let door = CommandDoor::new(&door_path).with_pieces(&pieces);
    let parts = default_chart_parts(&tmp.join("chart-store"));
    let tools = stand_in_tools();
    let (excel, cap) = CaptureMade::new(Excel::new());

    // Order ONLY graphic = "house-chart": real cds door returns references "look/house-light"
    // and "brand/house", and cgsx resolves both transitively and checks brand.display-name!
    let order: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": { "graphic": "house-chart" },
        "brief": {
            "title": "Transitive real cds door",
            "summary": "Exercises entries, references, notFollowed, and cdsq checks.",
            "sheets": [{
                "id": "main",
                "name": "Main",
                "columns": [
                    { "id": "item", "header": "Item", "kind": "text" },
                    { "id": "amount", "header": "Amount", "kind": "number" }
                ],
                "rows": [{ "item": "Alpha", "amount": 100.0 }]
            }],
            "rights": {
                "holder": "The test",
                "license": "LicenseRef-Test",
                "territories": ["001"],
                "audience": "general"
            }
        },
        "requestedAt": "2027-01-04T09:05:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let mut env = Env::new(
        &store,
        &sink,
        &door,
        Context {
            actor: Actor::rule("cgs.x.test"),
            cause: Cause::Outside(External::new("test", "cds-door", "entries").unwrap()),
            run: None,
            key: IdempotencyKey::new("real-cds/entries").unwrap(),
        },
    );
    env.parts = Some(&parts);
    env.tools = Some(&tools);
    let out = cgs::kit::run(&excel, &order, &env).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
    assert!(
        out.not_followed
            .iter()
            .any(|nf| nf.category == "graphic" && nf.field == "label-placement"),
        "chart-only graphic.label-placement must be reported in notFollowed: {:?}",
        out.not_followed
    );
    let made = cap.lock().unwrap().take().unwrap();
    assert_eq!(
        made.settings["description"].as_str(),
        Some("brand:house+look:house-light+graphic:house-chart"),
        "expected transitive graphic -> look -> brand resolution: {:?}",
        made.settings
    );

    // Negative check: on the same graphic-only transitive order, omitting brand.display-name
    // from the workbook MUST fail x.brand_text rather than silently skipping checks.
    let stripped_tools = stand_in_tools_with(|plan, out_dir| {
        let mut stripped = plan.clone();
        stripped.design["brand"]["displayName"] = json!("Wrong Corp");
        stripped.design["brand"]["slogan"] = json!("Other slogan");
        stripped.design["brand"]["shortName"] = json!("WC");
        build_stand_in_tool_output(&stripped, out_dir)
    });

    let order_neg: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": { "graphic": "house-chart" },
        "brief": {
            "title": "Transitive negative brand check",
            "summary": "Omitted transitive brand text must fail x.brand_text.",
            "sheets": [{
                "id": "main",
                "name": "Main",
                "columns": [
                    { "id": "item", "header": "Item", "kind": "text" },
                    { "id": "amount", "header": "Amount", "kind": "number" }
                ],
                "rows": [{ "item": "Alpha", "amount": 100.0 }]
            }],
            "rights": {
                "holder": "The test",
                "license": "LicenseRef-Test",
                "territories": ["001"],
                "audience": "general"
            }
        },
        "requestedAt": "2027-01-04T09:06:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let mut env_neg = Env::new(
        &store,
        &sink,
        &door,
        Context {
            actor: Actor::rule("cgs.x.test"),
            cause: Cause::Outside(External::new("test", "cds-door", "entries-neg").unwrap()),
            run: None,
            key: IdempotencyKey::new("real-cds/entries-neg").unwrap(),
        },
    );
    env_neg.parts = Some(&parts);
    env_neg.tools = Some(&stripped_tools);
    let out_neg = cgs::kit::run(&Excel::new(), &order_neg, &env_neg).unwrap();
    assert_eq!(out_neg.state, OrderState::Abandoned);
    assert!(
        out_neg
            .reasons
            .iter()
            .any(|r| r.code == cgs::reason::ReasonCode::TextWrong),
        "x.brand_text must run transitively and reject missing brand.display-name: {:?}",
        out_neg.reasons
    );
}
