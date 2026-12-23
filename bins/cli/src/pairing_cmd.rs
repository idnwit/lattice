use crate::error::CliError;
use crate::output::Output;
use crate::resolve_data_dir;
use lattice_link_contract::Chain;
use lattice_pairing::{
    CONFIG_FILE, Config, PairingError, Role, load_config, load_or_create_identity, parse_payload,
    render_config_payload, save_config, upsert_and_save_config,
};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

pub(crate) fn init(
    data_dir: Option<PathBuf>,
    role: Role,
    chains: Vec<Chain>,
    name: Option<String>,
) -> Result<Output, CliError> {
    if role == Role::Worker && chains.is_empty() {
        return Err(CliError::pairing(&PairingError::ConfigParse));
    }
    let data_dir = resolve_data_dir(data_dir)?;
    let path = data_dir.join(CONFIG_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => {
            Config::parse(&text).map_err(|error| CliError::pairing(&error))?;
            Ok(Output::none())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            create_config(&data_dir, role, chains, name)
        }
        Err(error) => Err(CliError::pairing(&PairingError::ConfigIo {
            path,
            source: error,
        })),
    }
}

fn create_config(
    data_dir: &std::path::Path,
    role: Role,
    chains: Vec<Chain>,
    name: Option<String>,
) -> Result<Output, CliError> {
    let config = Config::new(role, chains, name).map_err(|error| CliError::pairing(&error))?;
    save_config(data_dir, &config).map_err(|error| CliError::pairing(&error))?;
    Ok(Output::none())
}

/// `pair --no-invite`: the payload without a secret (PAIR-29).
pub(crate) fn pair(data_dir: Option<PathBuf>) -> Result<Output, CliError> {
    let data_dir = pair_data_dir(data_dir)?;
    let (config, key) = load_config_and_identity(&data_dir)?;
    Ok(Output::with_stdout(render_config_payload(&config, &key)))
}

pub(crate) fn pair_add(data_dir: Option<PathBuf>, json: &str) -> Result<Output, CliError> {
    let data_dir = resolve_data_dir(data_dir)?;
    let (mut config, key) = load_config_and_identity(&data_dir)?;
    let pin = parse_payload(json, key.node_id(), config.role())
        .map_err(|error| CliError::pairing(&error))?;
    upsert_and_save_config(&data_dir, &mut config, pin)
        .map_err(|error| CliError::pairing(&error))?;
    Ok(Output::with_stderr(
        "warning: restart required for pairing changes to take effect\n",
    ))
}

/// The data dir of `lattice pair` (PAIR-78): an explicit one, else the
/// default one of PAIR-15, or `lattice-worker` beside it when only that one
/// holds a worker.
pub(crate) fn pair_data_dir(explicit: Option<PathBuf>) -> Result<PathBuf, CliError> {
    let environment = std::env::var_os("LATTICE_DATA_DIR").is_some_and(|path| !path.is_empty());
    let given = explicit.is_some() || environment;
    let data_dir = resolve_data_dir(explicit)?;
    if given {
        return Ok(data_dir);
    }
    Ok(worker_beside(data_dir))
}

fn worker_beside(default: PathBuf) -> PathBuf {
    let holds_worker =
        |dir: &std::path::Path| load_config(dir).is_ok_and(|config| config.role() == Role::Worker);
    let beside = default.with_file_name("lattice-worker");
    if !holds_worker(&default) && holds_worker(&beside) {
        beside
    } else {
        default
    }
}

/// Sets or removes `[relay] addr` of an existing config (PAIR-57, PAIR-58).
pub(crate) fn set_relay(data_dir: Option<PathBuf>, addr: Option<&str>) -> Result<Output, CliError> {
    let data_dir = resolve_data_dir(data_dir)?;
    let mut config = load_config(&data_dir).map_err(|error| CliError::pairing(&error))?;
    config
        .set_relay(addr)
        .and_then(|()| save_config(&data_dir, &config))
        .map_err(|error| CliError::pairing(&error))?;
    Ok(Output::with_stderr(
        "warning: restart required for relay changes to take effect\n",
    ))
}

fn load_config_and_identity(
    data_dir: &std::path::Path,
) -> Result<(Config, lattice_identity::NodeKey), CliError> {
    let config = load_config(data_dir).map_err(|error| CliError::pairing(&error))?;
    let key = load_or_create_identity(data_dir).map_err(|error| CliError::pairing(&error))?;
    Ok((config, key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_pairing::IDENTITY_KEY_FILE;

    #[test]
    fn init_worker_without_chain_fails_before_writing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let error = init(
            Some(dir.path().to_path_buf()),
            Role::Worker,
            Vec::new(),
            None,
        )
        .expect_err("worker requires a chain");
        assert_eq!(error.code(), "config.parse", "case=code");
        assert!(!dir.path().join(CONFIG_FILE).exists(), "case=no_config");
    }

    #[test]
    fn the_worker_dir_beside_the_default_wins_only_when_it_alone_holds_a_worker() {
        let root = tempfile::tempdir().expect("tempdir");
        let (default, beside) = (
            root.path().join("lattice"),
            root.path().join("lattice-worker"),
        );
        let chain = Chain::parse("/ip4/127.0.0.1/udp/9001").expect("chain");
        assert_eq!(worker_beside(default.clone()), default, "case=neither");
        init(Some(beside.clone()), Role::Worker, vec![chain], None).expect("worker");
        assert_eq!(worker_beside(default.clone()), beside, "case=only_beside");
        init(Some(default.clone()), Role::Deck, Vec::new(), None).expect("deck");
        assert_eq!(worker_beside(default.clone()), beside, "case=deck_default");
        fs::remove_file(default.join(CONFIG_FILE)).expect("remove");
        init(Some(default.clone()), Role::Worker, vec![chain], None).expect("worker");
        assert_eq!(worker_beside(default.clone()), default, "case=both");
    }

    #[test]
    fn init_deck_creates_minimal_config_and_second_init_preserves_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        init(Some(dir.path().to_path_buf()), Role::Deck, Vec::new(), None).expect("init deck");
        let before = fs::read_to_string(dir.path().join(CONFIG_FILE)).expect("config");
        init(Some(dir.path().to_path_buf()), Role::Deck, Vec::new(), None).expect("idempotent");
        let after = fs::read_to_string(dir.path().join(CONFIG_FILE)).expect("config after");
        assert_eq!(after, before, "case=unchanged");
    }

    #[test]
    fn pair_creates_identity_and_emits_canonical_shape() {
        let dir = tempfile::tempdir().expect("tempdir");
        let chain = Chain::parse("/ip4/127.0.0.1/udp/9001").expect("chain");
        init(
            Some(dir.path().to_path_buf()),
            Role::Worker,
            vec![chain],
            None,
        )
        .expect("init");
        let output = pair(Some(dir.path().to_path_buf())).expect("pair");
        assert!(dir.path().join(IDENTITY_KEY_FILE).exists(), "case=identity");
        let text = output.stdout();
        assert!(text.ends_with('\n'), "case=newline");
        assert!(
            text.starts_with("{\"version\":1,\"peer_id\":\""),
            "case=order"
        );
        assert!(text.contains("\"addresses\":[\""), "case=worker_addresses");
    }

    #[test]
    fn pair_add_rejects_self_and_null_name_with_stable_classes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let chain = Chain::parse("/ip4/127.0.0.1/udp/9001").expect("chain");
        init(
            Some(dir.path().to_path_buf()),
            Role::Worker,
            vec![chain],
            None,
        )
        .expect("init");
        let own = pair(Some(dir.path().to_path_buf())).expect("pair");
        let error = pair_add(Some(dir.path().to_path_buf()), own.stdout())
            .expect_err("self pairing rejected");
        assert_eq!(error.code(), "pair.self", "case=self");
        let null_name = own
            .stdout()
            .replace("\"peer_id\":", "\"name\":null,\"peer_id\":");
        let error =
            pair_add(Some(dir.path().to_path_buf()), &null_name).expect_err("null name rejected");
        assert_eq!(error.code(), "pair.json", "case=null_name");
    }

    #[test]
    fn set_relay_writes_removes_and_leaves_the_file_on_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data_dir = || Some(dir.path().to_path_buf());
        let error = set_relay(data_dir(), None).expect_err("PAIR-57: needs a config");
        assert_eq!(error.code(), "config.io", "case=missing_config");
        init(data_dir(), Role::Deck, Vec::new(), None).expect("init");
        set_relay(data_dir(), Some("udp://192.0.2.7:7000")).expect("set");
        let read = || fs::read_to_string(dir.path().join(CONFIG_FILE)).expect("config");
        let written = read();
        assert!(written.contains("udp://192.0.2.7:7000"), "case=written");
        let error = set_relay(data_dir(), Some("192.0.2.7")).expect_err("PAIR-38");
        assert_eq!(error.code(), "config.parse", "case=malformed");
        assert_eq!(read(), written, "case=unchanged");
        set_relay(data_dir(), None).expect("remove");
        assert!(!read().contains("[relay]"), "case=removed");
    }

    #[test]
    fn init_name_reaches_the_pairing_payload_and_a_bad_one_writes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data_dir = || Some(dir.path().to_path_buf());
        let bad = Some(" padded".to_owned());
        let error = init(data_dir(), Role::Deck, Vec::new(), bad).expect_err("PAIR-10");
        assert_eq!(error.code(), "config.parse", "case=bad_name");
        assert!(!dir.path().join(CONFIG_FILE).exists(), "case=no_config");
        let name = Some("build server".to_owned());
        init(data_dir(), Role::Deck, Vec::new(), name).expect("init");
        let output = pair(data_dir()).expect("pair");
        assert!(output.stdout().contains("\"name\":\"build server\""));
    }
}
