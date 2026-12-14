# lattice-workspace

Pure contract crate for the worker instance directory and the workspace
state stream: object schemas, schema-version-1 whole-tree validators,
stream-name helpers, identifier encoding, and the canonical postcard
workspace and instance RPC payloads. Implements the wire contracts of
`docs/specs/app_sdk/11-instance-directory.md`,
`docs/specs/app_sdk/14-workspace.md`,
`docs/specs/app_sdk/14-workspace-rpc.md`,
`docs/specs/app_sdk/00-instance-rpc.md`,
`docs/specs/app_sdk/14-project.md`, and
`docs/specs/app_sdk/14-project-rpc.md` over the primitive tree types of
`lattice-sync-state`. The crate owns no ownership or action semantics, no
instance lifecycle, no replication, no I/O, clocks, randomness,
networking, or UI toolkit.

## Shape

- [`InstanceId`] is the validated wrapper of the ID-25 wire encoding:
  exactly [`ID_LEN`] lowercase hexadecimal characters naming 128 bits of
  worker-allocated opaque id. The same encoding serves project ids;
  [`is_valid_id_encoding`] is the shared check.
- [`INSTANCES_STREAM`], [`WORKSPACE_STREAM`], and
  [`instance_state_stream_name`] produce the stream names of ID-1,
  WSPC-1, and ID-19. Because an [`InstanceId`] is always valid lowercase
  hex, every produced name satisfies the segment rules of sync.
- [`InstanceSchema`], [`WorkspaceSchema`], [`SessionSchema`],
  [`TabSchema`], and [`PlacementSchema`] are the `ObjectSchema`
  implementations of the record tables. [`instances_registry_v1`] and
  [`workspace_registry_v1`] assemble each stream family's schema-version-1
  registry including its whole-tree validator (SP-116).

## Projects

[`PROJECTS_STREAM`] is `/projects` (PJ-8). [`projects_registry_v1`],
with the `project` object schema, and [`validate_projects_v1`] are its
schema-version-1 registry and whole-tree validation (PJ-24): a map keyed by
ID-25 project ids, `project` objects with required `name`, `folder`, and
`created` fields, a textually absolute `folder`, a positive finite integer
`created` no greater than 2^53 unique across the map, byte-exact unique
`name`, and the bounds [`PRJ_MAX_PROJECTS`] (256),
[`PRJ_MAX_NAME_BYTES`] (256), and [`PRJ_MAX_FOLDER_BYTES`] (4096). The
validator never reads the disk (PJ-25). [`ProjectCreateRequest`],
[`ProjectCreateResponse`], and [`ProjectError`] are the canonical
`project.create` payloads of PJR-1 to PJR-8, including
`duplicate_name`.

## Whole-tree validation

[`validate_instance_directory_v1`] (ID-34) and [`validate_workspace_v1`]
(WSPC-29) are pure deterministic functions over a complete [`lattice_sync_state::Node`] tree.
They re-check exact object types, field presence, and primitive kinds
self-contained — even though structural validation in `lattice-sync-state`
already enforces them through the registry — and add every cross-node
invariant: map-key, `instance`, and session `project` id encoding,
`mode` and `phase` vocabularies, empty `params` in v1, sorted
duplicate-free `extension_points`, id uniqueness within record type,
`surface` exactly `main`, and every stream bound constant. Bounds scans are bounded by the
structurally validated tree (SP-117). Neither validator checks that a
placement's instance exists in `/instances` (WSPC-30); that is owner
action validation, not sync validation.

## Workspace RPC

Request records and per-method response enums encode as canonical
postcard exactly per `14-workspace-rpc.md`: variant `0 = ok` carries the
method's ok payload, variant `1 = error` carries [`WorkspaceError`], whose
variant indices `0..=9` are fixed and append-only. [`encode_canonical`]
emits canonical postcard; [`decode_canonical`] decodes, re-encodes, and
requires byte equality, rejecting malformed, trailing, and non-canonical
bytes as malformed requests (WSR-6). Semantic validation order (WSR-9) is
worker-owner behavior and lives outside this crate.

## Instance RPC

The `instance.create` and `instance.close` payloads of
`docs/specs/app_sdk/00-instance-rpc.md` follow the same canonical codec:
[`InstanceCreateRequest`] and [`InstanceCloseRequest`] encode fields in
table order, and [`InstanceCreateResponse`] and [`InstanceCloseResponse`]
carry [`InstanceError`], whose variant indices `0..=4` are fixed and
append-only (IR-10). The IR-20 check order and close semantics are
worker-owner behavior.

## Errors

All decoding failures are [`RpcCodecError`]. Application-level rejections
are [`WorkspaceError`] values inside response enums, never decode errors.
