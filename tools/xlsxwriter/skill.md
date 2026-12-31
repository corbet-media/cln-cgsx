# cgsx-xlsxwriter

`tools/xlsxwriter/` compiles a `cgsx` `WorkbookPlan` into a deterministic OOXML `.xlsx` file via `rust_xlsxwriter`.

## Interface

- `cgsx-xlsxwriter facts` prints `ToolFacts` JSON (`name = "xlsxwriter"`, `format = "ooxml-xlsx"`, `recalculates = false`).
- `cgsx-xlsxwriter build --plan <plan.json> --out <dir>` writes `workbook.xlsx` and `result.json` into `--out`.
- On invalid plans, missing real font families, missing chart assets, or symlink escapes, writes a `cgs::Refusal` JSON object to `stderr` and exits `1`.

## Traps and invariants

- **Never shift row 1 coordinates**: `WorkbookPlan` formulas (`=SUM(B2:E2)`, `Assumptions!C2`, named ranges) address 1-based cells verbatim. Document title, `rough` markers, and brand attribution belong in `DocProperties` (`docProps/core.xml`) and print headers/footers, never extra title rows above row 1.
- **`cellXfs[0]` and `cellXfs[1]` order**: `Workbook::set_default_format` sets `cellXfs[0]` (body font/size/ink/ground polarity), and `default_col_width_px` must be one of `rust_xlsxwriter`'s supported pixel buckets (`56, 64, 72, 80, 96, 104, 120`). Header row formatting must be written first so `cellXfs[1]` holds the display font for `x.typography`.
- **No `border` on `accent` header fills**: `x.contrast` enforces `mark-contrast-min` on every cell border against that cell's fill; slate `look.border` on saturated `look.accent` fails contrast. Keep `look.border` on data/total rows (or monochrome/two-tone `surface` headers).
- **Spreadsheet font refusal**: OOXML does not embed TTF binaries, yet `require_real_font` refuses missing or CSS-generic-only (`sans-serif`, `monospace`) font stacks instead of falling back to Calibri.
- **Defined names**: `Workbook::define_name` requires sheet-qualified `$A$1` absolute references (`='Sheet'!$C$2`) so LibreOffice, Excel, and `formualizer` resolve `=annual_rate/12` cleanly.
- **Byte determinism**: fix `DocProperties::set_creation_datetime` (`2026-01-01T00:00:00`) AND normalize ZIP entry modification timestamps via `zip::DateTime::default()`.
