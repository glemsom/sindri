#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::OnceLock;

use serde_json::Value;
use sindri_core::bash;
use sindri_core::config::Config;
use sindri_core::policy::{Boundary, Enforcement};
use sindri_core::provider::Client;
use sindri_core::provider::replay::Replay;
use sindri_core::redact::SecretSet;
use sindri_core::skills::Catalog;
use sindri_core::tools::{FrontEnd, ToolSet};
use tempfile::TempDir;

const BANNED: [&str; 3] = ["ratatui", "clap", "crossterm"];

/// The devbox toolchain's platform, so the resolve stays offline.
const PLATFORM: &str = "x86_64-unknown-linux-gnu";

pub fn said(output: &process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    match stderr.is_empty() {
        true => output.status.to_string(),
        false => stderr.to_owned(),
    }
}

pub fn sandbox() -> Option<()> {
    let problem = match Command::new(bash::BWRAP).arg("--version").output() {
        Err(error) => Some(format!("bwrap not on PATH: {error}")),
        Ok(version) if !version.status.success() => {
            Some(format!("bwrap --version failed: {}", said(&version)))
        }
        Ok(_) => match Command::new(bash::BWRAP)
            .args(["--unshare-all", "--ro-bind", "/", "/", "--dev", "/dev"])
            .args(["--proc", "/proc", "--", "true"])
            .output()
        {
            Err(error) => Some(format!("bwrap could not be run: {error}")),
            Ok(probe) if !probe.status.success() => Some(format!(
                "bwrap cannot create an unprivileged sandbox: {}",
                said(&probe)
            )),
            Ok(_) => None,
        },
    };

    let Some(reason) = problem else {
        return Some(());
    };
    let line = format!("sandbox tier: skipped (bwrap unavailable: {reason})\n");
    let _ = std::io::stderr().write_all(line.as_bytes());
    None
}

pub fn environment(vars: &[(&str, &str)]) -> BTreeMap<String, String> {
    vars.iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

pub fn bare_home() -> TempDir {
    tempfile::tempdir().expect("a temp dir")
}

pub fn config_home(text: &str) -> TempDir {
    let home = tempfile::tempdir().expect("a temp dir");
    let directory = home.path().join("sindri");
    fs::create_dir_all(&directory).expect("the sindri directory");
    fs::write(directory.join("config.toml"), text).expect("the config file");
    home
}

pub fn client_over(replay: &Replay) -> Client {
    Client::over(replay.clone(), SecretSet::default()).waits(|_| {})
}

pub fn tools() -> ToolSet {
    let workspace = tempfile::tempdir().expect("a temp dir");
    let boundary = Boundary::from_config(
        &Config::default(),
        workspace.path(),
        Enforcement::Bubblewrap,
    )
    .expect("the boundary holds");
    ToolSet::new(&boundary, &Catalog::default(), FrontEnd::Batch)
}

pub fn sources(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = fs::read_dir(&directory).expect("the tree is readable");
        for entry in entries {
            let path = entry.expect("a directory entry").path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() {
                if !name.starts_with('.') && name != "target" {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

pub struct Graph {
    names: HashMap<String, String>,
    edges: HashMap<String, Vec<String>>,
}

pub fn workspace_metadata() -> &'static Value {
    static METADATA: OnceLock<Value> = OnceLock::new();
    METADATA.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| String::from("cargo"));
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let output = Command::new(cargo)
            .args(["metadata", "--format-version", "1", "--offline"])
            .args(["--filter-platform", PLATFORM])
            .args(["--manifest-path", manifest])
            .output()
            .expect("cargo metadata should run");
        assert!(
            output.status.success(),
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("cargo metadata should emit JSON")
    })
}

pub fn resolved_graph(metadata: &Value) -> Graph {
    let names = metadata["packages"]
        .as_array()
        .expect("packages is a list")
        .iter()
        .map(|package| {
            (
                package["id"].as_str().expect("id is a string").to_owned(),
                package["name"]
                    .as_str()
                    .expect("name is a string")
                    .to_owned(),
            )
        })
        .collect();

    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    for node in metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes is a list")
    {
        let id = node["id"].as_str().expect("node id is a string").to_owned();
        let deps = node["deps"]
            .as_array()
            .expect("node deps is a list")
            .iter()
            .map(|dep| dep["pkg"].as_str().expect("dep pkg is a string").to_owned())
            .collect();
        edges.insert(id, deps);
    }

    Graph { names, edges }
}

impl Graph {
    fn id_of(&self, name: &str) -> &str {
        let id = self
            .names
            .iter()
            .find(|(_, package)| package.as_str() == name)
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("the workspace resolves no package named {name}"));
        id.as_str()
    }

    pub fn paths_to_banned(&self, root: &str) -> Vec<String> {
        let root = self.id_of(root).to_owned();
        let mut came_from: HashMap<String, Option<String>> = HashMap::new();
        came_from.insert(root.clone(), None);
        let mut queue = VecDeque::from([root.clone()]);

        while let Some(id) = queue.pop_front() {
            for next in self.edges.get(&id).into_iter().flatten() {
                if !came_from.contains_key(next) {
                    came_from.insert(next.clone(), Some(id.clone()));
                    queue.push_back(next.clone());
                }
            }
        }

        let mut paths: Vec<String> = came_from
            .iter()
            .filter(|(id, _)| {
                self.names
                    .get(*id)
                    .is_some_and(|name| BANNED.contains(&name.as_str()))
            })
            .map(|(id, _)| {
                let mut crumbs = vec![id.clone()];
                let mut cursor = id;
                while let Some(Some(previous)) = came_from.get(cursor) {
                    crumbs.push(previous.clone());
                    cursor = previous;
                }
                crumbs.reverse();
                let names: Vec<&str> = crumbs.iter().map(|id| self.names[id].as_str()).collect();
                names.join(" -> ")
            })
            .collect();
        paths.sort();
        paths
    }
}
