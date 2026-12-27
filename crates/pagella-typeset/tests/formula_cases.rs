//! 100 generated formula structural cases for the typeset formula pipeline.

use pagella_typeset::math::{MathNode, layout_math, measure_math, parse_latex};

fn fraction_source(value: usize) -> String {
    r"\frac{a_{1}}{b^{1}}".replace('1', &value.to_string())
}

fn radical_source(value: usize) -> String {
    format!("\\sqrt[{}]{{x_{}}}", value, value)
}

fn nary_source(value: usize) -> String {
    r"\sum_{i=1}^{n} a_i".replace('1', &value.to_string())
}

fn matrix_source(value: usize) -> String {
    format!(
        r"\begin{{matrix}} {value} & {} \\ {} & {} \end{{matrix}}",
        value + 1,
        value + 2,
        value + 3
    )
}

#[test]
fn hundred_formula_samples_have_expected_trees_metrics_and_primitives() {
    let mut fractions = 0usize;
    let mut radicals = 0usize;
    let mut naries = 0usize;
    let mut matrices = 0usize;
    for index in 0..100usize {
        let value = index % 25 + 1;
        let (source, kind) = match index / 25 {
            0 => (fraction_source(value), 0),
            1 => (radical_source(value), 1),
            2 => (nary_source(value), 2),
            _ => (matrix_source(value), 3),
        };
        let tree = parse_latex(&source).unwrap_or_else(|error| {
            panic!("case {index} failed to parse `{source}`: {error}");
        });
        let metrics = measure_math(&tree, 12.0);
        assert!(metrics.width > 0.0, "case {index} width");
        assert!(metrics.height > 0.0, "case {index} height");
        assert!(metrics.depth > 0.0, "case {index} depth");
        let layout = layout_math(&tree, 72.0, 100.0, 12.0);
        assert!(!layout.ops.is_empty(), "case {index} ops");
        match kind {
            0 => {
                let MathNode::Fraction {
                    numerator,
                    denominator,
                } = tree
                else {
                    panic!("case {index} expected fraction, got {tree:?}");
                };
                assert!(matches!(*numerator, MathNode::Script { .. }));
                assert!(matches!(*denominator, MathNode::Script { .. }));
                fractions += 1;
            }
            1 => {
                let MathNode::Radical {
                    degree: Some(degree),
                    radicand,
                } = tree
                else {
                    panic!("case {index} expected radical, got {tree:?}");
                };
                assert_eq!(*degree, MathNode::Text(value.to_string()));
                assert!(matches!(*radicand, MathNode::Script { .. }));
                radicals += 1;
            }
            2 => {
                let MathNode::Nary {
                    operator,
                    lower: Some(_),
                    upper: Some(_),
                    body,
                } = tree
                else {
                    panic!("case {index} expected nary, got {tree:?}");
                };
                assert_eq!(operator, "∑");
                assert!(matches!(*body, MathNode::Script { .. }));
                naries += 1;
            }
            _ => {
                assert_eq!(
                    tree,
                    MathNode::Matrix {
                        rows: 2,
                        columns: 2,
                        cells: vec![
                            MathNode::Text(value.to_string()),
                            MathNode::Text((value + 1).to_string()),
                            MathNode::Text((value + 2).to_string()),
                            MathNode::Text((value + 3).to_string()),
                        ],
                    }
                );
                matrices += 1;
            }
        }
    }
    assert_eq!(fractions, 25);
    assert_eq!(radicals, 25);
    assert_eq!(naries, 25);
    assert_eq!(matrices, 25);
}

#[test]
fn aligned_and_cases_environments_parse_and_layout() {
    for source in [
        r"\begin{aligned} a &= b + c \\ d &= e \end{aligned}",
        r"\begin{cases} x & x > 0 \\ -x & x \le 0 \end{cases}",
        r"\begin{align} a & = b \\ c & = d \end{align}",
    ] {
        let tree = parse_latex(source).unwrap_or_else(|e| panic!("{source}: {e}"));
        let metrics = measure_math(&tree, 12.0);
        assert!(metrics.width > 0.0 && metrics.height > 0.0, "{source}");
        let layout = layout_math(&tree, 72.0, 100.0, 12.0);
        assert!(!layout.ops.is_empty(), "{source}");
    }
    // `cases` wraps the matrix in a left-brace delimiter.
    let tree = parse_latex(r"\begin{cases} x & 1 \\ y & 2 \end{cases}").expect("cases");
    let debug = format!("{tree:?}");
    assert!(debug.contains("Delimiter"), "{debug}");
    assert!(debug.contains("Matrix"), "{debug}");
}
