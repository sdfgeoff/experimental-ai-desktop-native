use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    workspace: Option<PathBuf>,
}
struct BaseDirs {
    home: PathBuf,
    config: PathBuf,
    data: PathBuf,
}
impl BaseDirs {
    fn new(home: PathBuf, config: Option<PathBuf>, data: Option<PathBuf>) -> Result<Self> {
        anyhow::ensure!(home.is_absolute(), "HOME must be an absolute path");
        Ok(Self {
            config: config
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".config")),
            data: data
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".local/share")),
            home,
        })
    }
    fn from_env() -> Result<Self> {
        Self::new(
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .context("HOME is not set")?,
            std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
            std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        )
    }
}
fn expand_home(path: &Path, home: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => path.to_path_buf(),
    }
}
fn config_argument(mut args: impl Iterator<Item = OsString>) -> Result<Option<PathBuf>> {
    let first = args.next();
    if args.next().is_some()
        || first
            .as_ref()
            .is_some_and(|a| a.to_string_lossy().starts_with('-'))
    {
        bail!(
            "Usage: field-native [CONFIG.json] — the only argument is an optional config-file path"
        );
    }
    Ok(first.map(PathBuf::from))
}
fn load_or_create(path: &Path, default_workspace: PathBuf) -> Result<Config> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Cannot create config directory {}", parent.display()))?;
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            let mut text = serde_json::to_vec_pretty(&Config {
                workspace: Some(default_workspace),
            })?;
            text.push(b'\n');
            file.write_all(&text)
                .with_context(|| format!("Cannot write config {}", path.display()))?;
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot create config {}", path.display()))
        }
    }
    let text =
        std::fs::read(path).with_context(|| format!("Cannot read config {}", path.display()))?;
    serde_json::from_slice(&text).with_context(|| format!("Invalid config {}", path.display()))
}
fn resolve(arg: Option<&Path>, bases: &BaseDirs, launch_dir: &Path) -> Result<PathBuf> {
    let default_workspace = bases.data.join("field");
    let config = arg
        .map(|p| expand_home(p, &bases.home))
        .unwrap_or_else(|| bases.config.join("field/config.json"));
    let config = if config.is_absolute() {
        config
    } else {
        launch_dir.join(config)
    };
    let settings = load_or_create(&config, default_workspace.clone())?;
    let workspace = settings.workspace.unwrap_or(default_workspace);
    anyhow::ensure!(
        !workspace.as_os_str().is_empty(),
        "Workspace in {} must not be empty",
        config.display()
    );
    let workspace = expand_home(&workspace, &bases.home);
    let workspace = if workspace.is_absolute() {
        workspace
    } else {
        config
            .parent()
            .context("Config has no parent directory")?
            .join(workspace)
    };
    std::fs::create_dir_all(&workspace)
        .with_context(|| format!("Cannot create workspace {}", workspace.display()))?;
    std::fs::canonicalize(&workspace)
        .with_context(|| format!("Cannot open workspace {}", workspace.display()))
}
pub fn workspace_from_args(args: impl Iterator<Item = OsString>) -> Result<PathBuf> {
    let argument = config_argument(args)?;
    resolve(
        argument.as_deref(),
        &BaseDirs::from_env()?,
        &std::env::current_dir()?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str) -> (PathBuf, BaseDirs) {
        let root = std::env::current_dir()
            .unwrap()
            .join(".local/tests/config")
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let bases = BaseDirs::new(root.join("home"), None, None).unwrap();
        (root, bases)
    }
    #[test]
    fn creates_default_config_and_workspace_and_preserves_existing_config() {
        let (root, bases) = fixture("defaults");
        let workspace = resolve(None, &bases, &root).unwrap();
        assert_eq!(workspace, bases.home.join(".local/share/field"));
        let path = bases.config.join("field/config.json");
        let text = std::fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&text).unwrap()["workspace"],
            workspace.to_str().unwrap()
        );
        assert_eq!(resolve(None, &bases, &root).unwrap(), workspace);
        assert_eq!(std::fs::read(path).unwrap(), text);
    }
    #[test]
    fn xdg_overrides_and_relative_environment_values() {
        let (root, _) = fixture("xdg");
        let bases = BaseDirs::new(
            root.join("home"),
            Some(root.join("config home")),
            Some(root.join("data home")),
        )
        .unwrap();
        assert_eq!(
            resolve(None, &bases, &root).unwrap(),
            root.join("data home/field")
        );
        assert!(root.join("config home/field/config.json").exists());
        let fallback =
            BaseDirs::new(root.join("home"), Some("relative".into()), Some("".into())).unwrap();
        assert_eq!(fallback.config, root.join("home/.config"));
        assert_eq!(fallback.data, root.join("home/.local/share"));
    }
    #[test]
    fn custom_config_tilde_and_relative_workspace_are_stable() {
        let (root, bases) = fixture("custom");
        let path = root.join("settings/custom.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"workspace":"~/projects/field"}"#).unwrap();
        assert_eq!(
            resolve(Some(Path::new("settings/custom.json")), &bases, &root).unwrap(),
            bases.home.join("projects/field")
        );
        std::fs::write(&path, r#"{"workspace":"../my workspace"}"#).unwrap();
        assert_eq!(
            resolve(Some(&path), &bases, &root.join("another launch directory")).unwrap(),
            root.join("my workspace")
        );
        let another = Path::new("~/configs/new.json");
        resolve(Some(another), &bases, &root).unwrap();
        assert!(bases.home.join("configs/new.json").exists());
        assert!(!bases.config.join("field/config.json").exists());
    }
    #[test]
    fn malformed_or_invalid_settings_are_reported_without_overwriting() {
        let (root, bases) = fixture("invalid");
        let path = root.join("config.json");
        for invalid in [
            "broken",
            r#"{"workspace":123}"#,
            r#"{"workspace":""}"#,
            r#"{"workspce":"/wrong"}"#,
        ] {
            std::fs::write(&path, invalid).unwrap();
            assert!(resolve(Some(&path), &bases, &root).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), invalid);
        }
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(
            resolve(Some(&path), &bases, &root).unwrap(),
            bases.data.join("field")
        );
    }
    #[test]
    fn accepts_only_one_optional_config_path() {
        assert!(config_argument(std::iter::empty()).unwrap().is_none());
        assert_eq!(
            config_argument([OsString::from("config file.json")].into_iter()).unwrap(),
            Some("config file.json".into())
        );
        for args in [
            vec!["--workspace"],
            vec!["--render", "a.js"],
            vec!["a.json", "b.json"],
        ] {
            assert!(config_argument(args.into_iter().map(OsString::from)).is_err());
        }
    }
}
