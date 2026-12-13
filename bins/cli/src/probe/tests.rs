use super::*;
use lattice_node::PeerStatus;

#[test]
fn status_rendering_is_exact() {
    let cases = [
        (None, "ok status none none\n"),
        (
            Some(PeerStatus {
                state: Some(PeerState::Connecting),
                path: None,
                rtt: None,
            }),
            "ok status connecting none\n",
        ),
        (
            Some(PeerStatus {
                state: Some(PeerState::Up),
                path: Some(PathKind::Direct),
                rtt: None,
            }),
            "ok status up direct\n",
        ),
        (
            Some(PeerStatus {
                state: Some(PeerState::Stalled),
                path: Some(PathKind::Relayed),
                rtt: None,
            }),
            "ok status stalled relayed\n",
        ),
        (
            Some(PeerStatus {
                state: Some(PeerState::Lost),
                path: None,
                rtt: None,
            }),
            "ok status lost none\n",
        ),
    ];
    for (status, want) in cases {
        assert_eq!(format_status(status), want, "case={want}");
    }
}

#[test]
fn stream_chunk_verification_is_deterministic_and_bounded() {
    verify_stream_chunk(&[0, 0, 1, 1], 0, 4, 2).expect("valid bytes");
    let error = verify_stream_chunk(&[0, 0, 0, 1], 0, 4, 2).expect_err("wrong byte");
    assert_eq!(error.code(), "cli.verify", "case=wrong_byte");
    let error = verify_stream_chunk(&[0], 4, 4, 2).expect_err("trailing");
    assert_eq!(error.code(), "cli.verify", "case=trailing");
}

#[test]
fn channel_probe_messages_are_zero_based_postcard_strings() {
    assert_eq!(probe_message(0), "probe/0", "case=zero_based");
    assert_eq!(probe_message(63), "probe/63", "case=max_index");
    let encoded = lattice_rpc::encode_postcard(&probe_message(0)).expect("encode");
    assert_eq!(
        lattice_rpc::decode_postcard::<String>(&encoded).expect("decode"),
        "probe/0",
        "case=postcard"
    );
}

#[test]
fn operation_error_mapping_is_exact() {
    let timeout = operation_error(NodeOpError::Deadline);
    assert_eq!(timeout.code(), "cli.timeout", "case=deadline");
    let rpc = operation_error(NodeOpError::Rpc(lattice_rpc::RpcError::FrameTruncated));
    assert_eq!(rpc.code(), "cli.protocol", "case=rpc");
    let connect = connect_error(NodeOpError::Rpc(lattice_rpc::RpcError::FrameTruncated));
    assert_eq!(connect.code(), "cli.connect", "case=connect");
}

#[test]
fn absent_pin_maps_to_cli_config() {
    let config = Config::new(lattice_pairing::Role::Deck, Vec::new(), None).expect("config");
    let peer = lattice_identity::NodeKey::from_seed([9; 32]).node_id();
    let error = require_pin(&config, peer).expect_err("pin absent");
    assert_eq!(error.code(), "cli.config", "case=absent_pin");
}

#[test]
fn probe_start_mapping_preserves_pairing_classes() {
    // DCLI-20: node startup config or identity failures pass through the
    // stable PAIR classes; probe startup uses the same mapping as node run.
    let parse = crate::error::node_start_error(lattice_node::NodeError::Pairing(
        lattice_pairing::PairingError::ConfigParse,
    ));
    assert_eq!(parse.code(), "config.parse", "case=config_parse");
    let identity = crate::error::node_start_error(lattice_node::NodeError::Pairing(
        lattice_pairing::PairingError::IdentityCorrupt,
    ));
    assert_eq!(identity.code(), "identity.corrupt", "case=identity_corrupt");
}
