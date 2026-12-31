# cgsx: media, excel

Tables (`table.sheet`) and financial models (`table.model`) on [cgs](https://git.corbet.ch/corbet-media/cln-cgs). Numbers, formulas, scenario tables, model checks, and plain-valued CSV/JSON `table` outputs are computed deterministically by code; the `.xlsx` `workbook` file is built through the root's `ToolsPort` (`tools/`).

## What `cgsx` makes — and where the border is

- **Makes**: `table.sheet` and `table.model` (`Determinism::Repeatable`, `rough: true`) — `table` (`text/csv` or `application/json`), `workbook` (`application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`), and `sheet` / `cell-range` place marks (`MarkKind::Place`).
- **Contracts out (`needs`)**: `graphic.chart` (`cgsg`) for charts derived from sheet ranges.
- **Does NOT make**:
  - Standalone charts, diagrams, icons, KPI cards, or picture markups (`cgsg`).
  - Editorial reports or printed PDF documents (`cgsr`, `cgsp`, which may contract `table.sheet` from `cgsx`).
  - Slide decks or keynotes (`cgsd`, `cgsk`).
  - Web pages or interactive dashboards (`cgsw`, `cgsu`).

## Commands

| Command | What it does |
|---|---|
| `cgsx declaration` | Print the `cgs` declaration JSON (kinds, schemas, marks, `cdsq` check answers) |
| `cgsx schema [--write \| --check \| <kind>]` | Print, write, or verify `schema/table.*.brief.json` |
| `cgsx run --order <file> --store <dir> --door <cds or bundle.json>` | Evaluate formulas, build `table` and `workbook`, run checks (uses `tools/default.toml`, defaulting to `cgsx-xlsxwriter` beside `cgsx`; `CGSX_TOOL_XLSXWRITER` or `CGSX_ENGINE` overrides) |
| `cgsx info \| read \| list \| find \| note \| offer \| pick \| plan \| send \| approve \| manifest \| reasons \| propose \| conform` | Root `cgs` store and workflow commands |

Exit codes: `0` done, `1` refused, `2` usage, `3` abandoned or stale schema.

## `cds` categories, `words`, and `rough`

| Item | Behaviour |
|---|---|
| `cds` categories (`uses.toml`) | Follows `brand`, `look`, `graphic`, and `tone` (`cgsx-neutral-light` fallback). Person verbatim `words` override derived entry fields; unfollowed fields are reported in `notFollowed`. `cgs-tone` parses `tone` and checks rendered text via per-field `x.tone.*` checks. |
| `rough: true` | Builds table structure, marks, and rough `graphic.chart` parts with no spending; `current` points to rough versions, never `latest`. |
| `table` & `workbook` | Code evaluates all formulas (with cycle and error detection) and writes plain-valued `table` (`csv`/`json`, e.g. `28800`, `31881.6`); the chosen `tools/` adapter (`cgsx-xlsxwriter` via `rust_xlsxwriter`) writes the formatted deterministic `.xlsx` `workbook`, read back with `calamine` and checked via `formualizer`. |

## Tools (`tools/`)

The workbook writer runs behind the root's `ToolsPort` (`make.tool`, `tools/default.toml` choosing `xlsxwriter` by default). The default adapter is the crate's second binary `cgsx-xlsxwriter` (`tools/xlsxwriter/`, built with `rust_xlsxwriter`). When neither `CGSX_TOOL_<NAME>` nor `CGSX_ENGINE` is set, the root invokes `cgsx-<tool>` beside `cgsx` without a shell, or refuses with `unavailable`. `LocalTools` stand-in tests remain in `tests/it/` for protocol verification.
