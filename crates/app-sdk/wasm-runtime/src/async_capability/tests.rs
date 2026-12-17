use super::*;

fn resource(
    capability: &str,
    level: ResourceLevel,
    target: &str,
    access: AccessMode,
) -> CapabilityResource {
    CapabilityResource::try_new(capability, level, target.to_owned(), access)
        .expect("valid resource")
}

#[test]
fn fs_policy_matches_prefixes_levels_and_access_fail_closed() {
    let resources = vec![
        resource("fs", ResourceLevel::Project, "src", AccessMode::Read),
        resource("fs", ResourceLevel::Project, "out", AccessMode::Write),
        resource("fs", ResourceLevel::Global, "/data", AccessMode::Read),
    ];
    let auth = authorize_fs(&resources, true, "src/a.rs", AccessMode::Read).expect("read");
    assert_eq!(auth.level(), ResourceLevel::Project);
    assert_eq!(auth.target(), "src");
    assert_eq!(auth.relative().as_str(), "a.rs");
    assert_eq!(auth.access(), AccessMode::Read);
    assert_eq!(ResourceLevel::Project.as_str(), "project");
    assert_eq!(ResourceLevel::Global.as_str(), "global");
    let error = authorize_fs(&resources, true, "src2/a", AccessMode::Read);
    assert_eq!(error, Err(FsAuthError::Denied));
    let error = authorize_fs(&resources, true, "src/a", AccessMode::Write);
    assert_eq!(error, Err(FsAuthError::Denied));
    assert!(authorize_fs(&resources, true, "out/x", AccessMode::Write).is_ok());
    let root_policy = vec![resource(
        "fs",
        ResourceLevel::Project,
        "",
        AccessMode::ReadWrite,
    )];
    assert!(authorize_fs(&root_policy, true, "src2/a", AccessMode::Write).is_ok());
    let error = authorize_fs(&resources, false, "src/a", AccessMode::Read);
    assert_eq!(error, Err(FsAuthError::NoProject));
    let auth = authorize_fs(&resources, false, "/data/x", AccessMode::Read).expect("global");
    assert_eq!(auth.level(), ResourceLevel::Global);
    assert_eq!(auth.relative().as_str(), "x");
    let error = authorize_fs(&resources, true, "/data2/x", AccessMode::Read);
    assert_eq!(error, Err(FsAuthError::Denied));
    let error = authorize_fs(&resources, true, "../x", AccessMode::Read);
    assert_eq!(error, Err(FsAuthError::InvalidPath));
    let error = authorize_fs(&resources, true, "src//a", AccessMode::Read);
    assert_eq!(error, Err(FsAuthError::InvalidPath));
}

#[test]
fn canonical_host_target_and_access_helpers_are_exact() {
    assert_eq!(
        canonicalize_net_host("Example.COM").expect("host"),
        "example.com"
    );
    assert_eq!(
        canonicalize_net_host("[::1]").expect("bracketed ipv6"),
        "::1"
    );
    assert_eq!(
        canonicalize_net_host("[2001:DB8::1]").expect("ipv6"),
        "2001:db8::1"
    );
    assert!(canonicalize_net_host("[::1").is_err());
    assert!(canonicalize_net_host("[not-ip]").is_err());
    for (level, target, expected) in [
        (ResourceLevel::Project, "//", Err(())),
        (ResourceLevel::Project, "///", Err(())),
        (ResourceLevel::Project, "/src/", Ok("src")),
        (ResourceLevel::Global, "/a//", Err(())),
        (ResourceLevel::Global, "/a/", Ok("/a")),
    ] {
        let got = canonicalize_fs_target(level, target).map_err(|_| ());
        assert_eq!(got.as_deref(), expected.as_deref(), "case={target:?}");
    }
    assert_eq!(format_net_target("::1", 80), "[::1]:80");
    let ipv6 = parse_net_target("[::1]:80").expect("ipv6 target");
    assert!(ipv6.is_ip_literal());
    assert_eq!(ipv6.host(), "::1");
    assert_eq!(ipv6.port(), 80);
    assert_eq!(ipv6.canonical(), "[::1]:80");
    for target in ["[example.com]:80", "[127.0.0.1]:80", "[not-ip]:80"] {
        assert_eq!(
            parse_net_target(target),
            Err(WasmRuntimeError::InvalidCapabilityResource),
            "case={target}"
        );
    }
    let name = NetTarget::try_new("example.com", 443).expect("name target");
    assert!(!name.is_ip_literal());
    assert_eq!(name.canonical(), "example.com:443");
    assert_eq!(validate_fs_target(ResourceLevel::Global, "/data"), Ok(()));
    assert!(validate_fs_target(ResourceLevel::Global, "/").is_err());
    for (mode, token) in [
        (AccessMode::Read, "read"),
        (AccessMode::Write, "write"),
        (AccessMode::ReadWrite, "read-write"),
    ] {
        assert_eq!(mode.as_str(), token, "case={token}");
        assert_eq!(AccessMode::parse(token), Some(mode), "case={token}");
    }
    assert!(AccessMode::ReadWrite.permits(AccessMode::Read));
    assert!(AccessMode::ReadWrite.permits(AccessMode::Write));
    assert!(!AccessMode::Read.permits(AccessMode::Write));
    assert!(AccessMode::Write.permits(AccessMode::Write));
}

#[test]
fn net_policy_matches_canonical_host_port_and_access() {
    let resources = vec![
        resource(
            "net",
            ResourceLevel::Project,
            "example.com:443",
            AccessMode::Read,
        ),
        resource(
            "net",
            ResourceLevel::Global,
            "[::1]:80",
            AccessMode::ReadWrite,
        ),
    ];
    assert_eq!(
        authorize_net(&resources, false, "example.com", 443, NetRequired::Connect),
        Err(NetAuthError::NoProject)
    );
    let auth = authorize_net(&resources, true, "Example.COM", 443, NetRequired::Connect)
        .expect("project connect");
    assert_eq!(auth.level(), ResourceLevel::Project);
    assert_eq!(auth.target(), "example.com:443");
    assert_eq!(auth.access(), AccessMode::Read);
    assert_eq!(
        authorize_net(&resources, true, "example.com", 443, NetRequired::Write),
        Err(NetAuthError::Denied)
    );
    let auth =
        authorize_net(&resources, false, "::1", 80, NetRequired::Write).expect("global write");
    assert_eq!(auth.level(), ResourceLevel::Global);
    assert_eq!(
        authorize_net(&resources, false, "::1", 81, NetRequired::Read),
        Err(NetAuthError::Denied)
    );
    assert_eq!(
        authorize_net(&resources, true, "bad host!", 443, NetRequired::Connect),
        Err(NetAuthError::InvalidTarget)
    );
    for (error, token) in [
        (NetError::Denied, "denied"),
        (NetError::InvalidTarget, "invalid_target"),
        (NetError::Dns, "dns"),
        (NetError::ConnectFailed, "connect_failed"),
        (NetError::Closed, "closed"),
        (NetError::TooLarge, "too_large"),
        (NetError::Io, "io"),
    ] {
        assert_eq!(error.as_str(), token, "case={token}");
    }
}
