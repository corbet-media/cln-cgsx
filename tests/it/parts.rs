use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cgs::Code;
use cgs::door::FileDoor;
use cgs::kit::{Check, Generator, Made, MadeOutput, Make};
use cgs::noun::{
    By, Declaration, Determinism, KindDecl, Mark, MarkDecl, MarkKind, MarkPosition, Order, OrderId,
    Pixels, Rights, Styles, VersionRef,
};
use cgs::parts::LocalParts;
use cgs::store::{OrderState, Store as _, VersionQuery};
use cgs::{CONTRACT, Result};
use cgsx::brief::KIND_SHEET;
use cgsx::generator::Excel;
use cgsx::plan::AttachedChart;
use serde_json::json;

use crate::common::{CaptureMade, World, empty_bundle};

/// Minimal stand-in `graphic.chart` generator verifying contracted `PartOrder`s from `cgsx`.
struct StandInChartGen {
    calls: Arc<AtomicUsize>,
    seen_words: Arc<std::sync::Mutex<Vec<Option<String>>>>,
}

impl Generator for StandInChartGen {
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

    fn assemble(&self, make: &Make<'_>) -> Result<Made> {
        let n = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        self.seen_words
            .lock()
            .unwrap()
            .push(make.order.words.clone());
        let title = make.order.brief["title"].as_str().unwrap_or("Chart");
        let series_len = make.order.brief["series"][0]["points"]
            .as_array()
            .map_or(0, Vec::len);
        assert!(series_len >= 2, "expected series points from cgsx sheet");

        // 1x1 valid PNG header + IHDR + IDAT + IEND bytes for test fixture.
        let png: Vec<u8> = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, b'I', b'D', b'A', b'T', 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
        ];
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 60\"><text>{title} #{n}</text></svg>"
        );

        let mut settings = serde_json::Map::new();
        settings.insert("rough".to_owned(), json!(make.order.rough));

        Ok(Made {
            outputs: vec![
                MadeOutput {
                    role: "png".to_owned(),
                    bytes: png,
                    media_type: "image/png".to_owned(),
                    pixels: Some(Pixels {
                        width: 1,
                        height: 1,
                    }),
                    duration_ms: None,
                },
                MadeOutput {
                    role: "svg".to_owned(),
                    bytes: svg.into_bytes(),
                    media_type: "image/svg+xml".to_owned(),
                    pixels: Some(Pixels {
                        width: 100,
                        height: 60,
                    }),
                    duration_ms: None,
                },
            ],
            alt: BTreeMap::from([("en".to_owned(), format!("Chart: {title}"))]),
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
            settings,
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
                position: MarkPosition::Coords(vec![0, 0, 100, 60]),
                length: None,
                words: Some(title.to_owned()),
            }],
        })
    }
}

fn chart_order_json(
    rough: bool,
    work: &str,
    revises: Option<VersionRef>,
    part: Option<&str>,
) -> serde_json::Value {
    let mut obj = json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "work": work,
        "rough": rough,
        "brief": {
            "title": "Revenue with chart",
            "summary": "Quarterly revenue paired with a contracted graphic.chart part.",
            "sheets": [{
                "id": "rev",
                "name": "Revenue",
                "columns": [
                    { "id": "q", "header": "Quarter", "kind": "text" },
                    { "id": "amt", "header": "Amount", "kind": "currency" }
                ],
                "rows": [
                    { "q": "Q1", "amt": 100 },
                    { "q": "Q2", "amt": 140 },
                    { "q": "Q3", "amt": 190 }
                ]
            }],
            "charts": [
                {
                    "role": "rev-chart",
                    "chart": "bar",
                    "title": "Quarterly Revenue",
                    "takeaway": "Revenue grew 90% from Q1 to Q3",
                    "sheet": "Revenue",
                    "xColumn": "q",
                    "series": [{ "name": "Revenue", "yColumn": "amt", "highlight": true }],
                    "ordered": true
                },
                {
                    "role": "trend-chart",
                    "chart": "line",
                    "title": "Revenue Trajectory",
                    "takeaway": "Consistent upward trajectory",
                    "sheet": "Revenue",
                    "xColumn": "q",
                    "series": [{ "name": "Revenue", "yColumn": "amt", "highlight": true }]
                }
            ],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    });
    if let Some(rev) = revises {
        obj["revises"] = json!(rev);
    }
    if let Some(p) = part {
        obj["part"] = json!(p);
    }
    obj
}

#[test]
fn contracting_graphic_chart_rough_whole_and_scoped_part_revision() {
    let world = World::new("parts-contract");
    let chart_store = world.dir.join("chart-store");
    let bundle_path = world.dir.join("door.json");
    std::fs::write(
        &bundle_path,
        serde_json::to_vec(empty_bundle().value()).unwrap(),
    )
    .unwrap();
    let door = FileDoor::new(&bundle_path);

    let calls = Arc::new(AtomicUsize::new(0));
    let seen_words = Arc::new(std::sync::Mutex::new(Vec::new()));
    let parts = LocalParts::new().register(
        "standin-cgsg",
        &chart_store,
        StandInChartGen {
            calls: Arc::clone(&calls),
            seen_words: Arc::clone(&seen_words),
        },
    );

    // 1. Missing --routes refuses cleanly with Unavailable
    let ord_no_routes: Order =
        serde_json::from_value(chart_order_json(false, "no-routes-work", None, None)).unwrap();
    let mut env0 = world.env(&ord_no_routes, &door);
    env0.parts = None;
    let err = cgs::kit::run(&Excel::new(), &ord_no_routes, &env0).unwrap_err();
    assert_eq!(err.code, Code::Unavailable);

    // 2. Missing ToolsPort refuses BEFORE order_charts spawns or writes any chart parts!
    let ord_missing_eng: Order =
        serde_json::from_value(chart_order_json(false, "no-engine-work", None, None)).unwrap();
    let mut env_missing_eng = world.env(&ord_missing_eng, &door);
    env_missing_eng.parts = Some(&parts);
    env_missing_eng.tools = None;
    let calls_before = calls.load(Ordering::Relaxed);
    let eng_err = cgs::kit::run(&Excel::new(), &ord_missing_eng, &env_missing_eng).unwrap_err();
    assert_eq!(eng_err.code, Code::Unavailable);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        calls_before,
        "missing ToolsPort must refuse before contracting out graphic.chart parts"
    );

    // 3. Rough whole orders rough chart parts (rough=true) and leaves latest absent;
    //    canvas mark from part work is preserved on settings.charts[].canvas.
    let rough_ord: Order =
        serde_json::from_value(chart_order_json(true, "rev-pack", None, None)).unwrap();
    let mut env1 = world.env(&rough_ord, &door);
    env1.parts = Some(&parts);
    let (wrap1, cap1) = CaptureMade::new(Excel::new());
    let out1 = cgs::kit::run(&wrap1, &rough_ord, &env1).unwrap();
    assert_eq!(out1.state, OrderState::Made);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    let info1 = world
        .store
        .info(out1.creations[0].creation, VersionQuery::Latest)
        .unwrap();
    assert!(info1.rough);
    assert_eq!(info1.parents.len(), 2);
    assert!(!world.dir.join("works/rev-pack/latest").exists());
    assert!(world.dir.join("works/rev-pack/current").exists());
    let made1 = cap1.lock().unwrap().take().unwrap();
    let attached: Vec<AttachedChart> =
        serde_json::from_value(made1.settings["charts"].clone()).unwrap();
    assert_eq!(attached.len(), 2);
    assert_eq!(
        attached[0].canvas.as_ref().map(|m| &m.position),
        Some(&MarkPosition::Coords(vec![0, 0, 100, 60])),
        "canvas mark coordinates must be preserved on AttachedChart"
    );

    // 3b. Single-part exchange on a STILL-ROUGH whole: replace only rev-chart with finished
    //     while trend-chart stays rough and whole stays rough=true.
    let mut swap1_val =
        chart_order_json(true, "rev-pack", Some(out1.creations[0]), Some("rev-chart"));
    swap1_val["brief"]["charts"][0]["rough"] = json!(false);
    let swap1_ord: Order = serde_json::from_value(swap1_val).unwrap();
    let mut env_swap1 = world.env(&swap1_ord, &door);
    env_swap1.parts = Some(&parts);
    let calls_before_swap1 = calls.load(Ordering::Relaxed);
    let (wrap_swap1, cap_swap1) = CaptureMade::new(Excel::new());
    let out_swap1 = cgs::kit::run(&wrap_swap1, &swap1_ord, &env_swap1).unwrap();
    assert_eq!(out_swap1.state, OrderState::Made);
    assert_eq!(calls.load(Ordering::Relaxed), calls_before_swap1 + 1);
    let info_swap1 = world
        .store
        .info(out_swap1.creations[0].creation, VersionQuery::Latest)
        .unwrap();
    assert!(info_swap1.rough);
    let made_swap1 = cap_swap1.lock().unwrap().take().unwrap();
    let swapped_charts: Vec<AttachedChart> =
        serde_json::from_value(made_swap1.settings["charts"].clone()).unwrap();
    assert!(!swapped_charts[0].rough, "rev-chart should now be finished");
    assert!(swapped_charts[1].rough, "trend-chart must remain rough");

    // 4. Finished order with rough=false replaces remaining rough part and publishes latest
    let fin_ord: Order = serde_json::from_value(chart_order_json(
        false,
        "rev-pack",
        Some(out_swap1.creations[0]),
        None,
    ))
    .unwrap();
    let mut env2 = world.env(&fin_ord, &door);
    env2.parts = Some(&parts);
    let out2 = cgs::kit::run(&Excel::new(), &fin_ord, &env2).unwrap();
    assert_eq!(out2.state, OrderState::Made);
    let info2 = world
        .store
        .info(out2.creations[0].creation, VersionQuery::Latest)
        .unwrap();
    assert!(!info2.rough);
    assert!(world.dir.join("works/rev-pack/latest").exists());
    let calls_before_part_rev = calls.load(Ordering::Relaxed);

    // 4. Scoped single-part revision (`part: "rev-chart"`) keeps `trend-chart` unchanged
    //    and forwards a work-level `PersonNote` recorded via store.add_note (without order.words)!
    world
        .store
        .add_note("rev-pack", "Highlight Q3 bar via store note")
        .unwrap();
    let mut part_ord_val = chart_order_json(
        false,
        "rev-pack",
        Some(out2.creations[0]),
        Some("rev-chart"),
    );
    part_ord_val["brief"]["charts"][0]["title"] = json!("Quarterly Revenue (Updated)");
    let part_ord: Order = serde_json::from_value(part_ord_val).unwrap();
    let mut env3 = world.env(&part_ord, &door);
    env3.parts = Some(&parts);
    seen_words.lock().unwrap().clear();
    let out3 = cgs::kit::run(&Excel::new(), &part_ord, &env3).unwrap();
    assert_eq!(out3.state, OrderState::Made);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        calls_before_part_rev + 1,
        "only the revised part rev-chart should be re-generated; trend-chart must stay unchanged"
    );
    let forwarded = seen_words.lock().unwrap().clone();
    assert!(
        forwarded.iter().any(|w| w
            .as_deref()
            .is_some_and(|s| s.contains("Highlight Q3 bar via store note"))),
        "store-recorded PersonNote must be forwarded to contracted chart parts: {forwarded:?}"
    );

    // 5. Finished order rejects when a contracted chart part is ordered rough=true
    let mut bad_val = chart_order_json(false, "bad-rough-part", None, None);
    bad_val["brief"]["charts"][0]["rough"] = json!(true);
    let bad_ord: Order = serde_json::from_value(bad_val).unwrap();
    let mut env4 = world.env(&bad_ord, &door);
    env4.parts = Some(&parts);
    let bad_out = cgs::kit::run(&Excel::new(), &bad_ord, &env4).unwrap();
    assert_eq!(bad_out.state, OrderState::Abandoned);
    assert!(
        bad_out
            .reasons
            .iter()
            .any(|r| r.code == cgs::reason::ReasonCode::Mark),
        "{:?}",
        bad_out.reasons
    );
}
