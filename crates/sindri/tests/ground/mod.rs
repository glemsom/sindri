//! `dead_code` is allowed: every test binary compiles this harness and each reads a different part.
#![allow(dead_code)]

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use tempfile::TempDir;

pub struct Ground {
    /// Held so the directories outlive the paths that name them.
    pub _root: TempDir,
    pub workspace: PathBuf,
    pub config: PathBuf,
    pub state: PathBuf,
}

impl Ground {
    pub fn new() -> Ground {
        let root = tempfile::tempdir().expect("a temp ground");
        let ground = Ground {
            workspace: root.path().join("workspace"),
            config: root.path().join("config"),
            state: root.path().join("state"),
            _root: root,
        };
        for path in [&ground.workspace, &ground.config, &ground.state] {
            std::fs::create_dir_all(path).expect("a directory");
        }
        ground
    }

    pub fn named() -> Ground {
        let ground = Ground::new();
        ground.naming_a_run();
        ground
    }

    pub fn naming_a_run(&self) {
        let directory = self.config.join("sindri");
        std::fs::create_dir_all(&directory).expect("the config directory");
        std::fs::write(
            directory.join("config.toml"),
            "provider = \"anthropic\"\nmodel = \"claude-sonnet-4-5\"\n",
        )
        .expect("a config naming a run");
    }

    pub fn workspace(&self) -> PathBuf {
        std::fs::canonicalize(&self.workspace).expect("the workspace resolves")
    }

    pub fn machine(&self, body: &str) -> String {
        let bin = self.config.join("machine");
        std::fs::create_dir_all(&bin).expect("a machine directory");
        let bwrap = bin.join("bwrap");
        std::fs::write(&bwrap, format!("#!/bin/sh\n{body}\n")).expect("a stand-in bwrap");
        std::fs::set_permissions(&bwrap, Permissions::from_mode(0o755))
            .expect("the stand-in is executable");
        format!("{}:/usr/bin:/bin", bin.display())
    }

    pub fn binary(&self, path: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sindri"));
        command
            .env_clear()
            .env("PATH", path)
            .env("XDG_CONFIG_HOME", &self.config)
            .env("XDG_STATE_HOME", &self.state)
            .env("HOME", &self.config)
            .current_dir(&self.workspace);
        command
    }
}
