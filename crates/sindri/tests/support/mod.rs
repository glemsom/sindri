#![allow(dead_code)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::sync::OnceLock;

use serde_json::Value;

/// The devbox toolchain's platform, so the resolve stays offline.
const PLATFORM: &str = "x86_64-unknown-linux-gnu";

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn said(output: &process::Output) -> String {
    let stderr = text(&output.stderr);
    let stderr = stderr.trim();
    match stderr.is_empty() {
        true => output.status.to_string(),
        false => stderr.to_owned(),
    }
}

pub fn run(command: &mut Command) -> Output {
    command.output().expect("the binary should run")
}

pub fn split(request: &[u8]) -> Option<(String, usize)> {
    let end = request
        .windows(4)
        .position(|window| window == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&request[..end]).into_owned();
    Some((head, request.len() - (end + 4)))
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
        self.names
            .iter()
            .find(|(_, package)| package.as_str() == name)
            .map(|(id, _)| id.as_str())
            .unwrap_or_else(|| panic!("the workspace resolves no package named {name}"))
    }

    pub fn direct_dependencies(&self, name: &str) -> Vec<&str> {
        self.edges
            .get(self.id_of(name))
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|id| self.names[id].as_str())
            .collect()
    }
}
