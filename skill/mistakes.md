# Typical mistakes with tables and financial models

Handed to a fresh blind critic only (`cgs` `docs/LAYOUT.md`). Every entry reports what goes wrong, how to spot it, and what to do.

## 1. Hardcoded numbers where formulas belong
- **what goes wrong**: Summary totals, margins, growth projections, or cross-sheet links are pasted as static literals instead of live Excel formulas, so changing an assumption leaves totals stale.
- **how to spot it**: Inspect `table` JSON / `xl/worksheets/*.xml` cells in total rows, calculation schedules, and `Scenarios` Base rows for missing `=` formulas.
- **what to do**: Keep all literal drivers on the `Assumptions` sheet and express every derived cell, total, and cross-sheet link as an explicit formula.

## 2. Formula errors and silent circular references
- **what goes wrong**: Broken range boundaries, zero denominators, misspelled named ranges, or circular dependencies emit `#REF!`, `#DIV/0!`, `#VALUE!`, `#NAME?`, `#NUM!`, or `#CIRC!`.
- **how to spot it**: Scan every evaluated sheet, `Checks` sheet, and CSV/JSON output for `#` error tokens or failed `modelChecks`.
- **what to do**: Guard denominators with `IF(denom=0,0,...)`, verify every `Assumptions` id and `Sheet!Cell` target, and break cycles across schedules.

## 3. Mixed units, missing currencies, and ambiguous precision
- **what goes wrong**: Columns mix thousands and raw units, omit currency or `%` markers, or display inconsistent decimal places (`graphic.number-format` drift).
- **how to spot it**: Read column headers (`unit`), `<numFmt>` codes in `xl/styles.xml`, and CSV formatted values side by side; look for unlabelled magnitudes or raw `0.35` beside `35%`.
- **what to do**: State `unit` and `currency` explicitly, apply consistent `ColumnType` / `graphic.number-format` formatting, and keep `ROUND(...)` explicit where integer seats/units are required.

## 4. Weak cell contrast and polarity clash
- **what goes wrong**: Header fills, alternating `surface-alt` bands, or `success`/`danger` conditional highlights fail WCAG contrast against `ink`/`accent-ink`, or dark/light `polarity` mixes with bright sheets.
- **how to spot it**: Check `xl/styles.xml` foreground/background pairs against `look.contrast-min` (`>= 4.5:1`) and `graphic.mark-contrast-min` (`>= 3.0:1`), and inspect `success`/`danger` under greyscale and CVD simulation.
- **what to do**: Pair dark/light `ground`, `surface`, `surface-alt`, and `accent-ink` from `look`, and separate `success` from `danger` in lightness as well as hue.

## 5. Missing marks or rough parts inside finished workbooks
- **what goes wrong**: Downstream reports (`cgsr`) or charts (`cgsg`) cannot attach to a sheet or range because `sheet:<id>` / `cell-range:<sheet>!<range>` marks are missing, or a finished workbook still embeds a `rough: true` chart.
- **how to spot it**: Check `chain.toml` marks against every worksheet and named range, and check `charts[].rough` on finished versions.
- **what to do**: Emit complete `sheet` and `cell-range` marks on every version (rough and finished) and re-run contracted chart parts before dropping `rough`.

## 6. Clipped headers, missing freeze panes, and unseparated scenarios
- **what goes wrong**: Long column headers clip without adequate width, scrolled tables lose header context (`freezeRow = 0`), or sensitivity scenarios mutate base assumptions in place instead of comparing side by side.
- **how to spot it**: Check column widths against header/value length, inspect `freezeRow` on data sheets, and check the `Scenarios` sheet against `Base`.
- **what to do**: Set sensible column widths, freeze header rows (`freezeRow >= 1`), and keep Base formula-linked beside evaluated scenario rows.
