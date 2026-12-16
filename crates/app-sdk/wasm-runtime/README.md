# lattice-wasm-runtime

Pure, host-independent contract of the Lattice app WASM ABI: the v1 world
vocabulary, semantic package-version acceptance, typed boundary values,
byte bounds, validation helpers, canonical `IntentResult` postcard encoding,
and serialized invocation ordering. Implements the contract slices of
`docs/specs/app_sdk/15-wasm-runtime.md`,
`docs/specs/app_sdk/15-wasm-runtime-wit.md`, and the response encoding of
`docs/specs/app_sdk/15-wasm-runtime-host.md`. The crate owns no WASM engine,
component instantiation, fuel metering, host transactions, sync commits,
capability linker, I/O, clocks, randomness, networking, or UI toolkit.
In particular, it has no wasmtime, wit-component, or wit-bindgen dependency.

## Interface

[`wit/app.wit`](wit/app.wit) is the byte-identical WIT snapshot of WA-1,
also exposed as [`APP_WIT_V1`]. [`wit/1.1.0/app.wit`](wit/1.1.0/app.wit) is
the additive 1.1.0 snapshot exposed as [`APP_WIT_V1_1`].
[`wit/1.2.0/app.wit`](wit/1.2.0/app.wit) is the additive 1.2.0 runner
`fs-host` snapshot exposed as [`APP_WIT_V1_2`]. The guest SDK uses
world-renamed copies under `wit/1.1.0-guest` and `wit/1.2.0-guest`.
The typed read-only FS contract lives in [`fs`](src/fs.rs): validated
[`RelPath`] and entry/listing types, [`FsError`] tokens, and the
`RELPATH_MAX_BYTES` / `DIR_LISTING_MAX_ENTRIES` / `TEXT_READ_MAX_BYTES` /
`MAX_ETAG_BYTES` bounds. [`World::required_exports_v1`] and
[`World::required_exports_v1_1`] name the required exports of each world,
and [`World::required_exports_for`] selects them by version.
[`PackageVersion::accepted_by_v1_host`] implements the WR-4 acceptance range
`>=1.0.0 <2.0.0` for numeric release versions only; pre-release/build
identifiers and manifest parsing are outside this contract slice.
[`PackageVersion::uses_v1_1_worlds`] selects the additive 1.1.0 worlds for
`>=1.1.0` within major 1.

The crate also pins the typed process capability records and canonical
`ProcessEvent` encoding of PR-40 through PR-43, the `ProcessError` vocabulary,
effect/query/settings/delta validation bounds of EF-25, EF-26, WH-66, WH-67,
ST-37, and WA-23, and the 1.1.0 lifecycle additions (`process-event`,
`state-delta`, `query`, replay, `settings-changed`, and `query-result`).

```rust
use lattice_wasm_runtime::{Action, PackageVersion, validate_actions};

let action = Action {
    method: "increment".to_owned(),
    payload: Vec::new(),
};
assert!(validate_actions(&[action]).is_ok());
assert!(PackageVersion::new(1, 0, 0).accepted_by_v1_host());
assert!(!PackageVersion::new(2, 0, 0).accepted_by_v1_host());
```

[`RenderEnv`] and [`Action`] are unchecked representations of the typed WIT
boundary. Validate them with [`validate_render_env`], [`validate_intent`], and
[`validate_actions`] before trusting host- or guest-supplied values. Byte
slices have separate helpers for runner state, v1 init parameters, input
events, and guest error strings. [`decode_state_bytes`] additionally decodes
the canonical complete root state node through a caller-supplied sync schema
registry; app-owned schema meaning stays outside this crate.

## Wire methods

[`parse_app_intent_method`] parses one app intent wire method under PM-7 and
PM-8 of `docs/specs/app_sdk/13-platform-methods.md`: the shape
`app.<app-id>.<iid>.<action>`, where `<action>` is the final segment,
`<iid>` the penultimate segment (validated as ID-25), and `<app-id>` one or
more nonempty PM-1 segments joined canonically with `.`. The returned
[`AppIntentMethod`] carries the canonical application id, a validated
`InstanceId`, and the action segment. The final action segment is validated
with the same helper guests face (`MAX_METHOD_BYTES` per PM-11), while the
application id carries no byte bound here because PM-11 leaves that bound to
the owning app specification. Structural failures report the stable
`wasm_runtime.invalid_wire_method` code. [`is_valid_app_id`] applies the
same application-id grammar alone, for manifests that name an application
id outside any wire method.

## IntentResult

[`IntentResult`] variant order is normative and append-only: `0 = Ok` and
`1 = Error(String)`. [`encode_intent_result`] emits canonical postcard and
intentionally does not validate the unchecked in-memory value.
[`decode_intent_result`] is the acceptance boundary: it decodes, re-encodes,
requires byte equality, and enforces [`MAX_ERROR_BYTES`], so trailing bytes,
non-minimal varints, unknown variants, malformed UTF-8, and oversized error
strings reject.

## Invocation ordering

[`ViewerInvocationOrder`] and [`RunnerInvocationOrder`] are small sans-IO
order guards for a future engine adapter. They reject concurrent, nested, or
re-entrant invocation begins (WR-33), require viewer `load` completion first
(WR-34), require exactly one runner `init` or `load` first (WR-41), and keep
runner `intent` unavailable until the host explicitly marks the start
transaction successful (WR-43). After a runner `intent` completes with
success or a guest app-error, exactly one `state` export must run next
(WH-9). After the host finishes validation and commit/no-commit processing,
it explicitly closes the ordering boundary with
[`RunnerInvocationOrder::finish_intent_transaction`] before another `intent`
may begin. [`RunnerCompletion`]
distinguishes success, guest app-error, and trap; traps and host-observed
dead instances close the component-instance guard. The guards do not
implement WH-10 validation, commit or no-commit decisions, failure counts,
re-instantiation, or RPC response logic.

## Errors

All failures are [`WasmRuntimeError`], with stable machine-readable
[`WasmRuntimeError::code`] values. Validation errors never carry guest byte
payloads or secrets.


## Capability resources and async policy

[`CapabilityResource`], [`ResourceLevel`], and [`AccessMode`] model the
canonical 1.3.0 manifest permission records. [`authorize_fs`] and
[`authorize_net`] evaluate declared resources fail-closed for every
operation, selecting longest filesystem prefixes and exact canonical
network host and port targets. The 1.3.0 WIT snapshot is exposed as
`APP_WIT_V1_3`.
