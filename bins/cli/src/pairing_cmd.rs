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
        Err(error) if error.kind() == ErrorKind::NotFound => create_config(&data_dir, role, chains),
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
) -> Result<Output, CliError> {
    let config = Config::new(role, chains, None).map_err(|error| CliError::pairing(&error))?;
    save_config(data_dir, &config).map_err(|error| CliError::pairing(&error))?;
    Ok(Output::none())
}

pub(crate) fn pair(data_dir: Option<PathBuf>) -> Result<Output, CliError> {
    let data_dir = resolve_data_dir(data_dir)?;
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
        let error = init(Some(dir.path().to_path_buf()), Role::Worker, Vec::new())
            .expect_err("worker requires a chain");
        assert_eq!(error.code(), "config.parse", "case=code");
        assert!(!dir.path().join(CONFIG_FILE).exists(), "case=no_config");
    }

    #[test]
    fn init_deck_creates_minimal_config_and_second_init_preserves_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        init(Some(dir.path().to_path_buf()), Role::Deck, Vec::new()).expect("init deck");
        let before = fs::read_to_string(dir.path().join(CONFIG_FILE)).expect("config");
        init(Some(dir.path().to_path_buf()), Role::Deck, Vec::new()).expect("idempotent");
        let after = fs::read_to_string(dir.path().join(CONFIG_FILE)).expect("config after");
        assert_eq!(after, before, "case=unchanged");
    }

    #[test]
    fn pair_creates_identity_and_emits_canonical_shape() {
        let dir = tempfile::tempdir().expect("tempdir");
        let chain = Chain::parse("/ip4/127.0.0.1/udp/9001").expect("chain");
        init(Some(dir.path().to_path_buf()), Role::Worker, vec![chain]).expect("init");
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
        init(Some(dir.path().to_path_buf()), Role::Worker, vec![chain]).expect("init");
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
}
