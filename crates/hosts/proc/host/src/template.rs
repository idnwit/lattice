//! Spawn template validation and host-side expansion (PR-2, PR-8, PR-41,
//! PR-42, LP-33).

use lattice_proc_ipc::Size;
use lattice_wasm_runtime::{
    MAX_SPAWN_ARG_BYTES, MAX_SPAWN_ARGS, MAX_SPAWN_ENV_BYTES, MAX_SPAWN_ENV_VARS,
    MAX_SPAWN_NAME_BYTES, MAX_SPAWN_TEMPLATES, ProcessError,
};

const SHELL_HOLE: &str = "$SHELL";
const SHELL_ENV: &str = "TERM=xterm-256color";
const COLORTERM_ENV: &str = "COLORTERM=truecolor";

/// One validated manifest `[[spawn]]` template (PR-41).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnTemplate {
    name: String,
    argv: Vec<String>,
    env: Vec<String>,
}

impl SpawnTemplate {
    /// Validates one template after the manifest checks: name grammar,
    /// argument bounds, and sorted unique non-reserved env entries.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] for any PR-41/PR-42 violation.
    pub fn try_new(
        name: String,
        argv: Vec<String>,
        env: Vec<String>,
    ) -> Result<Self, ProcessError> {
        validate_name(&name)?;
        validate_argv(&argv)?;
        validate_env(&env)?;
        Ok(Self { name, argv, env })
    }

    /// The declared template name.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

/// Validates a full template list bound and ordering (MF-24, PR-41).
///
/// # Errors
///
/// [`ProcessError::InvalidTemplate`] for too many templates, duplicate or
/// unsorted names, or an invalid template.
pub(crate) fn validate_templates(templates: &[SpawnTemplate]) -> Result<(), ProcessError> {
    if templates.len() > MAX_SPAWN_TEMPLATES {
        return Err(ProcessError::InvalidTemplate);
    }
    for pair in templates.windows(2) {
        if let [left, right] = pair
            && left.name >= right.name
        {
            return Err(ProcessError::InvalidTemplate);
        }
    }
    Ok(())
}

/// Resolves the worker login shell for `$SHELL` expansion and LP-33 env:
/// an absolute nonempty `$SHELL`, with `/bin/sh` fallback.
pub fn resolve_worker_shell() -> String {
    match std::env::var("SHELL") {
        Ok(shell) if shell.starts_with('/') && !shell.as_bytes().contains(&0) => shell,
        _ => "/bin/sh".to_owned(),
    }
}

/// Expanded argv, env, cwd, and size sent in a `Spawn` request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExpandedSpawn {
    pub(crate) argv: Vec<String>,
    pub(crate) env: Vec<String>,
    pub(crate) cwd: String,
    pub(crate) size: Size,
}

impl SpawnTemplate {
    /// Expands `$SHELL` entries, injects LP-33 host env, and validates cwd
    /// and shell bytes.
    pub(crate) fn expand(
        &self,
        size: Size,
        iid_text: &str,
        cwd: &str,
        shell: &str,
    ) -> Result<ExpandedSpawn, ProcessError> {
        validate_cwd(cwd)?;
        validate_shell(shell)?;
        let argv = self
            .argv
            .iter()
            .map(|arg| {
                if arg == SHELL_HOLE {
                    shell.to_owned()
                } else {
                    arg.clone()
                }
            })
            .collect::<Vec<_>>();
        validate_argv(&argv)?;
        let shell_entry = format!("SHELL={shell}");
        let iid_entry = format!("LATTICE_INSTANCE_ID={iid_text}");
        for entry in [&shell_entry, SHELL_ENV, COLORTERM_ENV, &iid_entry] {
            validate_host_env(entry)?;
        }
        let mut env = self.env.clone();
        env.push(shell_entry);
        env.push(SHELL_ENV.to_owned());
        env.push(COLORTERM_ENV.to_owned());
        env.push(iid_entry);
        Ok(ExpandedSpawn {
            argv,
            env,
            cwd: cwd.to_owned(),
            size,
        })
    }
}

fn validate_name(name: &str) -> Result<(), ProcessError> {
    let bytes = name.as_bytes();
    let Some((first, rest)) = bytes.split_first() else {
        return Err(ProcessError::InvalidTemplate);
    };
    if bytes.len() > MAX_SPAWN_NAME_BYTES || !first.is_ascii_lowercase() {
        return Err(ProcessError::InvalidTemplate);
    }
    if rest
        .iter()
        .any(|byte| !byte.is_ascii_lowercase() && !byte.is_ascii_digit() && *byte != b'_')
    {
        return Err(ProcessError::InvalidTemplate);
    }
    Ok(())
}

fn validate_argv(argv: &[String]) -> Result<(), ProcessError> {
    if argv.is_empty() || argv.len() > MAX_SPAWN_ARGS {
        return Err(ProcessError::InvalidTemplate);
    }
    for arg in argv {
        if arg.len() > MAX_SPAWN_ARG_BYTES || arg.as_bytes().contains(&0) || arg.contains("{port.")
        {
            return Err(ProcessError::InvalidTemplate);
        }
    }
    Ok(())
}

fn validate_env(env: &[String]) -> Result<(), ProcessError> {
    if env.len() > MAX_SPAWN_ENV_VARS {
        return Err(ProcessError::InvalidTemplate);
    }
    let mut previous: Option<&str> = None;
    for entry in env {
        validate_env_entry(entry)?;
        let name = entry.split_once('=').map(|(name, _)| name).unwrap_or("");
        if previous.is_some_and(|prev| prev >= name) {
            return Err(ProcessError::InvalidTemplate);
        }
        previous = Some(name);
    }
    Ok(())
}

fn validate_env_entry(entry: &str) -> Result<(), ProcessError> {
    if entry.len() > MAX_SPAWN_ENV_BYTES || entry.as_bytes().contains(&0) {
        return Err(ProcessError::InvalidTemplate);
    }
    let Some((name, _value)) = entry.split_once('=') else {
        return Err(ProcessError::InvalidTemplate);
    };
    if !valid_env_name(name) || is_reserved_env(name) || entry.contains("{port.") {
        return Err(ProcessError::InvalidTemplate);
    }
    Ok(())
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn is_reserved_env(name: &str) -> bool {
    name == "SHELL" || name == "TERM" || name == "COLORTERM" || name.starts_with("LATTICE_")
}

fn validate_host_env(entry: &str) -> Result<(), ProcessError> {
    if entry.len() > MAX_SPAWN_ENV_BYTES || entry.as_bytes().contains(&0) || !entry.contains('=') {
        return Err(ProcessError::InvalidTemplate);
    }
    Ok(())
}

fn validate_cwd(cwd: &str) -> Result<(), ProcessError> {
    if cwd.is_empty() || cwd.as_bytes().contains(&0) {
        return Err(ProcessError::InvalidTemplate);
    }
    Ok(())
}

fn validate_shell(shell: &str) -> Result<(), ProcessError> {
    if shell.is_empty() || shell.as_bytes().contains(&0) {
        return Err(ProcessError::InvalidTemplate);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size() -> Size {
        Size::try_new(80, 24).expect("size")
    }

    #[test]
    fn shell_expansion_and_env_injection_follow_lp_33() {
        let template = SpawnTemplate::try_new(
            "shell".to_owned(),
            vec!["$SHELL".to_owned(), "-l".to_owned()],
            vec!["FOO=bar".to_owned()],
        )
        .expect("template");
        let expanded = template
            .expand(
                size(),
                "0000000000000000000000000000000a",
                "/tmp",
                "/bin/zsh",
            )
            .expect("expand");
        assert_eq!(expanded.argv, ["/bin/zsh", "-l"]);
        assert_eq!(
            expanded.env,
            [
                "FOO=bar",
                "SHELL=/bin/zsh",
                "TERM=xterm-256color",
                "COLORTERM=truecolor",
                "LATTICE_INSTANCE_ID=0000000000000000000000000000000a"
            ]
        );
        assert_eq!(expanded.cwd, "/tmp");
    }

    #[test]
    fn reserved_or_unsorted_env_is_invalid_template() {
        for env in [
            vec!["TERM=xterm".to_owned()],
            vec!["LATTICE_X=1".to_owned()],
            vec!["B=1".to_owned(), "A=2".to_owned()],
            vec!["A=1".to_owned(), "A=2".to_owned()],
            vec!["1A=x".to_owned()],
            vec!["NO_EQ".to_owned()],
        ] {
            assert_eq!(
                SpawnTemplate::try_new("shell".to_owned(), vec!["sh".to_owned()], env.clone()),
                Err(ProcessError::InvalidTemplate),
                "case={env:?}"
            );
        }
    }
}
