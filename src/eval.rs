//! Deterministic spreadsheet formula AST parser, lazy topological evaluator, cycle detector,
//! and CSV/JSON table serializer.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::brief::ColumnType;

/// Evaluated scalar value of a spreadsheet cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum CellValue {
    Empty,
    Bool(bool),
    Number(f64),
    Text(String),
    Error(String),
}

impl CellValue {
    pub fn as_number(&self) -> Option<f64> {
        match self {
            CellValue::Number(n) => Some(*n),
            CellValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            CellValue::Bool(b) => Some(*b),
            CellValue::Number(n) => Some(*n != 0.0),
            _ => None,
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, CellValue::Error(_))
    }

    pub fn display_plain(&self, number_format: &str) -> String {
        match self {
            CellValue::Empty => String::new(),
            CellValue::Bool(b) => {
                if *b {
                    "TRUE".to_owned()
                } else {
                    "FALSE".to_owned()
                }
            }
            CellValue::Number(n) => format_number(*n, number_format),
            CellValue::Text(s) | CellValue::Error(s) => s.clone(),
        }
    }
}

/// Formats a numeric value according to `cdsg`'s `number-format` setting without losing
/// precision on rates/ratios.
pub fn format_number(n: f64, number_format: &str) -> String {
    if !n.is_finite() {
        return "#NUM!".to_owned();
    }
    let clean = if n.abs() < 1e-12 { 0.0 } else { n };
    match number_format {
        "scientific" => format!("{clean:.3e}"),
        "compact-si" => {
            let abs = clean.abs();
            if abs >= 1_000_000_000.0 {
                format!("{:.2}G", clean / 1_000_000_000.0)
            } else if abs >= 1_000_000.0 {
                format!("{:.2}M", clean / 1_000_000.0)
            } else if abs >= 1_000.0 {
                format!("{:.1}k", clean / 1_000.0)
            } else {
                trim_decimal(clean, 6)
            }
        }
        "grouped" => {
            let raw = trim_decimal(clean, 6);
            let (neg, unsigned) = match raw.strip_prefix('-') {
                Some(rest) => ("-", rest),
                None => ("", raw.as_str()),
            };
            let (int_part, frac_part) = unsigned.split_once('.').unwrap_or((unsigned, ""));
            let grouped = group_thousands(int_part);
            if frac_part.is_empty() {
                format!("{neg}{grouped}")
            } else {
                format!("{neg}{grouped}.{frac_part}")
            }
        }
        _ => trim_decimal(clean, 6),
    }
}

/// Formats a cell value honouring column type (`Percent`, `Integer`, etc.), explicit cell/column
/// format string, and `graphic.number-format`.
pub fn format_cell_display(
    val: &CellValue,
    col_kind: ColumnType,
    cell_format: Option<&str>,
    number_format: &str,
) -> String {
    match val {
        CellValue::Number(n) => {
            if !n.is_finite() {
                return "#NUM!".to_owned();
            }
            let clean = if n.abs() < 1e-12 { 0.0 } else { *n };
            let is_pct =
                col_kind == ColumnType::Percent || cell_format.is_some_and(|f| f.contains('%'));
            if is_pct {
                let pct = clean * 100.0;
                return format!("{}%", trim_decimal(pct, 4));
            }
            if col_kind == ColumnType::Integer {
                let rounded = clean.round();
                if (clean - rounded).abs() < 1e-6 {
                    return format_number(rounded, number_format);
                }
            }
            format_number(clean, number_format)
        }
        _ => val.display_plain(number_format),
    }
}

fn trim_decimal(n: f64, max_places: usize) -> String {
    if (n - n.round()).abs() < 1e-9 && n.abs() < 1e15 {
        return format!("{}", n.round() as i64);
    }
    let s = format!("{n:.max_places$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

fn group_thousands(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// Converts a 1-based column index (`1 -> A`, `27 -> AA`).
pub fn col_to_letters(mut col: u32) -> String {
    let mut chars = Vec::new();
    while col > 0 {
        let rem = (col - 1) % 26;
        chars.push((b'A' + rem as u8) as char);
        col = (col - 1) / 26;
    }
    chars.into_iter().rev().collect()
}

/// Parses column letters into a 1-based column index (`A -> 1`).
pub fn letters_to_col(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut col = 0u32;
    for b in s.bytes() {
        let v = (b.to_ascii_uppercase() - b'A') as u32 + 1;
        col = col * 26 + v;
    }
    (1..=16_384).contains(&col).then_some(col)
}

/// Formats 1-based `(col, row)` as `"A1"`.
pub fn format_a1(col: u32, row: u32) -> String {
    format!("{}{row}", col_to_letters(col))
}

/// Parses `"$B$12"` or `"B12"` into 1-based `(col, row)`.
pub fn parse_a1(raw: &str) -> Option<(u32, u32)> {
    let s = raw.trim();
    let s = s.strip_prefix('$').unwrap_or(s);
    let split = s.find(|c: char| !c.is_ascii_alphabetic())?;
    let col = letters_to_col(&s[..split])?;
    let rest = s[split..].strip_prefix('$').unwrap_or(&s[split..]);
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row: u32 = rest.parse().ok()?;
    (1..=1_048_576).contains(&row).then_some((col, row))
}

/// One cell grid input before evaluation.
#[derive(Clone, Debug)]
pub struct GridCellInput {
    pub col: u32,
    pub row: u32,
    pub formula: Option<String>,
    pub literal: CellValue,
}

/// Grid coordinates for a named range or assumption (`(sheet_idx, col1, row1, col2, row2)`).
#[derive(Clone, Debug)]
pub struct NamedTarget {
    pub sheet_idx: usize,
    pub col1: u32,
    pub row1: u32,
    pub col2: u32,
    pub row2: u32,
}

/// Evaluates all formula cells across `sheets` (detecting cycles and Excel errors).
pub fn evaluate_workbook(
    sheets: &[(String, Vec<GridCellInput>)],
    named: &BTreeMap<String, NamedTarget>,
) -> Vec<BTreeMap<(u32, u32), CellValue>> {
    let mut sheet_by_name: BTreeMap<String, usize> = BTreeMap::new();
    let mut grids: Vec<BTreeMap<(u32, u32), GridCellInput>> = Vec::with_capacity(sheets.len());
    for (idx, (name, cells)) in sheets.iter().enumerate() {
        sheet_by_name.insert(name.to_ascii_lowercase(), idx);
        let mut map = BTreeMap::new();
        for c in cells {
            map.insert((c.col, c.row), c.clone());
        }
        grids.push(map);
    }

    let named_lower: BTreeMap<String, NamedTarget> = named
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
        .collect();

    let mut ctx = EvalContext {
        sheet_by_name,
        grids,
        named: named_lower,
        cache: BTreeMap::new(),
        visiting: BTreeSet::new(),
    };

    let coords: Vec<(usize, u32, u32)> = ctx
        .grids
        .iter()
        .enumerate()
        .flat_map(|(si, map)| map.keys().map(move |&(c, r)| (si, c, r)))
        .collect();

    for (si, col, row) in coords {
        let _ = ctx.eval_cell(si, col, row);
    }

    let mut out = vec![BTreeMap::new(); sheets.len()];
    for ((si, col, row), val) in ctx.cache {
        out[si].insert((col, row), val);
    }
    out
}

struct EvalContext {
    sheet_by_name: BTreeMap<String, usize>,
    grids: Vec<BTreeMap<(u32, u32), GridCellInput>>,
    named: BTreeMap<String, NamedTarget>,
    cache: BTreeMap<(usize, u32, u32), CellValue>,
    visiting: BTreeSet<(usize, u32, u32)>,
}

impl EvalContext {
    fn eval_cell(&mut self, sheet_idx: usize, col: u32, row: u32) -> CellValue {
        let key = (sheet_idx, col, row);
        if let Some(v) = self.cache.get(&key) {
            return v.clone();
        }
        let Some(cell) = self
            .grids
            .get(sheet_idx)
            .and_then(|g| g.get(&(col, row)))
            .cloned()
        else {
            return CellValue::Empty;
        };
        let val = match &cell.formula {
            None => cell.literal.clone(),
            Some(formula) => {
                if !self.visiting.insert(key) {
                    return CellValue::Error("#CIRC!".to_owned());
                }
                let expr = formula.trim().strip_prefix('=').unwrap_or(formula).trim();
                let res = self.eval_expr_str(sheet_idx, expr);
                self.visiting.remove(&key);
                res
            }
        };
        self.cache.insert(key, val.clone());
        val
    }

    fn eval_expr_str(&mut self, current_sheet: usize, expr: &str) -> CellValue {
        let tokens = match tokenize(expr) {
            Ok(t) => t,
            Err(err) => return CellValue::Error(err),
        };
        let mut parser = AstParser {
            tokens: &tokens,
            pos: 0,
        };
        let ast = match parser.parse_expr() {
            Ok(ast) if parser.pos == parser.tokens.len() => ast,
            Ok(_) => return CellValue::Error("#VALUE!".to_owned()),
            Err(e) => return CellValue::Error(e),
        };
        match self.eval_ast(current_sheet, &ast) {
            Ok(v) => v.into_scalar(),
            Err(e) => CellValue::Error(e),
        }
    }

    fn eval_ast(&mut self, current_sheet: usize, expr: &Expr) -> Result<EvalVal, String> {
        match expr {
            Expr::Number(n) => Ok(EvalVal::Scalar(CellValue::Number(*n))),
            Expr::Str(s) => Ok(EvalVal::Scalar(CellValue::Text(s.clone()))),
            Expr::Bool(b) => Ok(EvalVal::Scalar(CellValue::Bool(*b))),
            Expr::Percent(inner) => {
                let n = to_num(&self.eval_ast(current_sheet, inner)?.into_scalar())?;
                Ok(EvalVal::Scalar(CellValue::Number(n / 100.0)))
            }
            Expr::Unary { op, inner } => {
                let v = to_num(&self.eval_ast(current_sheet, inner)?.into_scalar())?;
                let res = match op {
                    UnaryOp::Plus => v,
                    UnaryOp::Minus => -v,
                };
                Ok(EvalVal::Scalar(CellValue::Number(res)))
            }
            Expr::Binary { op, lhs, rhs } => {
                let a = self.eval_ast(current_sheet, lhs)?.into_scalar();
                let b = self.eval_ast(current_sheet, rhs)?.into_scalar();
                match op {
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        Ok(EvalVal::Scalar(compare_vals(*op, &a, &b)?))
                    }
                    BinOp::Amp => {
                        if let CellValue::Error(e) = a {
                            return Err(e);
                        }
                        if let CellValue::Error(e) = b {
                            return Err(e);
                        }
                        Ok(EvalVal::Scalar(CellValue::Text(format!(
                            "{}{}",
                            a.display_plain("plain"),
                            b.display_plain("plain")
                        ))))
                    }
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Pow => {
                        let x = to_num(&a)?;
                        let y = to_num(&b)?;
                        let res = match op {
                            BinOp::Add => x + y,
                            BinOp::Sub => x - y,
                            BinOp::Mul => x * y,
                            BinOp::Div => {
                                if y == 0.0 {
                                    return Err("#DIV/0!".to_owned());
                                }
                                x / y
                            }
                            BinOp::Pow => x.powf(y),
                            _ => unreachable!(),
                        };
                        if !res.is_finite() {
                            return Err("#NUM!".to_owned());
                        }
                        Ok(EvalVal::Scalar(CellValue::Number(res)))
                    }
                }
            }
            Expr::Ref { sheet, ident } => {
                let sheet_idx = self.resolve_sheet(current_sheet, sheet.as_deref())?;
                if let Some((c, r)) = parse_a1(ident) {
                    return Ok(EvalVal::Scalar(self.eval_cell(sheet_idx, c, r)));
                }
                if let Some(target) = self.named.get(&ident.to_ascii_lowercase()).cloned() {
                    let vals = self.collect_range(
                        target.sheet_idx,
                        target.col1,
                        target.row1,
                        target.col2,
                        target.row2,
                    );
                    if target.col1 == target.col2 && target.row1 == target.row2 {
                        return Ok(EvalVal::Scalar(
                            vals.into_iter().next().unwrap_or(CellValue::Empty),
                        ));
                    }
                    return Ok(EvalVal::Range(vals));
                }
                Err("#NAME?".to_owned())
            }
            Expr::Range { sheet, start, end } => {
                let sheet_idx = self.resolve_sheet(current_sheet, sheet.as_deref())?;
                let (c1, r1) = parse_a1(start).ok_or_else(|| "#REF!".to_owned())?;
                let (c2, r2) = parse_a1(end).ok_or_else(|| "#REF!".to_owned())?;
                let vals =
                    self.collect_range(sheet_idx, c1.min(c2), r1.min(r2), c1.max(c2), r1.max(r2));
                Ok(EvalVal::Range(vals))
            }
            Expr::Call { name, args } => self.eval_fn(current_sheet, name, args),
        }
    }

    fn resolve_sheet(&self, current: usize, explicit: Option<&str>) -> Result<usize, String> {
        match explicit {
            None => Ok(current),
            Some(name) => self
                .sheet_by_name
                .get(&name.to_ascii_lowercase())
                .copied()
                .ok_or_else(|| "#REF!".to_owned()),
        }
    }

    /// Collects only populated cells inside `(c_lo..=c_hi, r_lo..=r_hi)` so sparse whole-column
    /// ranges such as `A1:A1048576` never iterate over millions of empty cells.
    fn collect_range(
        &mut self,
        sheet_idx: usize,
        c_lo: u32,
        r_lo: u32,
        c_hi: u32,
        r_hi: u32,
    ) -> Vec<CellValue> {
        let Some(grid) = self.grids.get(sheet_idx) else {
            return Vec::new();
        };
        let coords: Vec<(u32, u32)> = grid
            .range((c_lo, 0)..=(c_hi, u32::MAX))
            .filter_map(|(&(c, r), _)| (r >= r_lo && r <= r_hi).then_some((c, r)))
            .collect();
        let mut vals = Vec::with_capacity(coords.len());
        for (c, r) in coords {
            vals.push(self.eval_cell(sheet_idx, c, r));
        }
        vals
    }

    fn eval_fn(
        &mut self,
        current_sheet: usize,
        name: &str,
        arg_exprs: &[Expr],
    ) -> Result<EvalVal, String> {
        let upper = name.to_ascii_uppercase();
        if upper == "IF" {
            if !(2..=3).contains(&arg_exprs.len()) {
                return Err("#VALUE!".to_owned());
            }
            let cond = match self.eval_ast(current_sheet, &arg_exprs[0])?.into_scalar() {
                CellValue::Error(e) => return Err(e),
                v => v.as_bool().ok_or_else(|| "#VALUE!".to_owned())?,
            };
            return if cond {
                self.eval_ast(current_sheet, &arg_exprs[1])
            } else if arg_exprs.len() == 3 {
                self.eval_ast(current_sheet, &arg_exprs[2])
            } else {
                Ok(EvalVal::Scalar(CellValue::Bool(false)))
            };
        }

        let mut args = Vec::with_capacity(arg_exprs.len());
        for e in arg_exprs {
            args.push(self.eval_ast(current_sheet, e)?);
        }

        match upper.as_str() {
            "SUM" => {
                let nums = collect_nums(&args)?;
                Ok(EvalVal::Scalar(CellValue::Number(nums.iter().sum())))
            }
            "AVERAGE" => {
                let nums = collect_nums(&args)?;
                if nums.is_empty() {
                    return Err("#DIV/0!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(
                    nums.iter().sum::<f64>() / nums.len() as f64,
                )))
            }
            "MIN" => {
                let nums = collect_nums(&args)?;
                let min = nums.into_iter().reduce(f64::min).unwrap_or(0.0);
                Ok(EvalVal::Scalar(CellValue::Number(min)))
            }
            "MAX" => {
                let nums = collect_nums(&args)?;
                let max = nums.into_iter().reduce(f64::max).unwrap_or(0.0);
                Ok(EvalVal::Scalar(CellValue::Number(max)))
            }
            "COUNT" => {
                let nums = collect_nums(&args)?;
                Ok(EvalVal::Scalar(CellValue::Number(nums.len() as f64)))
            }
            "COUNTA" => {
                let mut all = Vec::new();
                for a in &args {
                    a.push_all(&mut all);
                }
                let count = all
                    .iter()
                    .filter(|v| !matches!(v, CellValue::Empty))
                    .count();
                Ok(EvalVal::Scalar(CellValue::Number(count as f64)))
            }
            "AND" => {
                let mut all = Vec::new();
                for a in &args {
                    a.push_all(&mut all);
                }
                for v in all {
                    if let CellValue::Error(e) = v {
                        return Err(e);
                    }
                    if let Some(b) = v.as_bool()
                        && !b
                    {
                        return Ok(EvalVal::Scalar(CellValue::Bool(false)));
                    }
                }
                Ok(EvalVal::Scalar(CellValue::Bool(true)))
            }
            "OR" => {
                let mut all = Vec::new();
                for a in &args {
                    a.push_all(&mut all);
                }
                for v in all {
                    if let CellValue::Error(e) = v {
                        return Err(e);
                    }
                    if let Some(b) = v.as_bool()
                        && b
                    {
                        return Ok(EvalVal::Scalar(CellValue::Bool(true)));
                    }
                }
                Ok(EvalVal::Scalar(CellValue::Bool(false)))
            }
            "NOT" => {
                if args.len() != 1 {
                    return Err("#VALUE!".to_owned());
                }
                let b = match args[0].clone().into_scalar() {
                    CellValue::Error(e) => return Err(e),
                    v => v.as_bool().ok_or_else(|| "#VALUE!".to_owned())?,
                };
                Ok(EvalVal::Scalar(CellValue::Bool(!b)))
            }
            "ABS" => {
                if args.len() != 1 {
                    return Err("#VALUE!".to_owned());
                }
                let x = to_num(&args[0].clone().into_scalar())?;
                Ok(EvalVal::Scalar(CellValue::Number(x.abs())))
            }
            "SQRT" => {
                if args.len() != 1 {
                    return Err("#VALUE!".to_owned());
                }
                let x = to_num(&args[0].clone().into_scalar())?;
                if x < 0.0 {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(x.sqrt())))
            }
            "LN" => {
                if args.len() != 1 {
                    return Err("#VALUE!".to_owned());
                }
                let x = to_num(&args[0].clone().into_scalar())?;
                if x <= 0.0 {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(x.ln())))
            }
            "ISLOGICAL" => {
                if args.len() != 1 {
                    return Err("#VALUE!".to_owned());
                }
                let is_bool = matches!(args[0].clone().into_scalar(), CellValue::Bool(_));
                Ok(EvalVal::Scalar(CellValue::Bool(is_bool)))
            }
            "EXP" => {
                if args.len() != 1 {
                    return Err("#VALUE!".to_owned());
                }
                let x = to_num(&args[0].clone().into_scalar())?;
                let res = x.exp();
                if !res.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(res)))
            }
            "POWER" => {
                if args.len() != 2 {
                    return Err("#VALUE!".to_owned());
                }
                let x = to_num(&args[0].clone().into_scalar())?;
                let y = to_num(&args[1].clone().into_scalar())?;
                let res = x.powf(y);
                if !res.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(res)))
            }
            "MOD" => {
                if args.len() != 2 {
                    return Err("#VALUE!".to_owned());
                }
                let x = to_num(&args[0].clone().into_scalar())?;
                let y = to_num(&args[1].clone().into_scalar())?;
                if y == 0.0 {
                    return Err("#DIV/0!".to_owned());
                }
                let res = x - y * (x / y).floor();
                if !res.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(res)))
            }
            "ROUND" => {
                if args.len() != 2 {
                    return Err("#VALUE!".to_owned());
                }
                let x = to_num(&args[0].clone().into_scalar())?;
                let d_raw = to_num(&args[1].clone().into_scalar())?;
                if !d_raw.is_finite() || d_raw.abs() > 300.0 {
                    return Err("#NUM!".to_owned());
                }
                let digits = d_raw.round() as i32;
                let factor = 10f64.powi(digits);
                let res = (x * factor).round() / factor;
                if !res.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(res)))
            }
            "NPV" => {
                if args.len() < 2 {
                    return Err("#VALUE!".to_owned());
                }
                let rate = to_num(&args[0].clone().into_scalar())?;
                if rate <= -1.0 {
                    return Err("#NUM!".to_owned());
                }
                let flows = collect_nums(&args[1..])?;
                let npv: f64 = flows
                    .iter()
                    .enumerate()
                    .map(|(t, cf)| cf / (1.0 + rate).powi((t + 1) as i32))
                    .sum();
                if !npv.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(npv)))
            }
            "PMT" => {
                if args.len() != 3 {
                    return Err("#VALUE!".to_owned());
                }
                let rate = to_num(&args[0].clone().into_scalar())?;
                let nper = to_num(&args[1].clone().into_scalar())?;
                let pv = to_num(&args[2].clone().into_scalar())?;
                if nper == 0.0 || rate <= -1.0 {
                    return Err("#NUM!".to_owned());
                }
                let pmt = if rate.abs() < 1e-12 {
                    -pv / nper
                } else {
                    let factor = (1.0 + rate).powf(nper);
                    let denom = factor - 1.0;
                    if !factor.is_finite() || !denom.is_finite() || denom == 0.0 {
                        return Err("#NUM!".to_owned());
                    }
                    -(pv * rate * factor) / denom
                };
                if !pmt.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(pmt)))
            }
            "PV" => {
                if args.len() != 3 {
                    return Err("#VALUE!".to_owned());
                }
                let rate = to_num(&args[0].clone().into_scalar())?;
                let nper = to_num(&args[1].clone().into_scalar())?;
                let pmt = to_num(&args[2].clone().into_scalar())?;
                if rate <= -1.0 {
                    return Err("#NUM!".to_owned());
                }
                let pv = if rate.abs() < 1e-12 {
                    -pmt * nper
                } else {
                    -pmt * (1.0 - (1.0 + rate).powf(-nper)) / rate
                };
                if !pv.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(pv)))
            }
            "FV" => {
                if args.len() != 3 {
                    return Err("#VALUE!".to_owned());
                }
                let rate = to_num(&args[0].clone().into_scalar())?;
                let nper = to_num(&args[1].clone().into_scalar())?;
                let pmt = to_num(&args[2].clone().into_scalar())?;
                if rate <= -1.0 {
                    return Err("#NUM!".to_owned());
                }
                let fv = if rate.abs() < 1e-12 {
                    -pmt * nper
                } else {
                    -pmt * ((1.0 + rate).powf(nper) - 1.0) / rate
                };
                if !fv.is_finite() {
                    return Err("#NUM!".to_owned());
                }
                Ok(EvalVal::Scalar(CellValue::Number(fv)))
            }
            "IRR" => {
                if !(1..=2).contains(&args.len()) {
                    return Err("#VALUE!".to_owned());
                }
                let flows = collect_nums(&args[..1])?;
                if !flows.iter().any(|&v| v > 0.0) || !flows.iter().any(|&v| v < 0.0) {
                    return Err("#NUM!".to_owned());
                }
                let mut r = if args.len() == 2 {
                    to_num(&args[1].clone().into_scalar())?
                } else {
                    0.1
                };
                if !r.is_finite() || r <= -1.0 {
                    return Err("#NUM!".to_owned());
                }
                for _ in 0..80 {
                    let mut f = 0.0;
                    let mut df = 0.0;
                    for (t, cf) in flows.iter().enumerate() {
                        let denom = (1.0 + r).powi(t as i32);
                        f += cf / denom;
                        if t > 0 {
                            df -= (t as f64) * cf / ((1.0 + r).powi((t + 1) as i32));
                        }
                    }
                    if f.is_finite() && f.abs() < 1e-9 {
                        return Ok(EvalVal::Scalar(CellValue::Number(r)));
                    }
                    if !df.is_finite() || df.abs() < 1e-12 {
                        break;
                    }
                    let next = r - f / df;
                    if !next.is_finite() || next <= -0.9999 {
                        break;
                    }
                    r = next;
                }
                Err("#NUM!".to_owned())
            }
            _ => Err("#NAME?".to_owned()),
        }
    }
}

#[derive(Clone, Debug)]
enum EvalVal {
    Scalar(CellValue),
    Range(Vec<CellValue>),
}

impl EvalVal {
    fn into_scalar(self) -> CellValue {
        match self {
            EvalVal::Scalar(v) => v,
            EvalVal::Range(vs) => vs.into_iter().next().unwrap_or(CellValue::Empty),
        }
    }

    fn push_all(&self, out: &mut Vec<CellValue>) {
        match self {
            EvalVal::Scalar(v) => out.push(v.clone()),
            EvalVal::Range(vs) => out.extend(vs.iter().cloned()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnaryOp {
    Plus,
    Minus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Amp,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug)]
enum Expr {
    Number(f64),
    Str(String),
    Bool(bool),
    Percent(Box<Expr>),
    Unary {
        op: UnaryOp,
        inner: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Ref {
        sheet: Option<String>,
        ident: String,
    },
    Range {
        sheet: Option<String>,
        start: String,
        end: String,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Str(String),
    Ident(String),
    SheetPrefix(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Amp,
    Percent,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LParen,
    RParen,
    Comma,
    Colon,
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    let mut tokens = Vec::new();
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            '-' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            '*' => {
                tokens.push(Token::Star);
                i += 1;
            }
            '/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            '^' => {
                tokens.push(Token::Caret);
                i += 1;
            }
            '&' => {
                tokens.push(Token::Amp);
                i += 1;
            }
            '%' => {
                tokens.push(Token::Percent);
                i += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            ',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            ':' => {
                tokens.push(Token::Colon);
                i += 1;
            }
            '=' => {
                tokens.push(Token::Eq);
                i += 1;
            }
            '<' => {
                if chars.get(i + 1) == Some(&'>') {
                    tokens.push(Token::Ne);
                    i += 2;
                } else if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::Le);
                    i += 2;
                } else {
                    tokens.push(Token::Lt);
                    i += 1;
                }
            }
            '>' => {
                if chars.get(i + 1) == Some(&'=') {
                    tokens.push(Token::Ge);
                    i += 2;
                } else {
                    tokens.push(Token::Gt);
                    i += 1;
                }
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == '"' {
                        if chars.get(i + 1) == Some(&'"') {
                            s.push('"');
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        s.push(chars[i]);
                        i += 1;
                    }
                }
                if !closed {
                    return Err("#VALUE!".to_owned());
                }
                tokens.push(Token::Str(s));
            }
            '\'' => {
                i += 1;
                let mut name = String::new();
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == '\'' {
                        if chars.get(i + 1) == Some(&'\'') {
                            name.push('\'');
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        name.push(chars[i]);
                        i += 1;
                    }
                }
                if !closed || chars.get(i) != Some(&'!') {
                    return Err("#REF!".to_owned());
                }
                i += 1;
                tokens.push(Token::SheetPrefix(name));
            }
            c if c.is_ascii_digit()
                || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) =>
            {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                    i += 1;
                    if i < chars.len() && matches!(chars[i], '+' | '-') {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let raw: String = chars[start..i].iter().collect();
                let num: f64 = raw.parse().map_err(|_| "#VALUE!".to_owned())?;
                tokens.push(Token::Number(num));
            }
            c if c.is_ascii_alphabetic() || c == '_' || c == '$' => {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '$' | '.'))
                {
                    i += 1;
                }
                let ident: String = chars[start..i].iter().collect();
                if chars.get(i) == Some(&'!') {
                    i += 1;
                    tokens.push(Token::SheetPrefix(ident));
                } else {
                    tokens.push(Token::Ident(ident));
                }
            }
            _ => return Err("#VALUE!".to_owned()),
        }
    }
    Ok(tokens)
}

struct AstParser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> AstParser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.parse_cmp()
    }

    fn parse_cmp(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_concat()?;
        while let Some(op) = self.peek().cloned() {
            let bin = match op {
                Token::Eq => BinOp::Eq,
                Token::Ne => BinOp::Ne,
                Token::Lt => BinOp::Lt,
                Token::Le => BinOp::Le,
                Token::Gt => BinOp::Gt,
                Token::Ge => BinOp::Ge,
                _ => break,
            };
            self.next();
            let rhs = self.parse_concat()?;
            lhs = Expr::Binary {
                op: bin,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_concat(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_add()?;
        while self.peek() == Some(&Token::Amp) {
            self.next();
            let rhs = self.parse_add()?;
            lhs = Expr::Binary {
                op: BinOp::Amp,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_mul()?;
        while let Some(op) = self.peek().cloned() {
            let bin = match op {
                Token::Plus => BinOp::Add,
                Token::Minus => BinOp::Sub,
                _ => break,
            };
            self.next();
            let rhs = self.parse_mul()?;
            lhs = Expr::Binary {
                op: bin,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, String> {
        let mut lhs = self.parse_pow()?;
        while let Some(op) = self.peek().cloned() {
            let bin = match op {
                Token::Star => BinOp::Mul,
                Token::Slash => BinOp::Div,
                _ => break,
            };
            self.next();
            let rhs = self.parse_pow()?;
            lhs = Expr::Binary {
                op: bin,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_pow(&mut self) -> Result<Expr, String> {
        let lhs = self.parse_unary()?;
        if self.peek() == Some(&Token::Caret) {
            self.next();
            let rhs = self.parse_pow()?;
            Ok(Expr::Binary {
                op: BinOp::Pow,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            })
        } else {
            Ok(lhs)
        }
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Token::Plus) => {
                self.next();
                Ok(Expr::Unary {
                    op: UnaryOp::Plus,
                    inner: Box::new(self.parse_unary()?),
                })
            }
            Some(Token::Minus) => {
                self.next();
                Ok(Expr::Unary {
                    op: UnaryOp::Minus,
                    inner: Box::new(self.parse_unary()?),
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut val = self.parse_primary()?;
        while self.peek() == Some(&Token::Percent) {
            self.next();
            val = Expr::Percent(Box::new(val));
        }
        Ok(val)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Str(s)) => Ok(Expr::Str(s)),
            Some(Token::LParen) => {
                let inner = self.parse_expr()?;
                if self.next() != Some(Token::RParen) {
                    return Err("#VALUE!".to_owned());
                }
                Ok(inner)
            }
            Some(Token::SheetPrefix(sheet_name)) => {
                let Some(Token::Ident(id)) = self.next() else {
                    return Err("#REF!".to_owned());
                };
                self.parse_ref_or_range(Some(sheet_name), id)
            }
            Some(Token::Ident(ident)) => {
                if self.peek() == Some(&Token::LParen) {
                    self.next();
                    let mut args = Vec::new();
                    if self.peek() != Some(&Token::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            match self.peek() {
                                Some(Token::Comma) => {
                                    self.next();
                                }
                                Some(Token::RParen) => break,
                                _ => return Err("#VALUE!".to_owned()),
                            }
                        }
                    }
                    self.next();
                    Ok(Expr::Call { name: ident, args })
                } else if ident.eq_ignore_ascii_case("TRUE") {
                    Ok(Expr::Bool(true))
                } else if ident.eq_ignore_ascii_case("FALSE") {
                    Ok(Expr::Bool(false))
                } else {
                    self.parse_ref_or_range(None, ident)
                }
            }
            _ => Err("#VALUE!".to_owned()),
        }
    }

    fn parse_ref_or_range(&mut self, sheet: Option<String>, ident: String) -> Result<Expr, String> {
        if self.peek() == Some(&Token::Colon) {
            self.next();
            let Some(Token::Ident(end_ident)) = self.next() else {
                return Err("#REF!".to_owned());
            };
            Ok(Expr::Range {
                sheet,
                start: ident,
                end: end_ident,
            })
        } else {
            Ok(Expr::Ref { sheet, ident })
        }
    }
}

fn to_num(val: &CellValue) -> Result<f64, String> {
    match val {
        CellValue::Empty => Ok(0.0),
        CellValue::Number(n) => Ok(*n),
        CellValue::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        CellValue::Error(e) => Err(e.clone()),
        CellValue::Text(s) => s.trim().parse::<f64>().map_err(|_| "#VALUE!".to_owned()),
    }
}

fn collect_nums(args: &[EvalVal]) -> Result<Vec<f64>, String> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            EvalVal::Scalar(CellValue::Error(e)) => return Err(e.clone()),
            EvalVal::Scalar(CellValue::Empty) => {}
            EvalVal::Scalar(v) => out.push(to_num(v)?),
            EvalVal::Range(vs) => {
                for v in vs {
                    match v {
                        CellValue::Error(e) => return Err(e.clone()),
                        CellValue::Number(n) => out.push(*n),
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(out)
}

fn compare_vals(op: BinOp, a: &CellValue, b: &CellValue) -> Result<CellValue, String> {
    if let CellValue::Error(e) = a {
        return Err(e.clone());
    }
    if let CellValue::Error(e) = b {
        return Err(e.clone());
    }
    let ord = match (a, b) {
        (CellValue::Empty, CellValue::Empty) => std::cmp::Ordering::Equal,
        (CellValue::Number(x), CellValue::Number(y)) => cmp_f64(*x, *y),
        (CellValue::Empty, CellValue::Number(y)) => cmp_f64(0.0, *y),
        (CellValue::Number(x), CellValue::Empty) => cmp_f64(*x, 0.0),
        (CellValue::Bool(x), CellValue::Bool(y)) => x.cmp(y),
        (CellValue::Empty, CellValue::Bool(y)) => false.cmp(y),
        (CellValue::Bool(x), CellValue::Empty) => x.cmp(&false),
        _ => a
            .display_plain("plain")
            .to_ascii_lowercase()
            .cmp(&b.display_plain("plain").to_ascii_lowercase()),
    };
    let ans = match op {
        BinOp::Eq => ord == std::cmp::Ordering::Equal,
        BinOp::Ne => ord != std::cmp::Ordering::Equal,
        BinOp::Lt => ord == std::cmp::Ordering::Less,
        BinOp::Le => ord != std::cmp::Ordering::Greater,
        BinOp::Gt => ord == std::cmp::Ordering::Greater,
        BinOp::Ge => ord != std::cmp::Ordering::Less,
        _ => false,
    };
    Ok(CellValue::Bool(ans))
}

fn cmp_f64(x: f64, y: f64) -> std::cmp::Ordering {
    if (x - y).abs() < 1e-12 {
        std::cmp::Ordering::Equal
    } else if x < y {
        std::cmp::Ordering::Less
    } else {
        std::cmp::Ordering::Greater
    }
}

/// Escapes one field per RFC 4180.
pub fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}
