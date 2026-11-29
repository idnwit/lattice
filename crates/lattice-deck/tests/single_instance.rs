//! specs/11-control-socket.md, rule 2 and Invariant 6: one deck per data dir.

#[test]
fn a_second_deck_on_one_data_dir_is_already_running() {
    let root = std::env::temp_dir().join(format!("lattice-deck-one-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    assert_eq!(lattice_deck::hold_deck_dir(Some(root.clone())), Ok(()));
    // A second holder: its own open of `deck/` cannot take the held `flock`.
    assert_eq!(
        lattice_deck::hold_deck_dir(Some(root.clone())),
        Err("deck.already_running")
    );
    std::fs::remove_dir_all(root).unwrap();
}
