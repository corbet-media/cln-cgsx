use std::sync::{Arc, Mutex};

use cgs::Code;
use cgs::noun::{Order, OrderId};
use cgs::store::OrderState;
use cgsx::brief::{KIND_MODEL, KIND_SHEET, ModelBrief, SheetBrief, schema_files, schema_for};
use cgsx::eval::CellValue;
use cgsx::generator::Excel;
use cgsx::plan::WorkbookPlan;
use serde_json::json;

use crate::common::{
    StaticDoor, World, build_stand_in_tool_output, empty_bundle, stand_in_tools_with,
};

#[test]
fn brief_schemas_validate_examples_and_match_on_disk() {
    let sheet_schema = jsonschema::validator_for(&schema_for(KIND_SHEET).unwrap()).unwrap();
    let model_schema = jsonschema::validator_for(&schema_for(KIND_MODEL).unwrap()).unwrap();

    for (file, expected) in schema_files() {
        let on_disk = std::fs::read_to_string(format!("schema/{file}"))
            .unwrap_or_else(|e| panic!("schema/{file}: {e}"));
        assert_eq!(on_disk, expected, "schema/{file} is stale");
    }

    let good_sheet = json!({
        "title": "Sales Q1",
        "summary": "Regional totals",
        "sheets": [{
            "id": "sales",
            "name": "Sales",
            "columns": [
                { "id": "region", "header": "Region", "kind": "text" },
                { "id": "rev", "header": "Revenue", "kind": "currency" }
            ],
            "rows": [
                { "region": "CH", "rev": 12000 }
            ]
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    });
    assert!(sheet_schema.is_valid(&good_sheet));
    assert!(SheetBrief::from_map(good_sheet.as_object().unwrap(), false).is_ok());

    let good_model = json!({
        "title": "Unit model",
        "summary": "Simple margin forecast",
        "currency": "CHF",
        "assumptions": [
            { "id": "price", "label": "Unit price", "value": 50.0 }
        ],
        "sheets": [{
            "id": "pnl",
            "name": "PnL",
            "columns": [{ "id": "rev", "header": "Revenue", "kind": "currency" }],
            "rows": [{ "rev": "=price*10" }]
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    });
    assert!(model_schema.is_valid(&good_model));
    assert!(ModelBrief::from_map(good_model.as_object().unwrap(), false).is_ok());
}

#[test]
fn brief_rejects_unknown_fields_and_reports_all_faults_at_once() {
    let unknown_field = json!({
        "title": "Test",
        "summary": "Test",
        "extraBogusField": 42,
        "sheets": [{
            "id": "s1",
            "name": "Sheet1",
            "columns": [{ "id": "a", "header": "A" }],
            "rows": [{ "a": 1 }]
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    });
    let err = SheetBrief::from_map(unknown_field.as_object().unwrap(), false).unwrap_err();
    assert_eq!(err.code, Code::Invalid);

    let multi_fault = json!({
        "title": " ",
        "summary": "",
        "sheets": [{
            "id": "Bad ID!",
            "name": "Too:Long/Sheet*Name?Exceeding31Chars",
            "columns": [{ "id": "col", "header": "Col" }],
            "rows": [{ "missing_col": 123 }],
            "namedRanges": [{ "name": "1bad", "range": "INVALID" }]
        }],
        "rights": { "holder": "", "license": "", "territories": [], "audience": "" }
    });
    let err = SheetBrief::from_map(multi_fault.as_object().unwrap(), false).unwrap_err();
    assert_eq!(err.code, Code::Invalid);
    assert!(err.reason.contains("title:"), "{}", err.reason);
    assert!(err.reason.contains("summary:"), "{}", err.reason);
    assert!(err.reason.contains("sheets[0].id"), "{}", err.reason);
    assert!(err.reason.contains("sheets[0].name"), "{}", err.reason);
    assert!(err.reason.contains("unknown column id"), "{}", err.reason);
    assert!(err.reason.contains("rights.holder"), "{}", err.reason);

    let empty_rows = json!({
        "title": "Rough ok",
        "summary": "Finished must refuse empty rows",
        "sheets": [{
            "id": "s1",
            "name": "Sheet1",
            "columns": [{ "id": "a", "header": "A" }],
            "rows": []
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    });
    assert!(SheetBrief::from_map(empty_rows.as_object().unwrap(), false).is_err());
    assert!(SheetBrief::from_map(empty_rows.as_object().unwrap(), true).is_ok());
}

#[test]
fn model_rejects_assumption_named_range_collision_and_handles_tolerance_and_quotes() {
    let colliding = json!({
        "title": "Collision",
        "summary": "Assumption id collides with namedRange",
        "currency": "CHF",
        "assumptions": [
            { "id": "growth_rate", "label": "Growth", "value": 0.05 }
        ],
        "sheets": [{
            "id": "pnl",
            "name": "PnL",
            "columns": [{ "id": "v", "header": "V", "kind": "number" }],
            "rows": [{ "v": "=growth_rate" }],
            "namedRanges": [{ "name": "Growth_Rate", "range": "A2:A2" }]
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    });
    let err = ModelBrief::from_map(colliding.as_object().unwrap(), false).unwrap_err();
    assert_eq!(err.code, Code::Invalid);
    assert!(
        err.reason.contains("collides with an assumption id"),
        "{}",
        err.reason
    );

    // Tolerance mismatch test: residual 0.00005 must fail BOTH modelChecks AND Checks sheet Status.
    let world = World::new("brief-tol-quote");
    let bundle = empty_bundle();
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());
    let plan_slot = Arc::new(Mutex::new(None));
    let ord: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_MODEL,
        "brief": {
            "title": "Tolerance and quote check",
            "summary": "Checks shared tolerance and apostrophe escaping",
            "currency": "CHF",
            "assumptions": [{ "id": "base", "label": "Base", "value": 100.0 }],
            "sheets": [{
                "id": "q1",
                "name": "Q1's Plan",
                "columns": [
                    { "id": "label", "header": "Item", "kind": "text" },
                    { "id": "val", "header": "Amount", "kind": "number" }
                ],
                "rows": [
                    { "label": "Rev", "val": "=base" }
                ]
            }],
            "scenarios": [
                { "name": "Upside", "overrides": { "base": 120.0 } }
            ],
            "checks": [
                { "id": "residual", "label": "Tiny residual", "formula": "=0.00005", "expect": "zero" }
            ],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let cap_slot = Arc::clone(&plan_slot);
    let cap_tools = stand_in_tools_with(move |plan, out_dir| {
        *cap_slot.lock().unwrap() = Some(plan.clone());
        build_stand_in_tool_output(plan, out_dir)
    });
    let mut env = world.env(&ord, &door);
    env.tools = Some(&cap_tools);
    let out = cgs::kit::run(&Excel::new(), &ord, &env).unwrap();
    assert_eq!(out.state, OrderState::Abandoned);
    let plan = plan_slot.lock().unwrap().take().unwrap();
    assert!(!plan.model_checks[0].passed, "0.00005 must fail Zero check");
    let checks_sheet = plan.sheets.iter().find(|s| s.id == "checks").unwrap();
    let status_cell = checks_sheet
        .cells
        .iter()
        .find(|c| c.row == 2 && c.col == 5)
        .unwrap();
    assert_eq!(status_cell.value, CellValue::Text("FAIL".to_owned()));

    let scen_sheet = plan.sheets.iter().find(|s| s.id == "scenarios").unwrap();
    let base_cell = scen_sheet
        .cells
        .iter()
        .find(|c| c.row == 2 && c.col == 2)
        .unwrap();
    assert!(
        base_cell.formula.as_deref() == Some("='Q1''s Plan'!B2"),
        "expected doubled apostrophe in formula"
    );
    assert_eq!(base_cell.value, CellValue::Number(100.0));
}

#[test]
fn brief_rejects_a1_and_rc_defined_names_and_empty_chart_reserved_targets() {
    for bad_name in ["q1", "y1", "fy26", "R", "c"] {
        let bad_assump = json!({
            "title": "A1 id collision",
            "summary": "A1-like assumption id must be rejected",
            "currency": "CHF",
            "assumptions": [{ "id": bad_name, "label": "Bad", "value": 100.0 }],
            "sheets": [{
                "id": "pnl",
                "name": "PnL",
                "columns": [{ "id": "v", "header": "V", "kind": "number" }],
                "rows": [{ "v": format!("={bad_name}*2") }]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        });
        let err = ModelBrief::from_map(bad_assump.as_object().unwrap(), false).unwrap_err();
        assert_eq!(err.code, Code::Invalid, "{bad_name}");
        assert!(err.reason.contains("reserved by Excel"), "{}", err.reason);

        let bad_nr = json!({
            "title": "A1 named range",
            "summary": "A1-like named range must be rejected",
            "sheets": [{
                "id": "s1",
                "name": "Sheet1",
                "columns": [{ "id": "v", "header": "V", "kind": "number" }],
                "rows": [{ "v": 10.0 }],
                "namedRanges": [{ "name": bad_name, "range": "A2:A2" }]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        });
        let err2 = SheetBrief::from_map(bad_nr.as_object().unwrap(), false).unwrap_err();
        assert_eq!(err2.code, Code::Invalid, "{bad_name}");
    }

    // ModelCheckExpect::True with numeric 42 must fail BOTH modelChecks AND Checks!E2 Status.
    let world = World::new("brief-bool-strict");
    let bundle = empty_bundle();
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());
    let plan_slot: Arc<Mutex<Option<WorkbookPlan>>> = Arc::new(Mutex::new(None));
    let capture_slot = Arc::clone(&plan_slot);
    let cap_tools = stand_in_tools_with(move |plan, out_dir| {
        *capture_slot.lock().unwrap() = Some(plan.clone());
        build_stand_in_tool_output(plan, out_dir)
    });
    let ord: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_MODEL,
        "brief": {
            "title": "Boolean strict check",
            "summary": "Checks true expects Bool, not numeric 42",
            "currency": "CHF",
            "assumptions": [{ "id": "base", "label": "Base", "value": 42.0 }],
            "sheets": [{
                "id": "s1",
                "name": "PnL",
                "columns": [{ "id": "v", "header": "Val", "kind": "number" }],
                "rows": [{ "v": "=base" }]
            }],
            "checks": [
                { "id": "strict-bool", "label": "Must be bool", "formula": "=PnL!A2", "expect": "true" }
            ],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let mut env = world.env(&ord, &door);
    env.tools = Some(&cap_tools);
    let out = cgs::kit::run(&Excel::new(), &ord, &env).unwrap();
    assert_eq!(out.state, OrderState::Abandoned);
    let plan = plan_slot.lock().unwrap().take().unwrap();
    assert!(!plan.model_checks[0].passed);
    let checks_sheet = plan.sheets.iter().find(|s| s.id == "checks").unwrap();
    let status_cell = checks_sheet
        .cells
        .iter()
        .find(|c| c.row == 2 && c.col == 5)
        .unwrap();
    assert_eq!(status_cell.value, CellValue::Text("FAIL".to_owned()));

    // Targeting "Scenarios" for a chart when scenarios[] is empty must be rejected cleanly.
    let bad_chart_target = json!({
        "title": "Missing Scenarios sheet chart",
        "summary": "Chart targeting empty Scenarios must fail",
        "currency": "CHF",
        "assumptions": [{ "id": "base", "label": "Base", "value": 10.0 }],
        "sheets": [{
            "id": "s1",
            "name": "PnL",
            "columns": [{ "id": "v", "header": "V", "kind": "number" }],
            "rows": [{ "v": "=base" }]
        }],
        "charts": [{
            "role": "c1",
            "chart": "bar",
            "title": "Bad",
            "takeaway": "T",
            "sheet": "Scenarios",
            "xColumn": "scenario",
            "series": [{ "name": "S", "yColumn": "m_1" }]
        }],
        "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
    });
    let err3 = ModelBrief::from_map(bad_chart_target.as_object().unwrap(), false).unwrap_err();
    assert_eq!(err3.code, Code::Invalid);
}
