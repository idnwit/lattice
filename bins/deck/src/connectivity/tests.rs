use lattice_deck_core::Scope;

use super::*;

/// A fresh data dir for `name`, and its path.
fn files(name: &str) -> (DeckFiles, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("deck-conn-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    (DeckFiles::at(dir.clone()).unwrap(), dir)
}

/// A `direct` edit reaches the file and the transport; the next command runs after it.
#[tokio::test]
async fn a_direct_edit_is_stored_and_applied() {
    let runtime = nsh_core::element::Runtime::default();
    let _entered = runtime.enter();
    let (files, dir) = files("direct-edit");
    let net = DeckNet::bind(files.clone()).await.unwrap();
    let mut conn = Conn::new(ConnShared::new(Some(&files)), files.clone());
    conn.bound(Ok(Rc::new(net))).await;
    let wait = std::time::Duration::from_secs(2);
    let edit = ConnCmd::Direct(Scope::User, false);
    let done = tokio::time::timeout(wait, conn.on_cmd(Some(edit))).await;
    assert!(done.is_ok(), "the edit waited");
    assert!(!files.settings().direct(), "stored");
    assert!(!conn.shared.settings.get_untracked().direct(), "published");
    drop(std::fs::remove_dir_all(dir));
}
