use super::Stale;

/// Feeds `updates` and returns what the target saw of each.
fn seen(old: &str, updates: &[&str]) -> (Option<Stale>, Vec<String>) {
    let mut stale = Some(Stale::new(old));
    let shown = updates
        .iter()
        .map(|update| match stale.take() {
            Some(held) => {
                let (kept, shown) = held.update(update);
                stale = kept;
                shown
            }
            None => (*update).to_owned(),
        })
        .collect();
    (stale, shown)
}

#[test]
fn what_is_typed_after_the_old_text_belongs_to_the_target() {
    let (stale, shown) = seen("tie", &["tie", "tiev", "tievi", "tiev", "tie"]);
    assert_eq!(shown, ["", "v", "vi", "v", ""]);
    let stale = stale.expect("still held");
    assert_eq!(stale.clone().commit("tievi"), "vi");
    assert_eq!(stale.commit("tie"), "");
}

#[test]
fn a_rewrite_or_backspace_of_the_old_text_is_shown_whole() {
    for rewritten in ["ti\u{ea}", "ti"] {
        let (stale, shown) = seen("tie", &[rewritten]);
        assert_eq!(shown, [rewritten]);
        assert_eq!(stale, None, "case={rewritten}");
        assert_eq!(Stale::new("tie").commit(rewritten), rewritten);
    }
}

#[test]
fn a_mark_added_to_the_old_text_keeps_everything_typed() {
    let cases = [
        (
            "duon",
            ["duong", "d\u{1b0}\u{1a1}ng"],
            ["g", "d\u{1b0}\u{1a1}ng"],
        ),
        ("tie", ["tiev", "t\u{ed}ev"], ["v", "t\u{ed}ev"]),
    ];
    for (old, updates, want) in cases {
        let (stale, shown) = seen(old, &updates);
        assert_eq!(shown, want, "case={old}");
        assert_eq!(stale, None, "case={old}");
    }
}

#[test]
fn one_scalar_or_an_unrelated_text_starts_a_new_composition() {
    for first in ["t", "v", "vi"] {
        let (stale, shown) = seen("tie", &[first, "vie"]);
        assert_eq!(shown, [first, "vie"], "case={first}");
        assert_eq!(stale, None, "case={first}");
    }
}

#[test]
fn an_empty_update_ends_what_was_held() {
    let (stale, shown) = seen("tie", &["", "tie"]);
    assert_eq!(shown, ["", "tie"]);
    assert_eq!(stale, None);
}

#[test]
fn an_unrelated_or_converted_commit_is_delivered() {
    assert_eq!(Stale::new("tie").commit("a"), "a");
    let (stale, _) = seen("ni", &["nihao"]);
    // The user chose it after typing on, so none of it is withheld.
    assert_eq!(
        stale.expect("held").commit("\u{4f60}\u{597d}"),
        "\u{4f60}\u{597d}"
    );
}
