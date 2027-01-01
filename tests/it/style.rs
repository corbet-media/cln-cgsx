use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use cgs::descriptions::{EntryView, Uses};
use cgs::door::Bundle;
use cgs::noun::{Order, OrderId, PersonNote, PersonNoteKind};
use cgs::store::OrderState;
use cgsx::brief::KIND_SHEET;
use cgsx::generator::{Excel, USES_TOML};
use cgsx::plan::WorkbookPlan;
use cgsx::style::{NEUTRAL_DESCRIPTION, ResolvedTableStyle};
use cgsx::tone;
use serde_json::{Map, json};

use crate::common::{
    StaticDoor, World, build_stand_in_tool_output, bundle_with_entries, entry_from_toml,
    entry_from_toml_with_refs, stand_in_tools_with,
};

fn full_brand_toml() -> &'static str {
    r##"
contract = 1
about = "Full brand entry"
[fields]
character = ["precise", "calm"]
signature = "Monospace right-aligned figures"
never = ["neon gradients"]
accent = "#2563EB"
ground = "#F8FAFC"
ink = "#0F172A"
palette = ["#2563EB", "#D97706"]
polarity = "light"
display-face = ["Inter"]
body-face = ["Inter"]
mono-face = ["JetBrains Mono"]
display-name = "Harbor Ledger"
slogan = "Numbers checked by code"
short-name = "CL"
mark-form = "monogram"
min-size-px = 16
"##
}

fn full_look_toml() -> &'static str {
    r##"
contract = 1
about = "Full look entry"
[fields]
brand = "full-brand"
character = ["clean", "archival"]
signature = "Hairline total rules"
never = ["drop shadows"]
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
type-ratio = 1.25
type-steps = [12, 14, 18]
weight-display = 700
weight-body = 400
line-height = 1.4
line-height-display = 1.2
border-width = 1.0
border-style = "solid"
space-base = 8
radius = 6
elevation = "flat"
"##
}

fn full_graphic_toml() -> &'static str {
    r##"
contract = 1
about = "Full graphic entry"
[fields]
look = "full-look"
character = ["editorial", "tabular"]
signature = "Muted zebra rows"
never = ["3d pie charts"]
colour-strategy = "accent-highlight"
polarity = "light"
canvas-ground = "look-ground"
mark-contrast-min = 3.0
label-placement = "direct"
title-align = "left"
source-line = "footer-split"
number-format = "grouped"
gridlines = "value-axis"
stroke-width = 1.5
dash-style = "solid"
fill-opacity = 90
canvas-width = 960
aspect = "16:9"
padding = 24
element-gap = 16
projection = "flat"
connector-routing = "orthogonal"
"##
}

fn full_tone_toml() -> &'static str {
    r##"
contract = 1
about = "Full tone entry"
[fields]
character = ["clear", "direct"]
signature = "Short active headers"
never = ["never use buzzwords"]
formality = "neutral"
language-tag = "en-GB"
prefer-words = ["utilize -> use"]
heading-case = "sentence"
exclamation-marks = "never"
emoji = "never"
rhyme = "none"
line-syllables = [6, 10]
"##
}

fn build_bundle(brand: &str, look: &str, graphic: &str, tone_src: &str) -> Bundle {
    let mut entries = Map::new();
    entries.insert(
        "brand".to_owned(),
        entry_from_toml("cdsb", "full-brand", brand),
    );
    entries.insert(
        "look".to_owned(),
        entry_from_toml("cdsl", "full-look", look),
    );
    entries.insert(
        "graphic".to_owned(),
        entry_from_toml("cdsg", "full-graphic", graphic),
    );
    entries.insert(
        "tone".to_owned(),
        entry_from_toml("cdst", "full-tone", tone_src),
    );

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

fn views_from(bundle: &Bundle) -> BTreeMap<String, EntryView> {
    bundle
        .entries()
        .iter()
        .map(|(k, e)| {
            (
                k.clone(),
                EntryView {
                    category: k.clone(),
                    piece: e.piece.clone(),
                    commit: e.commit.clone(),
                    digest: e.digest.clone(),
                    asked: e.asked.clone(),
                    resolved: e.resolved.clone(),
                    about: e.about.clone(),
                    state: e.state,
                    fallbacks: e.fallbacks.clone(),
                    fields: e.fields.clone(),
                    parts: e.parts.clone(),
                    words: e.words.clone(),
                    examples: Vec::new(),
                    references: BTreeMap::new(),
                },
            )
        })
        .collect()
}

fn compile_plan(label: &str, bundle: &Bundle, words: Option<&str>) -> WorkbookPlan {
    let world = World::new(label);
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());
    let mut ord_val = json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": {
            "brand": "full-brand",
            "look": "full-look",
            "graphic": "full-graphic",
            "tone": "full-tone"
        },
        "brief": {
            "title": "Utilize summary report!",
            "summary": "Verify every followed field changes the plan!",
            "sheets": [{
                "id": "s1",
                "name": "Sheet1",
                "columns": [
                    { "id": "k", "header": "utilize metric", "kind": "text" },
                    { "id": "v", "header": "Value", "kind": "number" }
                ],
                "rows": [
                    { "k": "Alpha", "v": 12500.5 }
                ]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    });
    if let Some(w) = words {
        ord_val["words"] = json!(w);
    }
    let order: Order = serde_json::from_value(ord_val).unwrap();
    let slot = Arc::new(Mutex::new(None));
    let capture_slot = Arc::clone(&slot);
    let cap_tools = stand_in_tools_with(move |plan, out_dir| {
        *capture_slot.lock().unwrap() = Some(plan.clone());
        build_stand_in_tool_output(plan, out_dir)
    });
    let mut env = world.env(&order, &door);
    env.tools = Some(&cap_tools);
    let out = cgs::kit::run(&Excel::new(), &order, &env).unwrap();
    assert_eq!(out.state, OrderState::Made, "{label}: {:?}", out.reasons);
    let plan = slot.lock().unwrap().take().unwrap();
    std::mem::drop(slot);
    plan
}

#[test]
fn every_followed_field_in_uses_toml_changes_resolved_design_plan() {
    let uses = Uses::from_toml(USES_TOML).unwrap();
    let base_bundle = build_bundle(
        full_brand_toml(),
        full_look_toml(),
        full_graphic_toml(),
        full_tone_toml(),
    );
    let base_views = views_from(&base_bundle);
    let base_style = ResolvedTableStyle::resolve(&base_views, &[]);
    let base_plan = compile_plan("st-base", &base_bundle, None);
    // The look counts more than its brand, so the brand's fields are followed where it stands alone.
    let mut brand_alone = base_views.clone();
    brand_alone.retain(|cat, _| cat == "brand");
    let brand_alone = ResolvedTableStyle::resolve(&brand_alone, &[]);

    for (cat, fields) in &uses.category {
        let style = if cat == "brand" {
            &brand_alone
        } else {
            &base_style
        };
        let used: BTreeSet<&str> = style
            .used_fields
            .get(cat)
            .unwrap_or_else(|| panic!("missing used_fields for {cat}"))
            .iter()
            .map(String::as_str)
            .collect();
        for f in fields.keys() {
            assert!(
                used.contains(f.as_str()),
                "uses.toml declares {cat}.{f}, but full description did not record it in used_fields"
            );
        }
    }

    let mutate_brand: &[(&str, &str)] = &[
        (
            "character = [\"precise\", \"calm\"]",
            "character = [\"bold\"]",
        ),
        (
            "signature = \"Monospace right-aligned figures\"",
            "signature = \"Serif captions\"",
        ),
        ("never = [\"neon gradients\"]", "never = [\"pie charts\"]"),
        ("accent = \"#2563EB\"", "accent = \"#DC2626\""),
        ("ground = \"#F8FAFC\"", "ground = \"#FEFCE8\""),
        ("ink = \"#0F172A\"", "ink = \"#1E1B4B\""),
        (
            "palette = [\"#2563EB\", \"#D97706\"]",
            "palette = [\"#059669\"]",
        ),
        ("polarity = \"light\"", "polarity = \"dark\""),
        ("display-face = [\"Inter\"]", "display-face = [\"Georgia\"]"),
        ("body-face = [\"Inter\"]", "body-face = [\"Georgia\"]"),
        (
            "mono-face = [\"JetBrains Mono\"]",
            "mono-face = [\"Fira Code\"]",
        ),
        (
            "display-name = \"Harbor Ledger\"",
            "display-name = \"Acme Ledger\"",
        ),
        (
            "slogan = \"Numbers checked by code\"",
            "slogan = \"Exact tables\"",
        ),
        ("short-name = \"CL\"", "short-name = \"AL\""),
    ];
    for (idx, (old, new)) in mutate_brand.iter().enumerate() {
        let changed = full_brand_toml().replacen(old, new, 1);
        assert_ne!(changed, full_brand_toml(), "mutation failed for {old}");
        let plan = compile_plan(
            &format!("st-b-{idx}"),
            &build_bundle(
                &changed,
                full_look_toml(),
                full_graphic_toml(),
                full_tone_toml(),
            ),
            None,
        );
        assert_ne!(
            plan.design["brand"], base_plan.design["brand"],
            "brand {new}"
        );
    }

    let mutate_look: &[(&str, &str)] = &[
        ("brand = \"full-brand\"", "brand = \"other-brand\""),
        (
            "character = [\"clean\", \"archival\"]",
            "character = [\"bold\"]",
        ),
        (
            "signature = \"Hairline total rules\"",
            "signature = \"Shaded bands\"",
        ),
        ("never = [\"drop shadows\"]", "never = [\"bright pinks\"]"),
        ("polarity = \"light\"", "polarity = \"dark\""),
        ("ground = \"#FFFFFF\"", "ground = \"#F8FAFC\""),
        ("surface = \"#F8FAFC\"", "surface = \"#E2E8F0\""),
        ("surface-alt = \"#F1F5F9\"", "surface-alt = \"#E2E8F0\""),
        ("ink = \"#0F172A\"", "ink = \"#111827\""),
        ("ink-muted = \"#475569\"", "ink-muted = \"#334155\""),
        ("accent = \"#1D4ED8\"", "accent = \"#0F766E\""),
        ("accent-ink = \"#FFFFFF\"", "accent-ink = \"#F8FAFC\""),
        ("border = \"#64748B\"", "border = \"#475569\""),
        (
            "palette = [\"#1E3A8A\", \"#D97706\"]",
            "palette = [\"#0F766E\", \"#FBBF24\"]",
        ),
        ("info = \"#0369A1\"", "info = \"#0284C7\""),
        ("success = \"#0F766E\"", "success = \"#047857\""),
        ("warning = \"#B45309\"", "warning = \"#A16207\""),
        ("danger = \"#991B1B\"", "danger = \"#7F1D1D\""),
        ("contrast-min = 4.5", "contrast-min = 4.6"),
        (
            "display-face = [\"Inter\"]",
            "display-face = [\"IBM Plex Sans\"]",
        ),
        ("body-face = [\"Inter\"]", "body-face = [\"IBM Plex Sans\"]"),
        (
            "mono-face = [\"JetBrains Mono\"]",
            "mono-face = [\"IBM Plex Mono\"]",
        ),
        ("type-base = 13", "type-base = 15"),
        ("type-ratio = 1.25", "type-ratio = 1.33"),
        ("type-steps = [12, 14, 18]", "type-steps = [11, 14, 20]"),
        ("weight-display = 700", "weight-display = 800"),
        ("weight-body = 400", "weight-body = 650"),
        ("line-height = 1.4", "line-height = 1.6"),
        ("line-height-display = 1.2", "line-height-display = 1.1"),
        ("border-width = 1.0", "border-width = 2.0"),
        ("border-style = \"solid\"", "border-style = \"dashed\""),
        ("space-base = 8", "space-base = 12"),
    ];
    for (idx, (old, new)) in mutate_look.iter().enumerate() {
        let mut changed = full_look_toml().replacen(old, new, 1);
        assert_ne!(changed, full_look_toml(), "mutation failed for {old}");
        if *old == "polarity = \"light\"" {
            // Switch ground/surface/ink tokens too so dark polarity isn't immediately overwritten by light hexes.
            changed = changed
                .replacen("ground = \"#FFFFFF\"", "ground = \"#0F172A\"", 1)
                .replacen("surface = \"#F8FAFC\"", "surface = \"#1E293B\"", 1)
                .replacen("surface-alt = \"#F1F5F9\"", "surface-alt = \"#172033\"", 1)
                .replacen("ink = \"#0F172A\"", "ink = \"#F8FAFC\"", 1)
                .replacen("ink-muted = \"#475569\"", "ink-muted = \"#CBD5E1\"", 1);
        }
        let graphic_src = if *old == "polarity = \"light\"" {
            full_graphic_toml().replacen("polarity = \"light\"\n", "", 1)
        } else {
            full_graphic_toml().to_owned()
        };
        let base_for_cmp = if *old == "polarity = \"light\"" {
            compile_plan(
                &format!("st-lbase-{idx}"),
                &build_bundle(
                    full_brand_toml(),
                    full_look_toml(),
                    &graphic_src,
                    full_tone_toml(),
                ),
                None,
            )
        } else {
            base_plan.clone()
        };
        let plan = compile_plan(
            &format!("st-l-{idx}"),
            &build_bundle(full_brand_toml(), &changed, &graphic_src, full_tone_toml()),
            None,
        );
        assert_ne!(
            plan.design["look"], base_for_cmp.design["look"],
            "look {new}"
        );
    }

    let mutate_graphic: &[(&str, &str)] = &[
        ("look = \"full-look\"", "look = \"alt-look\""),
        (
            "character = [\"editorial\", \"tabular\"]",
            "character = [\"dense\"]",
        ),
        (
            "signature = \"Muted zebra rows\"",
            "signature = \"Heavy top rule\"",
        ),
        (
            "never = [\"3d pie charts\"]",
            "never = [\"rainbow palettes\"]",
        ),
        (
            "colour-strategy = \"accent-highlight\"",
            "colour-strategy = \"multi-series\"",
        ),
        ("polarity = \"light\"", "polarity = \"dark\""),
        (
            "canvas-ground = \"look-ground\"",
            "canvas-ground = \"look-surface\"",
        ),
        ("mark-contrast-min = 3.0", "mark-contrast-min = 3.2"),
        ("title-align = \"left\"", "title-align = \"centre\""),
        (
            "source-line = \"footer-split\"",
            "source-line = \"omitted\"",
        ),
        (
            "number-format = \"grouped\"",
            "number-format = \"scientific\"",
        ),
        ("gridlines = \"value-axis\"", "gridlines = \"both\""),
        ("stroke-width = 1.5", "stroke-width = 250.0"),
        ("dash-style = \"solid\"", "dash-style = \"dashed\""),
        ("fill-opacity = 90", "fill-opacity = 65"),
        ("canvas-width = 960", "canvas-width = 1200"),
        ("aspect = \"16:9\"", "aspect = \"4:5\""),
        ("padding = 24", "padding = 900"),
        ("element-gap = 16", "element-gap = 800"),
    ];
    for (idx, (old, new)) in mutate_graphic.iter().enumerate() {
        let changed = full_graphic_toml().replacen(old, new, 1);
        assert_ne!(changed, full_graphic_toml(), "mutation failed for {old}");
        let plan = compile_plan(
            &format!("st-g-{idx}"),
            &build_bundle(
                full_brand_toml(),
                full_look_toml(),
                &changed,
                full_tone_toml(),
            ),
            None,
        );
        assert_ne!(
            plan.design["graphic"], base_plan.design["graphic"],
            "graphic {new}"
        );
    }

    let mutate_tone: &[(&str, &str)] = &[
        (
            "character = [\"clear\", \"direct\"]",
            "character = [\"warm\"]",
        ),
        (
            "signature = \"Short active headers\"",
            "signature = \"Colloquial notes\"",
        ),
        (
            "never = [\"never use buzzwords\"]",
            "never = [\"never use jargon\"]",
        ),
        ("language-tag = \"en-GB\"", "language-tag = \"de-CH\""),
        (
            "prefer-words = [\"utilize -> use\"]",
            "prefer-words = [\"utilize -> apply\"]",
        ),
        ("heading-case = \"sentence\"", "heading-case = \"upper\""),
        (
            "exclamation-marks = \"never\"",
            "exclamation-marks = \"free\"",
        ),
        ("emoji = \"never\"", "emoji = \"rare\""),
    ];
    for (idx, (old, new)) in mutate_tone.iter().enumerate() {
        let changed = full_tone_toml().replacen(old, new, 1);
        assert_ne!(changed, full_tone_toml(), "mutation failed for {old}");
        let plan = compile_plan(
            &format!("st-t-{idx}"),
            &build_bundle(
                full_brand_toml(),
                full_look_toml(),
                full_graphic_toml(),
                &changed,
            ),
            None,
        );
        assert_ne!(plan.design["tone"], base_plan.design["tone"], "tone {new}");
        if *old == "heading-case = \"sentence\"" {
            assert_eq!(plan.title, "USE SUMMARY REPORT.");
            assert_eq!(plan.sheets[0].cells[0].display, "USE METRIC");
        }
        if *old == "prefer-words = [\"utilize -> use\"]" {
            assert_eq!(plan.title, "Apply summary report.");
        }
    }
}

#[test]
fn transitive_references_keyed_by_category_and_prefixed_keys() {
    let brand_val = entry_from_toml("cdsb", "house-brand", full_brand_toml());
    let mut look_refs = Map::new();
    look_refs.insert("brand/house-brand".to_owned(), brand_val);
    let look_val = entry_from_toml_with_refs("cdsl", "house-look", full_look_toml(), look_refs);
    let mut gfx_refs = Map::new();
    gfx_refs.insert("look/house-look".to_owned(), look_val);
    let gfx_val = entry_from_toml_with_refs("cdsg", "house-gfx", full_graphic_toml(), gfx_refs);

    let mut entries = Map::new();
    entries.insert("graphic".to_owned(), gfx_val);
    let bundle = Bundle::from_value(json!({
        "contract": 1,
        "query": { "kind": "table.sheet" },
        "loading": { "piece": "cdsa", "commit": "1111111111111111111111111111111111111111" },
        "layers": [
            { "kind": "own", "source": "cdsb", "commit": "2222222222222222222222222222222222222222" },
            { "kind": "own", "source": "cdsg", "commit": "3333333333333333333333333333333333333333" },
            { "kind": "own", "source": "cdsl", "commit": "5555555555555555555555555555555555555555" }
        ],
        "pieces": [
            { "piece": "cdsb", "commit": "2222222222222222222222222222222222222222" },
            { "piece": "cdsg", "commit": "3333333333333333333333333333333333333333" },
            { "piece": "cdsl", "commit": "5555555555555555555555555555555555555555" }
        ],
        "rules": {},
        "provenance": {},
        "entries": entries
    }))
    .unwrap();

    // Real cds door only populates top-level `entries.graphic`, with look & brand nested in `.references`.
    let views = views_from(&bundle);
    // Simulate EntryView recursive references as Bundle::entries produces them on Door bundles:
    let mut gfx_view = views.get("graphic").unwrap().clone();
    let ok_state = gfx_view.state;
    let mut look_view = EntryView {
        category: "look".to_owned(),
        piece: "cdsl".to_owned(),
        commit: "55".to_owned(),
        digest: "aa".to_owned(),
        asked: "house-look".to_owned(),
        resolved: "house-look".to_owned(),
        about: "Look".to_owned(),
        state: ok_state,
        fallbacks: Vec::new(),
        fields: vec![],
        parts: vec![],
        words: vec![],
        examples: vec![],
        references: BTreeMap::from([(
            "brand/house-brand".to_owned(),
            EntryView {
                category: "brand".to_owned(),
                piece: "cdsb".to_owned(),
                commit: "22".to_owned(),
                digest: "bb".to_owned(),
                asked: "house-brand".to_owned(),
                resolved: "house-brand".to_owned(),
                about: "Brand".to_owned(),
                state: ok_state,
                fallbacks: vec![],
                fields: serde_json::from_value(json!([
                    { "id": "display-name", "value": "Harbor Ledger", "level": "house-brand", "about": "name" },
                    { "id": "slogan", "value": "Numbers checked by code", "level": "house-brand", "about": "slogan" },
                    { "id": "short-name", "value": "CL", "level": "house-brand", "about": "short" },
                    { "id": "accent", "value": "#DC2626", "level": "house-brand", "about": "accent" }
                ]))
                .unwrap(),
                parts: vec![],
                words: vec![],
                examples: vec![],
                references: BTreeMap::new(),
            },
        )]),
    };
    look_view.fields = serde_json::from_value(json!([
        { "id": "brand", "value": "house-brand", "level": "house-look", "about": "brand" },
        { "id": "border", "value": "#64748B", "level": "house-look", "about": "border" }
    ]))
    .unwrap();
    gfx_view
        .references
        .insert("look/house-look".to_owned(), look_view);
    let mut map = BTreeMap::new();
    map.insert("graphic".to_owned(), gfx_view);

    let style = ResolvedTableStyle::resolve(&map, &[]);
    assert_eq!(style.brand.display_name.as_deref(), Some("Harbor Ledger"));
    assert_eq!(
        style.brand.slogan.as_deref(),
        Some("Numbers checked by code")
    );
    assert_eq!(style.brand.short_name.as_deref(), Some("CL"));
    assert_eq!(style.look.accent, "#dc2626");
    assert_eq!(
        style.description_name,
        "brand:house-brand+look:house-look+graphic:house-gfx"
    );
    assert!(!style.used_fields.contains_key("look"));
    assert!(!style.used_fields.contains_key("brand"));
    assert!(style.used_fields["graphic"].contains(&"look".to_owned()));
    assert!(style.not_followed.is_empty(), "{:?}", style.not_followed);
}

#[test]
fn brand_fallback_unset_type_steps_substrate_negated_words_and_tone_guards() {
    let minimal_look_1 = r##"
contract = 1
about = "Minimal look inheriting brand"
[fields]
brand = "full-brand"
border = "#64748B"
"##;
    let plan_b1 = compile_plan(
        "st-bfb-1",
        &build_bundle(
            full_brand_toml(),
            minimal_look_1,
            full_graphic_toml(),
            full_tone_toml(),
        ),
        None,
    );
    let alt_brand = full_brand_toml()
        .replacen("accent = \"#2563EB\"", "accent = \"#DC2626\"", 1)
        .replacen(
            "display-face = [\"Inter\"]",
            "display-face = [\"Georgia\"]",
            1,
        );
    let plan_b2 = compile_plan(
        "st-bfb-2",
        &build_bundle(
            &alt_brand,
            minimal_look_1,
            full_graphic_toml(),
            full_tone_toml(),
        ),
        None,
    );
    assert_ne!(
        plan_b1.design["look"]["accent"],
        plan_b2.design["look"]["accent"]
    );
    assert_ne!(
        plan_b1.design["look"]["displayFace"],
        plan_b2.design["look"]["displayFace"]
    );

    let ratio_look_1 = r##"
contract = 1
about = "Ratio look"
[fields]
brand = "full-brand"
type-base = 12
type-ratio = 1.2
border = "#64748B"
"##;
    let ratio_look_2 = r##"
contract = 1
about = "Ratio look bigger"
[fields]
brand = "full-brand"
type-base = 16
type-ratio = 1.5
border = "#64748B"
"##;
    let p_r1 = compile_plan(
        "st-rat-1",
        &build_bundle(
            full_brand_toml(),
            ratio_look_1,
            full_graphic_toml(),
            full_tone_toml(),
        ),
        None,
    );
    let p_r2 = compile_plan(
        "st-rat-2",
        &build_bundle(
            full_brand_toml(),
            ratio_look_2,
            full_graphic_toml(),
            full_tone_toml(),
        ),
        None,
    );
    assert_ne!(
        p_r1.design["layout"]["bodyPt"],
        p_r2.design["layout"]["bodyPt"]
    );
    assert_ne!(
        p_r1.design["layout"]["headerPt"],
        p_r2.design["layout"]["headerPt"]
    );
    assert_ne!(
        p_r1.design["layout"]["titlePt"],
        p_r2.design["layout"]["titlePt"]
    );

    let sub_brand =
        full_brand_toml().replacen("polarity = \"light\"", "polarity = \"substrate\"", 1);
    let mut sub_entries = Map::new();
    sub_entries.insert(
        "brand".to_owned(),
        entry_from_toml("cdsb", "sub-brand", &sub_brand),
    );
    let sub_bundle = Bundle::from_value(json!({
        "contract": 1,
        "query": { "kind": "table.sheet" },
        "loading": { "piece": "cdsa", "commit": "1111111111111111111111111111111111111111" },
        "layers": [], "pieces": [], "rules": {}, "provenance": {}, "entries": sub_entries
    }))
    .unwrap();
    let sub_style = ResolvedTableStyle::resolve(&views_from(&sub_bundle), &[]);
    assert_eq!(sub_style.look.polarity, "substrate");
    assert_eq!(sub_style.sheet_ground(), None);

    let negated_note = vec![PersonNote {
        at: cgs::cal::convention::time::Instant::from_unix_ms(1_700_000_000_000).unwrap(),
        kind: PersonNoteKind::Order,
        text: "Do not use dark mode; keep light theme. Never use scientific notation.".to_owned(),
        by: None,
        decision: None,
        chosen: None,
    }];
    let neg_style = ResolvedTableStyle::resolve(&BTreeMap::new(), &negated_note);
    assert_eq!(neg_style.look.polarity, "light");
    assert_eq!(neg_style.graphic.number_format, "grouped");

    let mut cap_entries = Map::new();
    cap_entries.insert(
        "look".to_owned(),
        entry_from_toml(
            "cdsl",
            "bounds-look",
            r##"
contract = 1
about = "Bounds check"
[fields]
contrast-min = 50.0
weight-display = 9000.0
accent = "#E11D48"
"##,
        ),
    );
    cap_entries.insert(
        "graphic".to_owned(),
        entry_from_toml(
            "cdsg",
            "dark-gfx",
            r##"
contract = 1
about = "Dark polarity"
[fields]
polarity = "dark"
"##,
        ),
    );
    let cap_bundle = Bundle::from_value(json!({
        "contract": 1,
        "query": { "kind": "table.sheet" },
        "loading": { "piece": "cdsa", "commit": "1111111111111111111111111111111111111111" },
        "layers": [], "pieces": [], "rules": {}, "provenance": {}, "entries": cap_entries
    }))
    .unwrap();
    let cap_style = ResolvedTableStyle::resolve(&views_from(&cap_bundle), &[]);
    let nf: Vec<(&str, &str)> = cap_style
        .not_followed
        .iter()
        .map(|x| (x.category.as_str(), x.field.as_str()))
        .collect();
    assert!(nf.contains(&("look", "contrast-min")), "{nf:?}");
    assert!(nf.contains(&("look", "weight-display")), "{nf:?}");
    let info_rgb = cgs_colour::Rgba::parse(&cap_style.look.info).unwrap();
    let dark_bg = cgs_colour::Rgba::parse(&cap_style.look.ground).unwrap();
    assert!(cgs_colour::contrast(info_rgb, dark_bg) >= 4.5);

    // Unset tone fields must leave headings and notes completely untouched (no silent defaults).
    let tg_empty = tone::ToneGuidance::default();
    assert_eq!(tg_empty.format_heading("p95 latency"), "p95 latency");
    assert_eq!(tg_empty.format_note("Shipped Q3! 🚀"), "Shipped Q3! 🚀");

    // 6-7. Synced cgs-tone rules: AP, Chicago, separator edges, star emoji, and non-emoji ZWJ.
    let mut tone_only_entries = Map::new();
    tone_only_entries.insert(
        "tone".to_owned(),
        entry_from_toml(
            "cdst",
            "rules",
            r##"
contract = 1
about = "Sync rules"
[fields]
exclamation-marks = "never"
emoji = "never"
"##,
        ),
    );
    let tone_bundle = bundle_with_entries(tone_only_entries);
    let tg = ResolvedTableStyle::resolve(&views_from(&tone_bundle), &[]).tone;
    let clean = tg.format_note("Reconciles Revenue!C5 against Assumptions!C2! 🇨🇭 👩‍🔬");
    assert_eq!(
        clean.trim(),
        "Reconciles Revenue!C5 against Assumptions!C2."
    );
    assert_eq!(tg.format_note("Top ⭐").trim(), "Top");
    // Non-emoji U+200D ZWJ in Persian/Indic scripts is preserved when stripping emoji.
    assert_eq!(tg.format_note("می\u{200D}رود ⭐").trim(), "می\u{200D}رود");

    // AP & Chicago title case edge/minor-word sync with cgs_tone::check:
    for (hc, input, expected) in [
        ("title-ap", "cost per seat", "Cost per Seat"),
        ("title-ap", "revenue: a guide", "Revenue: A Guide"),
        (
            "title-chicago",
            "Revenue via partners",
            "Revenue Via Partners",
        ),
        ("title-chicago", "Costs under review", "Costs under Review"),
    ] {
        let mut t_entries = Map::new();
        t_entries.insert(
            "tone".to_owned(),
            entry_from_toml(
                "cdst",
                "hc",
                &format!(
                    r##"
contract = 1
about = "HC sync"
[fields]
heading-case = {hc:?}
"##
                ),
            ),
        );
        let b = bundle_with_entries(t_entries);
        let resolved_tone = ResolvedTableStyle::resolve(&views_from(&b), &[]).tone;
        let out = resolved_tone.format_heading(input);
        assert_eq!(out, expected, "heading-case={hc} on {input:?}");
        let chk = cgs_tone::check(
            "cdsq.tone.heading-case",
            &resolved_tone.spec,
            &format!("# {out}\n"),
            &cgs_tone::CheckOptions::default(),
        );
        assert_eq!(chk, cgs_tone::CheckOutcome::Pass, "{hc}: {out:?}");
    }

    // emoji = "rare" keeps whole flag pairs and drops complete ZWJ clusters without dangling ZWJ
    let mut rare_entries = Map::new();
    rare_entries.insert(
        "tone".to_owned(),
        entry_from_toml(
            "cdst",
            "rare-em",
            r##"
contract = 1
about = "Rare emoji"
[fields]
emoji = "rare"
"##,
        ),
    );
    let rare_bundle = bundle_with_entries(rare_entries);
    let tg_rare = ResolvedTableStyle::resolve(&views_from(&rare_bundle), &[]).tone;
    assert_eq!(tg_rare.format_note("Revenue 🇨🇭"), "Revenue 🇨🇭");
    assert_eq!(
        tg_rare.format_note("First 🚀 second 👩‍🔬"),
        "First 🚀 second "
    );

    // 8. Multi-byte UTF-8 em-dash delimiter in person_words does not panic on clause boundaries
    let em_dash_note = vec![PersonNote {
        at: cgs::cal::convention::time::Instant::from_unix_ms(1_700_000_000_000).unwrap(),
        kind: PersonNoteKind::Order,
        text: "Quarterly report — dark mode; Summary — use compact-si".to_owned(),
        by: None,
        decision: None,
        chosen: None,
    }];
    let em_style = ResolvedTableStyle::resolve(&BTreeMap::new(), &em_dash_note);
    assert_eq!(em_style.look.polarity, "dark");
    assert_eq!(em_style.graphic.number_format, "compact-si");
}

#[test]
fn non_white_ground_polarity_flip_and_malformed_field_reporting() {
    // Cream paper (#FAF9F6) + "dark mode" person words must flip ground luminance < 0.18!
    let mut entries = Map::new();
    entries.insert(
        "look".to_owned(),
        entry_from_toml(
            "cdsl",
            "warm-paper",
            r##"
contract = 1
about = "Warm cream look with invalid palette item"
[fields]
brand = "missing-brand"
polarity = "light"
ground = "#FAF9F6"
ink = "#1E293B"
palette = ["#1D4ED8", "not-a-hex"]
type-steps = [12, -4]
"##,
        ),
    );
    entries.insert(
        "tone".to_owned(),
        entry_from_toml(
            "cdst",
            "bad-tone",
            r##"
contract = 1
about = "Bad tone fields"
[fields]
prefer-words = ["bad-no-arrow"]
heading-case = "sarcastic"
"##,
        ),
    );
    let bundle = Bundle::from_value(json!({
        "contract": 1,
        "query": { "kind": "table.sheet" },
        "loading": { "piece": "cdsa", "commit": "1111111111111111111111111111111111111111" },
        "layers": [],
        "pieces": [],
        "rules": {},
        "provenance": {},
        "entries": entries
    }))
    .unwrap();
    let views = views_from(&bundle);
    let note = vec![PersonNote {
        at: cgs::cal::convention::time::Instant::from_unix_ms(1_700_000_000_000).unwrap(),
        kind: PersonNoteKind::Order,
        text: "Switch to dark mode".to_owned(),
        by: None,
        decision: None,
        chosen: None,
    }];
    let style = ResolvedTableStyle::resolve(&views, &note);
    assert_eq!(style.look.polarity, "dark");
    assert_eq!(style.look.ground, "#0f172a");
    assert_eq!(style.look.ink, "#f8fafc");

    let nf: Vec<(&str, &str)> = style
        .not_followed
        .iter()
        .map(|x| (x.category.as_str(), x.field.as_str()))
        .collect();
    assert!(nf.contains(&("look", "brand")), "{nf:?}");
    assert!(nf.contains(&("look", "palette")), "{nf:?}");
    assert!(nf.contains(&("look", "type-steps")), "{nf:?}");
    assert!(nf.contains(&("tone", "prefer-words")), "{nf:?}");
    assert!(nf.contains(&("tone", "heading-case")), "{nf:?}");
}

#[test]
fn unfollowed_fields_reported_neutral_fallback_and_person_words_win() {
    let bundle = build_bundle(
        full_brand_toml(),
        full_look_toml(),
        full_graphic_toml(),
        full_tone_toml(),
    );
    let door = StaticDoor(serde_json::to_value(bundle.value().clone()).unwrap());
    let world = World::new("style-not-followed");

    let order: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "entries": {
            "brand": "full-brand",
            "look": "full-look",
            "graphic": "full-graphic",
            "tone": "full-tone"
        },
        "words": "Use dark mode and compact-si numbers for this summary.",
        "brief": {
            "title": "Words win",
            "summary": "Verify notFollowed and person words override",
            "sheets": [{
                "id": "s1",
                "name": "Sheet1",
                "columns": [
                    { "id": "k", "header": "Key", "kind": "text" },
                    { "id": "v", "header": "Value", "kind": "number" }
                ],
                "rows": [
                    { "k": "ARR", "v": 2500000.0 }
                ]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();

    let out = cgs::kit::run(&Excel::new(), &order, &world.env(&order, &door)).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);

    let nf: Vec<(&str, &str)> = out
        .not_followed
        .iter()
        .map(|x| (x.category.as_str(), x.field.as_str()))
        .collect();
    assert!(nf.contains(&("brand", "mark-form")), "{nf:?}");
    assert!(nf.contains(&("brand", "min-size-px")), "{nf:?}");
    assert!(nf.contains(&("look", "radius")), "{nf:?}");
    assert!(nf.contains(&("look", "elevation")), "{nf:?}");
    assert!(nf.contains(&("graphic", "projection")), "{nf:?}");
    assert!(nf.contains(&("graphic", "connector-routing")), "{nf:?}");
    assert!(nf.contains(&("graphic", "label-placement")), "{nf:?}");
    assert!(nf.contains(&("tone", "formality")), "{nf:?}");
    assert!(nf.contains(&("tone", "rhyme")), "{nf:?}");
    assert!(nf.contains(&("tone", "line-syllables")), "{nf:?}");

    let info = cgs::store::Store::info(
        &world.store,
        out.creations[0].creation,
        cgs::store::VersionQuery::Latest,
    )
    .unwrap();
    assert_eq!(info.language.as_deref(), Some("en-GB"));

    let table_bytes = cgs::store::Store::read_blob(
        &world.store,
        &info
            .outputs
            .iter()
            .find(|o| o.role == "table")
            .unwrap()
            .descriptor
            .digest,
        0,
        None,
    )
    .unwrap();
    let csv = String::from_utf8(table_bytes).unwrap();
    assert!(
        csv.contains("2500000") && !csv.contains("2.50M"),
        "CSV table must keep plain numeric values:\n{csv}"
    );

    let neutral = ResolvedTableStyle::resolve(&BTreeMap::new(), &[]);
    assert_eq!(neutral.description_name, NEUTRAL_DESCRIPTION);

    let mut prompt_out = String::new();
    let t_style = ResolvedTableStyle::resolve(&views_from(&bundle), &[]);
    t_style.tone.write_instructions(&mut prompt_out);
    assert!(prompt_out.contains("- language-tag: en-GB"), "{prompt_out}");
    assert!(
        prompt_out.contains("- prefer-words: utilize -> use"),
        "{prompt_out}"
    );
}

/// A pale green stays as it was said on areas; as the word PASS in a cell it is made readable, and
/// the outcome says so. A sheet without checks shows no such word and tells nothing.
#[test]
fn a_said_signal_too_pale_for_text_is_told_where_it_is_shown() {
    let views = |fields: &str| {
        let look =
            format!("contract = 1\nabout = \"Pale\"\n[fields]\nground = \"#FFFFFF\"\n{fields}");
        let full = build_bundle(
            full_brand_toml(),
            &look,
            full_graphic_toml(),
            full_tone_toml(),
        );
        let mut views = views_from(&full);
        views.retain(|cat, _| cat == "look");
        views
    };
    let style = ResolvedTableStyle::resolve(&views("success = \"#86EFAC\""), &[]);
    let told = style.adjustments(true);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        (told[0].category.as_str(), told[0].field.as_str()),
        ("look", "success")
    );
    assert_eq!(told[0].requested, "#86efac");
    assert_eq!(told[0].rendered, style.look.success);
    assert_eq!(style.adjustments(false), []);

    let contradictory = ResolvedTableStyle::resolve(&views("ink = \"#EEEEEE\""), &[]);
    let refusal = contradictory.colours.refuse_contradictions().unwrap_err();
    assert!(refusal.reason.contains("look.ink"), "{}", refusal.reason);
}

#[test]
fn a_named_font_nobody_has_stays_in_the_workbook_and_is_told() {
    let bundle = build_bundle(
        full_brand_toml(),
        full_look_toml(),
        full_graphic_toml(),
        full_tone_toml(),
    );
    let mut answer = bundle.value().clone();
    answer["fontsWithoutFile"] = json!([
        { "field": "look.body-face", "family": "inter" },
        { "field": "look.mono-face", "family": "JetBrains Mono" }
    ]);
    let answer = Bundle::from_value(answer).unwrap();
    let style = ResolvedTableStyle::resolve(&views_from(&answer), &[]);
    let told = style.faces_nobody_has(&answer, false);
    let fields: Vec<_> = told.iter().map(|a| a.field.as_str()).collect();
    assert_eq!(fields, ["display-face", "body-face"]);
    assert_eq!(
        (told[1].requested.as_str(), told[1].rendered.as_str()),
        ("Inter", "Inter")
    );
    assert_eq!(style.faces_nobody_has(&answer, true).len(), 3);
    assert_eq!(style.faces_nobody_has(&bundle, true), []);
}

#[test]
fn a_german_sheet_writes_computed_numbers_the_german_way() {
    let world = World::new("german-numbers");
    let bundle = build_bundle(
        full_brand_toml(),
        full_look_toml(),
        full_graphic_toml(),
        full_tone_toml(),
    );
    let door = StaticDoor(serde_json::to_value(bundle.value()).unwrap());
    let order: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_SHEET,
        "language": "de",
        "entries": {
            "brand": "full-brand",
            "look": "full-look",
            "graphic": "full-graphic",
            "tone": "full-tone"
        },
        "brief": {
            "title": "Netzbericht",
            "summary": "Zahlen eines Netzes.",
            "sheets": [{
                "id": "s1",
                "name": "Blatt1",
                "columns": [
                    { "id": "k", "header": "Messung", "kind": "text" },
                    { "id": "v", "header": "Wert", "kind": "number" },
                    { "id": "p", "header": "Anteil", "kind": "percent" }
                ],
                "rows": [
                    { "k": "Pakete", "v": 1234567.5, "p": 0.035 }
                ]
            }],
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-28T19:30:00.000Z[Europe/Zurich]"
    }))
    .unwrap();
    let slot = Arc::new(Mutex::new(None));
    let capture_slot = Arc::clone(&slot);
    let tools = stand_in_tools_with(move |plan, out_dir| {
        *capture_slot.lock().unwrap() = Some(plan.clone());
        build_stand_in_tool_output(plan, out_dir)
    });
    let mut env = world.env(&order, &door);
    env.tools = Some(&tools);
    let out = cgs::kit::run(&Excel::new(), &order, &env).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
    let plan: WorkbookPlan = slot.lock().unwrap().take().unwrap();
    let cells = &plan.sheets[0].cells;
    let shown: Vec<&str> = cells.iter().map(|cell| cell.display.as_str()).collect();
    for written in ["1.234.567,5", "3,5%"] {
        assert!(shown.contains(&written), "{written} missing in {shown:?}");
    }
}
