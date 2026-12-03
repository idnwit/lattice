use lattice_deck_core::Scope;

use super::*;

/// A fresh data dir for `name`, and its path.
fn files(name: &str) -> (DeckFiles, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("deck-conn-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    (DeckFiles::at(dir.clone()).unwrap(), dir)
}

/// A home relay lookup that never answers.
fn hangs(_: HostPort) -> Pin<Box<dyn Future<Output = Option<SocketAddr>> + Send>> {
    Box::pin(std::future::pending())
}

/// A slow lookup of the home relay stalls nothing: the edit returns, and the next command
/// runs while the relay still resolves.
#[tokio::test]
async fn a_hanging_resolve_does_not_stall_the_owner() {
    let runtime = nsh_core::element::Runtime::default();
    let _entered = runtime.enter();
    let (files, dir) = files("hanging-resolve");
    let net = DeckNet::bind(files.clone()).await.unwrap();
    let mut conn = Conn::new(ConnShared::new(Some(&files)), files.clone());
    conn.resolve = hangs;
    conn.bound(Ok(Rc::new(net))).await;
    let wait = Duration::from_secs(2);
    let relay = ConnCmd::Relay(Scope::User, "udp://relay.example.com:7400".to_owned());
    let edit = tokio::time::timeout(wait, conn.on_cmd(Some(relay))).await;
    assert!(edit.is_ok(), "the relay edit waited on the lookup");
    let direct = ConnCmd::Direct(Scope::User, false);
    let next = tokio::time::timeout(wait, conn.on_cmd(Some(direct))).await;
    assert!(next.is_ok(), "the next command waited on the lookup");
    assert!(!files.settings().direct(), "the next command applied");
    drop(std::fs::remove_dir_all(dir));
}
