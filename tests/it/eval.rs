use std::collections::BTreeMap;

use cgs_design::number::Numbers;
use cgsx::brief::ColumnType;
use cgsx::eval::{
    CellValue, GridCellInput, NamedTarget, evaluate_workbook, format_a1, format_cell_display,
    parse_a1,
};
use cgsx::style::ResolvedTableStyle;

fn cell(col: u32, row: u32, val: CellValue) -> GridCellInput {
    GridCellInput {
        col,
        row,
        formula: None,
        literal: val,
    }
}

fn fcell(col: u32, row: u32, formula: &str) -> GridCellInput {
    GridCellInput {
        col,
        row,
        formula: Some(formula.to_owned()),
        literal: CellValue::Empty,
    }
}

#[test]
fn evaluator_computes_arithmetic_financial_and_cross_sheet_formulas() {
    let mut named = BTreeMap::new();
    named.insert(
        "rate".to_owned(),
        NamedTarget {
            sheet_idx: 0,
            col1: 2,
            row1: 2,
            col2: 2,
            row2: 2,
        },
    );

    let sheets = vec![
        (
            "Assumptions".to_owned(),
            vec![
                cell(1, 1, CellValue::Text("Driver".to_owned())),
                cell(2, 1, CellValue::Text("Val".to_owned())),
                cell(1, 2, CellValue::Text("Discount".to_owned())),
                cell(2, 2, CellValue::Number(0.10)),
            ],
        ),
        (
            "Model".to_owned(),
            vec![
                cell(1, 1, CellValue::Text("CF".to_owned())),
                cell(1, 2, CellValue::Number(-100.0)),
                cell(1, 3, CellValue::Number(60.0)),
                cell(1, 4, CellValue::Number(70.0)),
                fcell(2, 2, "=SUM(A2:A4)"),
                fcell(2, 3, "=A2+NPV(rate,A3:A4)"),
                fcell(2, 4, "=IRR(A2:A4)"),
                fcell(2, 5, "=-PMT(0.06/12,12,1200)"),
                fcell(2, 6, "=IF(B2>0,\"OK\",\"BAD\")"),
                fcell(2, 7, "=ROUND(AVERAGE(A3:A4),2)"),
            ],
        ),
    ];

    let evaluated = evaluate_workbook(&sheets, &named);
    assert_eq!(evaluated[1][&(2, 2)], CellValue::Number(30.0));
    let CellValue::Number(npv) = evaluated[1][&(2, 3)] else {
        panic!("expected NPV number");
    };
    assert!((npv - 12.396_694).abs() < 1e-4, "npv={npv}");
    let CellValue::Number(irr) = evaluated[1][&(2, 4)] else {
        panic!("expected IRR number");
    };
    assert!((irr - 0.188_819_44).abs() < 1e-6, "irr={irr}");
    let CellValue::Number(pmt) = evaluated[1][&(2, 5)] else {
        panic!("expected PMT number");
    };
    assert!((pmt - 103.2797).abs() < 1e-2, "pmt={pmt}");
    assert_eq!(evaluated[1][&(2, 6)], CellValue::Text("OK".to_owned()));
    assert_eq!(evaluated[1][&(2, 7)], CellValue::Number(65.0));
}

#[test]
fn evaluator_detects_cycles_div_zero_and_unknown_refs() {
    let sheets = vec![(
        "Sheet1".to_owned(),
        vec![
            fcell(1, 1, "=B1+1"),
            fcell(2, 1, "=A1+1"),
            fcell(1, 2, "=10/0"),
            fcell(1, 3, "=unknown_name"),
            fcell(1, 4, "=MissingSheet!A1"),
        ],
    )];
    let evaluated = evaluate_workbook(&sheets, &BTreeMap::new());
    assert_eq!(evaluated[0][&(1, 1)], CellValue::Error("#CIRC!".to_owned()));
    assert_eq!(
        evaluated[0][&(1, 2)],
        CellValue::Error("#DIV/0!".to_owned())
    );
    assert_eq!(evaluated[0][&(1, 3)], CellValue::Error("#NAME?".to_owned()));
    assert_eq!(evaluated[0][&(1, 4)], CellValue::Error("#REF!".to_owned()));
}

#[test]
fn a1_coordinates_and_number_formats_match_spec() {
    assert_eq!(format_a1(1, 1), "A1");
    assert_eq!(format_a1(27, 12), "AA12");
    assert_eq!(parse_a1("$AA$12"), Some((27, 12)));

    assert_eq!(shown(123456.78, "grouped"), "123,456.78");
    assert_eq!(shown(0.045, "grouped"), "0.045");
    assert_eq!(shown(123456.78, "plain"), "123456.78");
    assert_eq!(shown(1500000.0, "compact-si"), "1.50M");
    assert_eq!(shown(1234.0, "scientific"), "1.234e3");
    assert_eq!(
        format_cell_display(
            &CellValue::Number(0.035),
            ColumnType::Percent,
            None,
            &numbers("grouped")
        ),
        "3.5%"
    );
}

/// The writer of an English workbook whose design asks for this form.
fn numbers(number_format: &str) -> Numbers {
    let mut style = ResolvedTableStyle::resolve(&BTreeMap::new(), &[]);
    style.graphic.number_format = number_format.to_owned();
    style.numbers().0
}

fn shown(value: f64, number_format: &str) -> String {
    CellValue::Number(value).shown(&numbers(number_format))
}

#[test]
fn lazy_if_empty_comparisons_error_propagation_and_sparse_ranges() {
    let sheets = vec![(
        "Sheet1".to_owned(),
        vec![
            cell(1, 1, CellValue::Number(0.0)),
            cell(2, 1, CellValue::Number(42.0)),
            // C1 deliberately empty; large sparse SUM in D1:E1048576 must finish quickly
            cell(4, 1, CellValue::Number(17.0)),
            cell(5, 900_000, CellValue::Number(25.0)),
            fcell(1, 2, "=IF(A1=0,0,B1/A1)"),
            fcell(1, 3, "=C1=0"),
            fcell(1, 4, "=C1<>0"),
            fcell(1, 5, "=C1=\"\""),
            fcell(1, 6, "=NOT(1/0)"),
            fcell(1, 7, "=SUM(D1:E1048576)"),
            fcell(2, 2, "=IRR(F1:F3)"),
            fcell(2, 3, "=EXP(1000)"),
            fcell(2, 4, "=ROUND(1.5, 400)"),
            fcell(2, 5, "=PV(-2, 0.5, 100)"),
            fcell(2, 6, "=PMT(0, 0, 100)"),
            fcell(2, 7, "=1e308*10"),
        ],
    )];
    let evaluated = evaluate_workbook(&sheets, &BTreeMap::new());
    assert_eq!(evaluated[0][&(1, 2)], CellValue::Number(0.0));
    assert_eq!(evaluated[0][&(1, 3)], CellValue::Bool(true));
    assert_eq!(evaluated[0][&(1, 4)], CellValue::Bool(false));
    assert_eq!(evaluated[0][&(1, 5)], CellValue::Bool(true));
    assert_eq!(
        evaluated[0][&(1, 6)],
        CellValue::Error("#DIV/0!".to_owned())
    );
    assert_eq!(evaluated[0][&(1, 7)], CellValue::Number(42.0));
    for row in 2..=7 {
        assert_eq!(
            evaluated[0][&(2, row)],
            CellValue::Error("#NUM!".to_owned()),
            "row {row} must yield #NUM! instead of finite fallback or NaN/Inf"
        );
    }
}
