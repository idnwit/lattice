//! specs/core/00-system-model.md, rule 2 and Invariant 6: one deck per data dir.

#[test]
fn a_second_deck_on_one_data_dir_is_already_running() {
    let root = std::env::temp_dir().join(format!("lattice-deck-one-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    // `main` keeps the returned lock for its whole life.
    let held = lattice_deck::hold_deck_dir(Some(root.clone())).unwrap();
    // A second holder: its own open of `deck/` cannot take the held `flock`.
    assert_eq!(
        lattice_deck::hold_deck_dir(Some(root.clone())).err(),
        Some("deck.already_running")
    );
    drop(held);
    assert!(
        lattice_deck::hold_deck_dir(Some(root.clone())).is_ok(),
        "free once the holder drops it"
    );
    std::fs::remove_dir_all(root).unwrap();
}
