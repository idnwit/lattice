use lattice_view_tree::{Line, Run, Tone};

use super::*;
use crate::describe::terminal::{describe_lines, tone_color};

const PLAIN: u8 = 0;
const BOLD: u8 = 0b0001;
const DIM: u8 = 0b0010;
const ITALIC: u8 = 0b0100;
const UNDERLINE: u8 = 0b1000;

/// Column, width, and text of a batch.
type Place = (u32, u32, &'static str);

fn run(text: &str, tone: Tone, attrs: u8) -> Run {
    Run {
        text: text.to_owned(),
        tone,
        bg: None,
        attrs,
    }
}

fn plan(lines: Vec<Vec<Run>>) -> Vec<TextBatch> {
    let lines: Vec<_> = lines.into_iter().map(|runs| Line { runs }).collect();
    text_batches(&describe_lines(&lines).cells)
}

/// The place and text of every batch of `lines`.
fn places(lines: Vec<Vec<Run>>) -> Vec<(u32, u32, u32, String)> {
    plan(lines)
        .into_iter()
        .map(|batch| (batch.row, batch.col, batch.width, batch.text))
        .collect()
}

#[test]
fn vt95_every_batch_starts_at_the_column_of_its_first_cell() {
    let cases: [(&str, &str, u8, &[Place]); 10] = [
        ("ascii", "ab->", PLAIN, &[(0, 4, "ab->")]),
        (
            "wide",
            "a界b漢字cd",
            PLAIN,
            &[
                (0, 1, "a"),
                (1, 2, "界"),
                (3, 1, "b"),
                (4, 2, "漢"),
                (6, 2, "字"),
                (8, 2, "cd"),
            ],
        ),
        (
            "combining",
            "ae\u{301}b",
            PLAIN,
            &[(0, 1, "a"), (1, 1, "e\u{301}"), (2, 1, "b")],
        ),
        (
            "emoji",
            "a👩‍💻b❤️c",
            PLAIN,
            &[
                (0, 1, "a"),
                (1, 2, "👩‍💻"),
                (3, 1, "b"),
                (4, 1, "❤️"),
                (5, 1, "c"),
            ],
        ),
        (
            "one column, not ASCII",
            "aéЖ→b",
            PLAIN,
            &[
                (0, 1, "a"),
                (1, 1, "é"),
                (2, 1, "Ж"),
                (3, 1, "→"),
                (4, 1, "b"),
            ],
        ),
        ("blanks", "  a  b  ", PLAIN, &[(2, 4, "a  b")]),
        ("only blanks", "    ", PLAIN, &[]),
        ("shapes", "a──b█", PLAIN, &[(0, 4, "a  b")]),
        ("underlined blanks", " a  ", UNDERLINE, &[(0, 4, " a  ")]),
        ("underlined shapes", "a─█b", UNDERLINE, &[(0, 4, "a  b")]),
    ];
    for (name, text, attrs, want) in cases {
        let want: Vec<_> = want
            .iter()
            .map(|(col, width, text)| (0, *col, *width, (*text).to_owned()))
            .collect();
        let got = places(vec![vec![run(text, Tone::Term, attrs)]]);
        assert_eq!(got, want, "case={name}");
    }
}

#[test]
fn a_style_change_or_a_new_row_ends_a_batch() {
    let got = plan(vec![
        vec![
            run("ab", Tone::Term, PLAIN),
            run("cd", Tone::Ansi(1), PLAIN),
            run("e", Tone::Ansi(1), BOLD),
            run("f", Tone::Ansi(1), ITALIC),
            run("g", Tone::Ansi(1), DIM),
            run("h", Tone::Ansi(1), UNDERLINE),
        ],
        vec![run("i", Tone::Ansi(1), UNDERLINE)],
    ]);
    let red = tone_color(Tone::Ansi(1));
    let style = |color, attrs: u8| TextStyle {
        color,
        bold: attrs == BOLD,
        italic: attrs == ITALIC,
        underline: attrs == UNDERLINE,
    };
    let dim = Rgba {
        a: red.a * TERMINAL_DIM_ALPHA,
        ..red
    };
    let want = [
        (0, 0, "ab", style(tone_color(Tone::Term), PLAIN)),
        (0, 2, "cd", style(red, PLAIN)),
        (0, 4, "e", style(red, BOLD)),
        (0, 5, "f", style(red, ITALIC)),
        (0, 6, "g", style(dim, DIM)),
        (0, 7, "h", style(red, UNDERLINE)),
        (1, 0, "i", style(red, UNDERLINE)),
    ]
    .map(|(row, col, text, style)| TextBatch {
        row,
        col,
        width: u32::try_from(text.len()).expect("short text"),
        text: text.to_owned(),
        style,
    });
    assert_eq!(got, want);
}

#[test]
fn an_underlined_batch_never_covers_cells_without_underline() {
    let got = places(vec![vec![
        run("a", Tone::Term, UNDERLINE),
        run("  ", Tone::Term, PLAIN),
        run("b", Tone::Term, UNDERLINE),
    ]]);
    let want = [(0, 0, 1, "a".to_owned()), (0, 3, 1, "b".to_owned())];
    assert_eq!(got, want);
}
