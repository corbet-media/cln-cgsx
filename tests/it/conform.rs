use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use cgs::CONTRACT;
use cgs::door::FileDoor;
use cgs::middle::conform::{GeneratorRun, conform_generator};
use cgs::noun::{Declaration, Determinism, KindDecl, Order, OrderId, Styles};
use cgs::store::{OrderState, Store as _};
use cgsx::brief::{KIND_MODEL, KIND_SHEET, schema_for};
use cgsx::generator::Excel;
use serde_json::{Value, json};

use crate::common::{World, empty_bundle, install_program, temp_dir, write_program};

#[test]
fn orders_validate_and_run_through_standin_engine() {
    let orders_dir = Path::new("orders");
    let mut files: Vec<_> = std::fs::read_dir(orders_dir)
        .expect("orders/ directory must exist")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    assert!(
        (8..=12).contains(&files.len()),
        "expected 8..=12 orders in orders/, found {}",
        files.len()
    );

    let sheet_schema = jsonschema::validator_for(&schema_for(KIND_SHEET).unwrap()).unwrap();
    let model_schema = jsonschema::validator_for(&schema_for(KIND_MODEL).unwrap()).unwrap();
    let tmp = temp_dir("ord-door");
    let door_path = tmp.join("door.json");
    std::fs::write(
        &door_path,
        serde_json::to_vec(empty_bundle().value()).unwrap(),
    )
    .unwrap();
    let door = FileDoor::new(&door_path);
    let mut seen_ids: BTreeSet<OrderId> = BTreeSet::new();

    for path in &files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(path).unwrap();
        let value: Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|e| panic!("{}: invalid json: {e}", path.display()));
        let ord: Order = serde_json::from_value(value.clone())
            .unwrap_or_else(|e| panic!("{}: invalid Order: {e}", path.display()));
        assert!(
            seen_ids.insert(ord.order),
            "{}: duplicate order id",
            path.display()
        );
        let brief_val = value.get("brief").expect("order brief");
        match ord.kind.as_str() {
            KIND_SHEET => sheet_schema.validate(brief_val).unwrap(),
            KIND_MODEL => model_schema.validate(brief_val).unwrap(),
            other => panic!("{}: unexpected kind {other:?}", path.display()),
        }

        let world = World::new(&format!("ord-{name}"));
        let env = world.env(&ord, &door);
        let outcome = cgs::kit::run(&Excel::new(), &ord, &env)
            .unwrap_or_else(|e| panic!("{}: kit refused: {e}", path.display()));
        assert_eq!(
            outcome.state,
            OrderState::Made,
            "{}: {:?}",
            path.display(),
            outcome.reasons
        );
        let created = outcome.creations[0];
        let info = world
            .store
            .info(
                created.creation,
                cgs::store::VersionQuery::Version(created.version),
            )
            .unwrap();
        let roles: Vec<&str> = info.outputs.iter().map(|o| o.role.as_str()).collect();
        assert_eq!(roles, ["table", "workbook"], "{}", path.display());

        let tbl_digest = &info
            .outputs
            .iter()
            .find(|o| o.role == "table")
            .unwrap()
            .descriptor
            .digest;
        let tbl_text =
            String::from_utf8(world.store.read_blob(tbl_digest, 0, None).unwrap()).unwrap();
        if name == "05-words-override-sheet" {
            assert!(
                tbl_text.contains("0.035")
                    && tbl_text.contains("48500")
                    && !tbl_text.contains("3.5%")
                    && !tbl_text.contains("48.5k"),
                "05-words-override-sheet CSV must carry plain values (0.035, 48500):\n{tbl_text}"
            );
        } else if name == "09-loan-amortization-model" {
            assert!(
                tbl_text.contains("0.045"),
                "09-loan-amortization-model must keep 0.045 precision:\n{tbl_text}"
            );
        }
    }
}

#[test]
fn conform_generator_passes_via_standin_engine_cli_and_missing_engine_refuses() {
    let bin = env!("CARGO_BIN_EXE_cgsx");

    let schema_check = Command::new(bin)
        .args(["schema", "--check"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        schema_check.status.success(),
        "cgsx schema --check failed: {}",
        String::from_utf8_lossy(&schema_check.stderr)
    );

    let decl = Command::new(bin).arg("declaration").output().unwrap();
    assert!(decl.status.success());
    let decl_json: Value = serde_json::from_slice(&decl.stdout).unwrap();
    assert_eq!(decl_json["letter"], "x");

    let work = temp_dir("missing-engine-cli");
    let door_path = work.join("door.json");
    std::fs::write(
        &door_path,
        serde_json::to_vec(empty_bundle().value()).unwrap(),
    )
    .unwrap();

    // Dummy graphic.chart route for CLI runs
    let dummy_chart = work.join("dummy-chart");
    let chart_decl = serde_json::to_string(&Declaration {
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
    let chart_store = work.join("chart-store");
    std::fs::create_dir_all(&chart_store).unwrap();
    let routes_path = work.join("routes.json");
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

    // In an isolated directory without sibling `cgsx-xlsxwriter` and with CGSX_TOOL_XLSXWRITER/CGSX_ENGINE unset,
    // `cgsx run` refuses cleanly with `unavailable`.
    let isolated_dir = work.join("isolated-bin");
    std::fs::create_dir_all(&isolated_dir).unwrap();
    let isolated_bin = isolated_dir.join("cgsx");
    install_program(Path::new(bin), &isolated_bin);

    let store = work.join("store");
    let run = Command::new(&isolated_bin)
        .env_remove("CGSX_TOOL_XLSXWRITER")
        .env_remove("CGSX_ENGINE")
        .args([
            "run",
            "--order",
            "orders/01-quarterly-revenue-sheet.json",
            "--store",
            store.to_str().unwrap(),
            "--door",
            door_path.to_str().unwrap(),
            "--routes",
            routes_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        combined.contains("unavailable") && combined.contains("xlsxwriter"),
        "expected unavailable naming xlsxwriter, got:\n{combined}"
    );

    // Conform check through a pure-Rust stand-in XLSX engine binary (zero python3 dependency)
    let engine_rs = work.join("standin_engine.rs");
    let engine_bin = work.join("standin-engine");
    std::fs::write(
        &engine_rs,
        r##"
use std::io::Write;
use std::path::Path;

fn extract_str<'a>(hay: &'a str, key: &str, default: &'a str) -> &'a str {
    let pat = format!("\"{key}\":");
    let Some(i) = hay.find(&pat) else { return default };
    let rest = hay[i + pat.len()..].trim_start();
    if let Some(after) = rest.strip_prefix('"') {
        if let Some(end) = after.find('"') {
            return &after[..end];
        }
    }
    default
}

fn argb(hex: &str) -> String {
    let t = hex.trim().trim_start_matches('#');
    if t.len() == 6 { format!("FF{}", t.to_ascii_uppercase()) } else { "FF0F172A".to_owned() }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let m = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & m);
        }
    }
    !crc
}

fn pack_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for &(name, data) in entries {
        let off = out.len() as u32;
        let c = crc32(data);
        let l = data.len() as u32;
        let nl = name.len() as u16;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&c.to_le_bytes());
        out.extend_from_slice(&l.to_le_bytes());
        out.extend_from_slice(&l.to_le_bytes());
        out.extend_from_slice(&nl.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&c.to_le_bytes());
        cd.extend_from_slice(&l.to_le_bytes());
        cd.extend_from_slice(&l.to_le_bytes());
        cd.extend_from_slice(&nl.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&off.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_off = out.len() as u32;
    let cd_sz = cd.len() as u32;
    out.extend_from_slice(&cd);
    let n = entries.len() as u16;
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&cd_sz.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn extract_sheet_chunks(plan: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(start) = plan.find("\"sheets\":") else {
        return out;
    };
    let end = plan[start..]
        .find("\n  \"modelChecks\":")
        .map_or(plan.len(), |i| start + i);
    let sec = &plan[start..end];
    let pat = "\n      \"name\": \"";
    let mut positions = Vec::new();
    let mut pos = 0usize;
    while let Some(i) = sec[pos..].find(pat) {
        let abs = pos + i + pat.len();
        if let Some(q) = sec[abs..].find('"') {
            positions.push((abs, sec[abs..abs + q].to_owned()));
            pos = abs + q + 1;
        } else {
            break;
        }
    }
    for idx in 0..positions.len() {
        let s = positions[idx].0;
        let e = positions.get(idx + 1).map_or(sec.len(), |x| x.0);
        out.push((positions[idx].1.clone(), sec[s..e].to_owned()));
    }
    out
}

fn json_string_after(s: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":");
    let idx = s.find(&pat)?;
    let rest = s[idx + pat.len()..].trim_start();
    let after = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = after.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn parse_cell_xml(chunk: &str) -> String {
    let a1 = json_string_after(chunk, "a1").unwrap_or_else(|| "A1".to_owned());
    let f_xml = json_string_after(chunk, "formula")
        .map(|f| format!("<f>{}</f>", xml_escape(f.strip_prefix('=').unwrap_or(&f))))
        .unwrap_or_default();
    let val_idx = chunk.find("\"value\":").map_or(chunk.len(), |i| i + 8);
    let vslice = &chunk[val_idx..];
    let vtype = json_string_after(vslice, "type").unwrap_or_else(|| "empty".to_owned());
    match vtype.as_str() {
        "number" => {
            let num_str = vslice
                .find("\"value\":")
                .map(|i| {
                    vslice[i + 8..]
                        .trim_start()
                        .split(|c: char| c == ',' || c == '}' || c.is_whitespace())
                        .next()
                        .unwrap_or("0")
                })
                .unwrap_or("0");
            format!(r#"<c r="{a1}">{f_xml}<v>{num_str}</v></c>"#)
        }
        "bool" => {
            let bval = if vslice.contains("\"value\": true") { 1 } else { 0 };
            format!(r#"<c r="{a1}" t="b">{f_xml}<v>{bval}</v></c>"#)
        }
        "text" | "error" => {
            let s = json_string_after(vslice, "value").unwrap_or_default();
            format!(r#"<c r="{a1}" t="inlineStr">{f_xml}<is><t>{}</t></is></c>"#, xml_escape(&s))
        }
        _ => {
            if f_xml.is_empty() {
                String::new()
            } else {
                format!(r#"<c r="{a1}">{f_xml}</c>"#)
            }
        }
    }
}

fn build_sheet_xml(sheet_chunk: &str) -> Vec<u8> {
    let mut xml = String::from(r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#);
    if let Some(c_start) = sheet_chunk.find("\"cells\":") {
        let c_end = sheet_chunk[c_start..]
            .find("\n      \"namedRanges\":")
            .map_or(sheet_chunk.len(), |i| c_start + i);
        let c_sec = &sheet_chunk[c_start..c_end];
        let mut by_row: std::collections::BTreeMap<u32, String> = std::collections::BTreeMap::new();
        let mut pos = 0usize;
        while let Some(i) = c_sec[pos..].find("\n        {\n") {
            let s = pos + i;
            let next = c_sec[s + 10..].find("\n        {\n").map_or(c_sec.len(), |k| s + 10 + k);
            let cell_chunk = &c_sec[s..next];
            let r: u32 = cell_chunk
                .find("\"row\":")
                .and_then(|k| cell_chunk[k + 6..].trim_start().split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|s| s.parse().ok())
                .unwrap_or(1);
            by_row.entry(r).or_default().push_str(&parse_cell_xml(cell_chunk));
            pos = next;
        }
        for (r, row_cells) in by_row {
            xml.push_str(&format!(r#"<row r="{r}">{row_cells}</row>"#));
        }
    }
    xml.push_str("</sheetData></worksheet>");
    xml.into_bytes()
}

fn build_defined_names(sheets: &[(String, String)]) -> String {
    let mut defs = String::new();
    for (sname, chunk) in sheets {
        let Some(nr_start) = chunk.find("\"namedRanges\":") else {
            continue;
        };
        let nr_sec = &chunk[nr_start..];
        let mut pos = 0usize;
        while let Some(i) = nr_sec[pos..].find("\"name\": \"") {
            let s = pos + i;
            let next = nr_sec[s + 9..].find("\"name\": \"").map_or(nr_sec.len(), |k| s + 9 + k);
            let item = &nr_sec[s..next];
            if let (Some(name), Some(range)) = (json_string_after(item, "name"), json_string_after(item, "range")) {
                let target = if range.contains('!') {
                    range
                } else {
                    format!("'{}'!{}", sname.replace('\'', "''"), range)
                };
                defs.push_str(&format!(r#"<definedName name="{}">{}</definedName>"#, xml_escape(&name), xml_escape(&target)));
            }
            pos = next;
        }
    }
    if defs.is_empty() {
        String::new()
    } else {
        format!("<definedNames>{defs}</definedNames>")
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("facts") {
        println!(r#"{{"name":"xlsxwriter","version":"0.1.0","format":"ooxml-xlsx","recalculates":false}}"#);
        return;
    }
    let plan_path = args.windows(2).find(|w| w[0] == "--plan").map(|w| &w[1]).unwrap();
    let out_dir = args.windows(2).find(|w| w[0] == "--out").map(|w| &w[1]).unwrap();
    let plan = std::fs::read_to_string(plan_path).unwrap();

    let look_slice = plan.find("\"look\":").map_or(plan.as_str(), |i| &plan[i..]);
    let ground = argb(extract_str(look_slice, "ground", "#FFFFFF"));
    let ink = argb(extract_str(look_slice, "ink", "#0F172A"));
    let accent = argb(extract_str(look_slice, "accent", "#1D4ED8"));
    let accent_ink = argb(extract_str(look_slice, "accentInk", "#FFFFFF"));
    let border = argb(extract_str(look_slice, "border", "#64748B"));

    let sheet_chunks = extract_sheet_chunks(&plan);
    let mut wb_sheets = String::new();
    let mut wb_rels = String::from(r#"<Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#);
    let mut ct_sheets = String::new();
    let mut sheet_xmls: Vec<(String, Vec<u8>)> = Vec::new();
    for (idx, (sname, schunk)) in sheet_chunks.iter().enumerate() {
        let n = idx + 1;
        wb_sheets.push_str(&format!(
            r#"<sheet name="{}" sheetId="{n}" r:id="rId{n}"/>"#,
            xml_escape(sname)
        ));
        wb_rels.push_str(&format!(
            r#"<Relationship Id="rId{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{n}.xml"/>"#
        ));
        ct_sheets.push_str(&format!(
            r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#
        ));
        sheet_xmls.push((format!("xl/worksheets/sheet{n}.xml"), build_sheet_xml(schunk)));
    }
    let defined_names = build_defined_names(&sheet_chunks);

    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="10"/><color rgb="{ink}"/><name val="Inter"/></font><font><b/><sz val="11"/><color rgb="{accent_ink}"/><name val="Inter"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="{ground}"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="{accent}"/></patternFill></fill></fills><borders count="2"><border/><border><bottom style="thin"><color rgb="{border}"/></bottom></border></borders><cellXfs count="2"><xf fontId="0" fillId="1" borderId="1"/><xf fontId="1" fillId="2" borderId="0"/></cellXfs></styleSheet>"#
    );
    let ct = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>{ct_sheets}</Types>"#
    );
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{wb_sheets}</sheets>{defined_names}</workbook>"#
    );
    let wb_rels_doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{wb_rels}</Relationships>"#
    );

    let mut zip_entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", ct.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels_doc.as_bytes()),
    ];
    for (p, b) in &sheet_xmls {
        zip_entries.push((p.as_str(), b.as_slice()));
    }
    let zip = pack_zip(&zip_entries);
    std::fs::write(Path::new(out_dir).join("workbook.xlsx"), zip).unwrap();
    std::fs::File::create(Path::new(out_dir).join("result.json"))
        .unwrap()
        .write_all(br#"{"workbookPath":"workbook.xlsx","marks":[]}"#)
        .unwrap();
}
"##,
    )
    .unwrap();
    let rustc_out = Command::new("rustc")
        .arg("--edition=2024")
        .arg(&engine_rs)
        .arg("-o")
        .arg(&engine_bin)
        .output()
        .unwrap();
    assert!(
        rustc_out.status.success(),
        "rustc standin failed: {}",
        String::from_utf8_lossy(&rustc_out.stderr)
    );

    let wrapper = work.join("cgsx-with-engine");
    write_program(
        &wrapper,
        &format!(
            "#!/bin/sh\nexport CGSX_ENGINE='{}'\nexec '{}' \"$@\"\n",
            engine_bin.display(),
            bin
        ),
    );

    let findings = conform_generator(&GeneratorRun {
        program: &wrapper,
        orders: Path::new("orders"),
        door: &door_path,
        pieces: None,
        clients: None,
        campaigns: None,
        routes: Some(&routes_path),
        cai: None,
        tools: Some(Path::new("tools")),
    })
    .unwrap();
    assert!(
        findings.is_empty(),
        "cgs conform --generator (standin) findings: {findings:#?}"
    );

    // Conformance run with the real sibling `cgsx-xlsxwriter` binary (CGSX_ENGINE unset).
    let real_wrapper = work.join("cgsx-real-sibling");
    write_program(
        &real_wrapper,
        &format!(
            "#!/bin/sh\nunset CGSX_ENGINE CGSX_TOOL_XLSXWRITER\nexec '{}' \"$@\"\n",
            bin
        ),
    );
    let real_findings = conform_generator(&GeneratorRun {
        program: &real_wrapper,
        orders: Path::new("orders"),
        door: &door_path,
        pieces: None,
        clients: None,
        campaigns: None,
        routes: Some(&routes_path),
        cai: None,
        tools: Some(Path::new("tools")),
    })
    .unwrap();
    assert!(
        real_findings.is_empty(),
        "cgs conform --generator (real cgsx-xlsxwriter) findings: {real_findings:#?}"
    );
}
