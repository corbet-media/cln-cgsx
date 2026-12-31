---
name: cgsx
description: Make deterministic tables (`table.sheet`) and financial models (`table.model`) as plain-valued CSV/JSON tables and formatted XLSX workbooks through `tools/`.
---

# cgsx: tables and financial models

1. **Look at `works/` first.** Run `cgsx list --store .` and `cgsx find --store . <words>` to inspect similar tables/models and `works/<name>/notes.md`. When derived `cds` entry fields disagree with the person's verbatim `words`, the person's words win.
2. **Numbers and formulas by code; `.xlsx` by `xlsxwriter` (`tools/default.toml`, `cgsx-xlsxwriter`; `CGSX_TOOL_XLSXWRITER` or `CGSX_ENGINE` overrides).** Identical orders and descriptions yield identical plain-valued `table` (`csv`/`json`) and formatted `workbook` (`.xlsx`) outputs. When no tool executable is found, `cgsx run` refuses with `unavailable`.

## Kind & borders

| Kind | Use when | Does not belong here |
|---|---|---|
| `table.sheet` | Single or multi-sheet structured tables with typed columns, formulas, totals, and named ranges | Standalone charts/cards (`cgsg`), narrative reports (`cgsr`), PDFs (`cgsp`) |
| `table.model` | Financial/quantitative models with separated `Assumptions`, formula sheets, `Scenarios`, and `Checks` | Interactive dashboards (`cgsu`/`cgsw`), slide decks (`cgsd`) |

**Outside `cgsx`**: standalone graphics (`cgsg`), reports (`cgsr`), print PDFs (`cgsp`), decks (`cgsd`), web/UI (`cgsw`/`cgsu`). To embed a chart beside a table, declare `charts` in the brief: `cgsx` contracts `graphic.chart` to `cgsg` via `make.parts`.

## Brief, `cds`, `marks`, and `rough`

- **Schemas**: `schema/table.sheet.brief.json` and `schema/table.model.brief.json` (`cgsx schema <kind>`).
- **Mandatory fields**: `title`, `summary`, `sheets` (`columns`, `rows` unless `rough: true`), `rights` (`holder`, SPDX `license`, `territories`, `audience`), plus `currency` and `assumptions` for `table.model`.
- **Formulas**: Start formula cells with `=` (e.g. `=SUM(B2:B5)`, `=Assumptions!C2*(1+growth_rate)`). Supported functions: `SUM`, `AVERAGE`, `MIN`, `MAX`, `COUNT`, `COUNTA`, `IF`, `AND`, `OR`, `NOT`, `ABS`, `ROUND`, `POWER`, `SQRT`, `LN`, `EXP`, `MOD`, `NPV`, `IRR`, `PMT`, `PV`, `FV`.
- **`cds` categories**: Pass `entries` (`brand`, `look`, `graphic`, `tone`). Without entries, `cgsx` uses `cgsx-neutral-light`. Unfollowed fields are reported in `notFollowed`.
- **Fonts**: the workbook names the look's faces and carries none. A name no shelf has a file for stays and is told in `adjustments`: whoever opens the file without that font sees another one.
- **Marks**: Every work emits `sheet:<id>` and `cell-range:<sheet>!<range>` place marks (`MarkKind::Place`).
- **Rough wholes**: Set `"rough": true` on the order for structure + marks (and rough `graphic.chart` parts) without spending.

## Examples (`brief` payloads)

### `table.sheet`

```json
{
  "title": "Q3 latency summary",
  "summary": "Median and p95 latency per service across Q1-Q3.",
  "tableFormat": "csv",
  "sheets": [
    {
      "id": "latency",
      "name": "Latency",
      "columns": [
        { "id": "service", "header": "Service", "kind": "text" },
        { "id": "q1", "header": "Q1 (ms)", "kind": "integer" },
        { "id": "q2", "header": "Q2 (ms)", "kind": "integer" },
        { "id": "delta", "header": "Delta", "kind": "integer" }
      ],
      "rows": [
        { "service": "API", "q1": 180, "q2": 110, "delta": "=C2-B2" },
        { "service": "Worker", "q1": 95, "q2": 62, "delta": "=C3-B3" }
      ],
      "totals": [
        { "label": "Average", "cells": { "q1": "=AVERAGE(B2:B3)", "q2": "=AVERAGE(C2:C3)", "delta": "=AVERAGE(D2:D3)" } }
      ]
    }
  ],
  "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
}
```

### `table.model`

```json
{
  "title": "Three-year SaaS unit forecast",
  "summary": "Recurring revenue and gross margin driven by seat growth and churn.",
  "currency": "CHF",
  "assumptions": [
    { "id": "start_seats", "label": "Starting paid seats", "value": 120, "unit": "seats" },
    { "id": "annual_growth", "label": "Annual seat growth", "value": 0.35, "unit": "ratio" },
    { "id": "price_per_seat", "label": "Annual price per seat", "value": 240, "unit": "CHF" }
  ],
  "sheets": [
    {
      "id": "revenue",
      "name": "Revenue",
      "columns": [
        { "id": "year", "header": "Year", "kind": "integer" },
        { "id": "seats", "header": "Seats", "kind": "integer" },
        { "id": "arr", "header": "ARR", "kind": "currency" }
      ],
      "rows": [
        { "year": 1, "seats": "=start_seats", "arr": "=B2*price_per_seat" },
        { "year": 2, "seats": "=ROUND(B2*(1+annual_growth),0)", "arr": "=B3*price_per_seat" },
        { "year": 3, "seats": "=ROUND(B3*(1+annual_growth),0)", "arr": "=B4*price_per_seat" }
      ],
      "totals": [
        { "label": "Total ARR", "cells": { "arr": "=SUM(C2:C4)" } }
      ]
    }
  ],
  "checks": [
    { "id": "positive-total", "label": "Total ARR positive", "formula": "=Revenue!C5>0", "expect": "true" }
  ],
  "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
}
```
