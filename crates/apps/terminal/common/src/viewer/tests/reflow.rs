//! TV-47 to TV-52: a wrapped line copies as one line only while it is one.

use super::lab::Lab;

/// The text copied from a drag over the shown rows `first..=last`.
pub(super) fn copied(lab: &mut Lab, first: u32, last: u32) -> Option<String> {
    lab.drag((0, first), (255, last));
    lab.copy();
    lab.answer();
    lab.writes.pop()
}

fn resize(lab: &mut Lab, cols: u32, rows: u32) {
    let request = crate::TermResizeRequest::new(cols, rows).encode();
    lab.runner.intent("resize", &request).expect("resize");
    lab.load();
}

#[test]
fn tv_47_tv_48_a_wrapped_line_survives_a_width_change() {
    for (case, cols, want) in [
        ("wider", 20, "abcdefghijKLM"),
        ("narrower", 6, "abcdef\nKLM"),
    ] {
        let mut lab = Lab::new(10, 3);
        lab.out("abcdefghijKLM");
        resize(&mut lab, cols, 3);
        assert_eq!(copied(&mut lab, 0, 1).as_deref(), Some(want), "case={case}");
    }
}

#[test]
fn tv_48_blanks_cut_by_a_resize_keep_the_line_whole() {
    let mut lab = Lab::new(10, 3);
    lab.out("abcde     KLM");
    resize(&mut lab, 6, 3);
    let want = Some("abcde     KLM");
    assert_eq!(copied(&mut lab, 0, 1).as_deref(), want);
}

#[test]
fn tv_49_tv_50_a_rewritten_continuation_ends_the_line() {
    let cases = [
        ("erase-line", "\x1b[2;1H\x1b[2Kfoo"),
        ("erase-below", "\x1b[2;1H\x1b[Jfoo"),
        ("print-then-erase", "\x1b[1;1H\x1b[2;1Hfoo\x1b[K"),
        ("erase-chars", "\x1b[2;1H\x1b[9Xfoo"),
        ("print", "\x1b[1;1H\x1b[2;1Hfoo"),
        ("print-after-vpa", "\x1b[1d\x1b[2d\rfoo"),
        ("relative-erase-line", "\r\x1b[2Kfoo"),
        ("insert-line", "\x1b[2;1H\x1b[Lfoo"),
        ("delete-line", "\x1b[2;1H\x1b[Mfoo"),
    ];
    for (case, rewrite) in cases {
        let mut lab = Lab::new(10, 4);
        lab.out("abcdefghijKLM");
        lab.out(rewrite);
        let got = copied(&mut lab, 0, 1);
        let want = got
            .as_deref()
            .is_some_and(|text| text.starts_with("abcdefghij\nfoo"));
        assert!(want, "case={case} got={got:?}");
    }
}

#[test]
fn tv_49_the_row_above_may_already_be_in_scrollback() {
    let cases = [
        ("erase-line", "\x1b[1;1H\x1b[2Kfoo"),
        ("erase-screen", "\x1b[2J\x1b[1;1Hfoo"),
        ("print", "\x1b[1;1Hfoo"),
        ("reverse-index", "\x1b[1;1H\x1bMfoo"),
        ("insert-line", "\x1b[1;1H\x1b[Lfoo"),
        ("delete-line", "\x1b[1;1H\x1b[Mfoo"),
    ];
    for (case, rewrite) in cases {
        let mut lab = Lab::new(10, 2);
        lab.out("abcdefghijKLM\r\nx");
        lab.out(rewrite);
        lab.key(lattice_input_events::KeyName::Home, super::lab::SHIFT);
        lab.answer();
        let got = copied(&mut lab, 0, 1);
        let want = got
            .as_deref()
            .is_some_and(|text| text.starts_with("abcdefghij\n"));
        assert!(want, "case={case} got={got:?}");
    }
}

/// The output of bash 5.2 and zsh 5.9 at 20 columns: type a long line, jump
/// home, insert, jump to the end, move back, and edit in the middle.
#[test]
fn tv_51_a_shell_redrawing_a_wrapped_prompt_line_keeps_it_one_line() {
    let back = "\x08".repeat(12);
    let bash = [
        "$ echo abcdefghijklm \rnopqrstuvwxyz0123",
        "\x1b[A\r$ ",
        "#echo abcdefghijklm\x1b[1@n\x1b[A#",
        "\r\n\rmnopqrstuvwxyz0123",
        &back,
        "\x1b[1@XYstuvwxyz0123 \x1b[AnopqrXY",
        "\r\n\r\x1b[?2004l\r",
    ];
    let zsh = [
        "$ e\x08echo abcdefghijklm \r\x1b[Kn\rnopqrstuvwxyz0123",
        "\x1b[A\x1b[15D",
        "#echo abcdefghijklmnopqrstuvwxyz0123\x1b[A\x1b[15D",
        "\x1b[1B\x1b[15C",
        &back,
        "Xstuvwxyz0123\x1b[12DYstuvwxyz0123 \r\x1b[K\x1b[A\x1b[8C",
        "\x1b[1B\r\x1b[K\x1b[A\x1b[8C\x1b[?2004l\x1b[1B\r\r\n",
    ];
    for (case, steps) in [("bash", bash), ("zsh", zsh)] {
        let mut lab = Lab::new(20, 8);
        for step in steps {
            lab.out(step);
        }
        let got = copied(&mut lab, 0, 1);
        let want = Some("$ #echo abcdefghijklmnopqrXYstuvwxyz0123");
        assert_eq!(got.as_deref(), want, "case={case}");
    }
}

/// Recorded from `vim -u NONE -n` on a 46-character line at 20 columns: it
/// wraps by printing, then addresses the row it is already on and repaints.
#[test]
fn tv_50_vim_repainting_a_wrapped_line_keeps_it_one_line() {
    let line = "abcdefghij0123456789KLMNOPQRSTuvwxyz9876543210";
    let draw = "\x1b[?25l\x1b[1;1Habcdefghij01234567899\x1b[2;1HKLMNOPQRSTuvwxyz98766\x1b[3;1H543210\r\nsecond";
    let ctrl_l = format!("\x1b[m\x1b[H\x1b[2J{draw}\x1b[1;1H");
    let inserted = "\x1b[1;1H\x1b[?25lZabcdefghij0123456788\x1b[2;1H9KLMNOPQRSTuvwxyz9877\x1b[3;1H6543210\x1b[1;2H";
    for (case, redraw, want) in [
        ("draw", "", line.to_owned()),
        ("ctrl-l", ctrl_l.as_str(), line.to_owned()),
        ("insert", inserted, format!("Z{line}")),
    ] {
        let mut lab = Lab::new(20, 8);
        lab.out("\x1b[?1049h\x1b[8;1H\x1b[1;1H\x1b[3L");
        lab.out(draw);
        lab.out(redraw);
        assert_eq!(copied(&mut lab, 0, 2), Some(want), "case={case}");
    }
}
