# Projects

Status: draft
Owns: the app-facing project contract: identity, root binding, `{project}` scopes, relative paths, and instance association.

## Design

A project is a named root folder on one worker.

```text
worker
└─ project {prj, name, root}
   ├─ sessions
   ├─ project-level instances
   ├─ detected listeners
   └─ file scope {project}
```

1. Every app instance binds to exactly one project at creation.
2. The binding never changes during the instance lifetime.
3. Capability APIs never expose absolute project paths to guest code.
4. App file paths are `RelPath` values relative to the project root.
5. `{project}` in a capability scope means the bound root of the calling instance.
6. A shell or spawn default working directory is the project root.
7. Project management is platform state; apps consume the binding through capabilities.
8. The Lattice data directory and `~/.ssh` are never inside an app-visible project scope.

## Details

### Project record

| Field | Meaning |
|---|---|
| `prj` | Worker-assigned project identifier |
| `name` | Display name |
| `root` | Canonical absolute path on the worker |

1. The worker owns project records.
2. The canonical root resolves symlinks and removes `.` and `..` segments.
3. The root of a project never changes after creation.
4. Removing a project record never deletes or changes the root folder.
5. TBD: What happens to sessions and instances when their project is removed?

### Instance binding

```text
create{app, package, params, session?, prj}
          │
          ▼
instance meta: canonical root + grants + ports + secrets
```

1. Creation names the target `prj`.
2. The worker refuses an unknown `prj`.
3. The worker refuses a `prj` different from the session's project.
4. An instance without a session belongs directly to the project.
5. Project-level instances serve project-wide UI, such as file management.
6. The canonical root is stored in instance metadata.
7. Renaming or removing the project never changes a live instance binding.
8. An instance identifier is valid only on the worker that created it.

### Path boundary

| Inside app | Outside app |
|---|---|
| `RelPath` | Canonical absolute root |
| Empty path means project root | Worker host resolves beneath root |
| No host name or worker prefix | Platform attaches `prj` and worker identity |

1. A `RelPath` is relative to the project root.
2. It is not absolute and contains no NUL byte.
3. It contains no `..` segment.
4. Its segments are non-empty.
5. Its encoded length is at most 4096 bytes, proposed.
6. TBD: Is a `.` segment rejected or normalized?
7. Capability errors never reveal the absolute root.
8. Process output may still contain absolute paths produced by the process itself.

### Root allowance and confinement

1. Project creation is allowed only beneath configured worker roots.
2. The default allowed root is `$HOME`, proposed.
3. The worker rechecks allowance when it starts and when it opens the root.
4. A root swapped for a symlink is refused.
5. The Lattice data directory is always denied.
6. `~/.ssh` is always denied.
7. These denials apply even when the project root is `$HOME`.
8. TBD: May two project roots overlap?

### Scope substitution

```toml
[caps."dev.lattice.fs"]
version = 1
read = ["{project}"]
write = ["{project}"]
```

1. `{project}` is not a free-form path.
2. It expands to the root stored in instance metadata.
3. A project rename never rewrites existing grants.
4. Capability implementations enforce the scope for every call and need.
5. An instance of another project is denied, even when paths look similar.

### Process behavior

1. A shell created in a project starts in the project root.
2. A manifest spawn without an explicit working directory starts in the project root.
3. The project root is a working directory default, not a chroot.
4. File capabilities enforce app-visible confinement independently of process working directories.
5. TBD: Can a spawn template declare a relative working directory outside the project?

### App consumption patterns

| Pattern | Contract |
|---|---|
| Read project files | Declare `dev.lattice.fs` read scope `{project}` |
| Write project files | Declare write scope `{project}` |
| Open project in IDE | Call deck IDE with a `RelPath` |
| Persist app data per project | Use worker KV scoped by install identity and project |
| Show project listeners | Use `dev.lattice.ports` read scope `{project}` |

### Invariants

1. Every instance has exactly one immutable project binding.
2. Capability APIs never pass absolute worker paths to guest code.
3. A project capability cannot access another project's root through the calling instance.
4. The Lattice data directory and `~/.ssh` remain unreachable through project capability APIs.
5. Project removal never mutates the file system.

### Open questions

- TBD: Does `project` replace the current `workspace` folder concept, or is it a distinct entity?
- TBD: Does a worker create a default project during pairing?
- TBD: Are project names unique per worker, and what charset and length apply?
- TBD: What is the exact type and width of `prj`?
- TBD: Can creation of a missing project root create the directory?
- TBD: Are projects listed only per worker, or synchronized in user metadata?
- TBD: How does an app learn the project display name without accessing platform internals?
