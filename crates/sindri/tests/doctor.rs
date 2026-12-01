use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

struct Ground {
    _root: TempDir,
    workspace: PathBuf,
    config: PathBuf,
    state: PathBuf,
}

impl Ground {
    fn new() -> Ground {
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
        ground.naming_a_run();
        ground
    }

    fn naming_a_run(&self) {
        let directory = self.config.join("sindri");
        std::fs::create_dir_all(&directory).expect("the config directory");
        std::fs::write(
            directory.join("config.toml"),
            "provider = \"anthropic\"\nmodel = \"claude-sonnet-4-5\"\n",
        )
        .expect("a config naming a run");
    }

    fn skill(&self, scope: &Path, name: &str, description: &str) {
        let directory = scope.join(name);
        std::fs::create_dir_all(&directory).expect("a skill directory");
        std::fs::write(
            directory.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n---\n\nBody of {name}.\n"),
        )
        .expect("a SKILL.md");
    }

    fn repo_skill(&self, name: &str, description: &str) {
        let scope = self.workspace.join(".agents").join("skills");
        std::fs::create_dir_all(&scope).expect("a repo scope");
        self.skill(&scope, name, description);
    }

    fn broken_repo_skill(&self, name: &str) -> PathBuf {
        let directory = self.workspace.join(".agents").join("skills").join(name);
        std::fs::create_dir_all(&directory).expect("a skill directory");
        let file = directory.join("SKILL.md");
        std::fs::write(&file, "Instructions, and nothing that names them.\n").expect("a SKILL.md");
        file
    }

    fn user_skill(&self, name: &str, description: &str) {
        let scope = self.config.join(".agents").join("skills");
        std::fs::create_dir_all(&scope).expect("a user scope");
        self.skill(&scope, name, description);
    }

    fn user_skill_path(&self, name: &str) -> PathBuf {
        self.config.join(".agents").join("skills").join(name)
    }

    fn machine(&self, body: &str) -> String {
        let bin = self.config.join("machine");
        std::fs::create_dir_all(&bin).expect("a machine directory");
        let bwrap = bin.join("bwrap");
        std::fs::write(&bwrap, format!("#!/bin/sh\n{body}\n")).expect("a stand-in bwrap");
        std::fs::set_permissions(&bwrap, Permissions::from_mode(0o755))
            .expect("the stand-in is executable");
        format!("{}:/usr/bin:/bin", bin.display())
    }

    fn command(&self, path: &str) -> Command {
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

fn kept_sessions(ground: &Ground) -> Vec<String> {
    let root = ground.state.join("sindri").join("sessions");
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

const RESTRICTED: &str = "if [ \"${1:-}\" = --version ]; then\n  \
                          echo 'bubblewrap 0.12.0 (stand-in)'\n  exit 0\nfi\n\
                          echo 'bwrap: setting up uid map: Permission denied' >&2\nexit 1";

const PROVES: &str = "if [ \"${1:-}\" = --version ]; then\n  \
                      echo 'bubblewrap 0.12.0 (stand-in)'\n  exit 0\nfi\n\
                      exit 0";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn run(command: &mut Command) -> Output {
    command.output().expect("the binary should run")
}

fn a_report_was_made(output: &Output) {
    assert!(
        matches!(output.status.code(), Some(0) | Some(3)),
        "doctor ended {:?} instead of reporting: stdout:\n{}\nstderr:\n{}",
        output.status.code(),
        text(&output.stdout),
        text(&output.stderr)
    );
}

fn row<'a>(stdout: &'a str, name: &str) -> &'a str {
    stdout
        .lines()
        .find(|line| line.split_whitespace().any(|word| word == name))
        .unwrap_or_else(|| panic!("doctor never listed `{name}`:\n{stdout}"))
}

const WIRE_KEY: &str = "sk-ant-a-key-no-report-may-draw";

#[test]
fn a_key_in_the_wires_own_variable_is_a_run_the_doctor_describes() {
    let ground = Ground::new();
    let path = ground.machine(PROVES);

    let output = run(ground
        .command(&path)
        .env("ANTHROPIC_API_KEY", WIRE_KEY)
        .args(["doctor"]));

    a_report_was_made(&output);
    let out = text(&output.stdout);
    let err = text(&output.stderr);
    assert!(
        err.is_empty(),
        "the only key the config holds is the one the wire names, so nothing refuses: {err}"
    );
    assert!(
        !out.contains(WIRE_KEY) && !err.contains(WIRE_KEY),
        "a report describes a run and never the credential it holds: stdout:\n{out}\nstderr:\n{err}"
    );
}

#[test]
fn a_config_that_names_no_run_is_refused_in_the_runs_own_words() {
    let ground = Ground::new();
    std::fs::write(ground.config.join("sindri").join("config.toml"), "")
        .expect("a config that names no run");
    let path = std::env::var("PATH").expect("this machine has a PATH");

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    let err = text(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(2),
        "a config that holds no run is the usage refusal a run exits with: stdout:\n{out}\nstderr:\n{err}"
    );
    assert!(
        err.contains("a run needs a provider and a model"),
        "the refusal is the words a run refuses in, not a card of its own: {err}"
    );
    assert!(out.is_empty(), "a refusal is no report: {out}");
    assert!(
        kept_sessions(&ground).is_empty(),
        "a doctor refused before it held a launch leaves no session behind: {:?}",
        kept_sessions(&ground)
    );
}

#[test]
fn every_skill_found_is_listed_with_the_scope_it_came_from() {
    let ground = Ground::new();
    ground.user_skill("greet", "say hello to whoever is there");
    ground.repo_skill("review", "read the diff before you commit it");
    let path = ground.machine(PROVES);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    a_report_was_made(&output);

    assert!(
        out.contains("skills (4 found)"),
        "the catalog is counted, and the builtin is one of them:\n{out}"
    );
    let builtin = row(&out, "web-access");
    assert!(
        builtin.trim_start().starts_with("builtin"),
        "a compiled-in skill says so, having no path to show: {builtin}"
    );
    let user = row(&out, "greet");
    assert!(
        user.trim_start().starts_with("user"),
        "a skill under ~/.agents/skills is the user's own: {user}"
    );
    assert!(
        user.contains("say hello to whoever is there"),
        "and the one line beside it is the skill's own: {user}"
    );
    let repo = row(&out, "review");
    assert!(
        repo.trim_start().starts_with("repo"),
        "a skill under the workspace is the repository's: {repo}"
    );
}

fn column_of(line: &str, description: &str) -> usize {
    let at = line
        .find(description)
        .unwrap_or_else(|| panic!("the row does not say {description:?}: {line}"));
    ratatui::text::Span::raw(&line[..at]).width()
}

#[test]
fn a_name_of_wide_glyphs_leaves_the_column_every_description_starts_in() {
    let ground = Ground::new();
    ground.repo_skill("日本語", "the row that says so");
    ground.repo_skill("review", "read the diff before you commit it");
    let path = ground.machine(PROVES);

    let output = run(ground.command(&path).args(["doctor"]));
    let out = text(&output.stdout);
    a_report_was_made(&output);

    let wide = row(&out, "日本語");
    let ascii = row(&out, "review");
    assert_eq!(
        column_of(wide, "the row that says so"),
        column_of(ascii, "read the diff before you commit it"),
        "a name is padded out to the column the longest one leaves by what it draws, so every \
         description starts in one column: {wide:?} against {ascii:?}"
    );
}

fn shadow<'a>(stdout: &'a str, name: &str) -> &'a str {
    stdout
        .lines()
        .find(|line| line.trim_start().starts_with("shadows") && line.contains(name))
        .unwrap_or_else(|| {
            panic!("doctor never reported `{name}` as shadowing anything:\n{stdout}")
        })
}

#[test]
fn a_shadowed_name_reports_both_sides_and_the_nearer_scope_wins() {
    let ground = Ground::new();
    ground.user_skill("greet", "the user's own hello");
    ground.repo_skill("greet", "the repository's hello");
    let path = ground.machine(PROVES);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    a_report_was_made(&output);

    let winner = row(&out, "greet");
    assert!(
        winner.trim_start().starts_with("repo"),
        "the repository's skill stands nearest, so it wins: {winner}"
    );
    assert!(
        winner.contains("the repository's hello"),
        "and it is described in its own words: {winner}"
    );
    assert!(
        !out.contains("the user's own hello"),
        "the skill that never loads is not described as if it had:\n{out}"
    );

    let lost = ground
        .user_skill_path("greet")
        .canonicalize()
        .expect("the loser is a directory");
    let reported = shadow(&out, "greet");
    assert!(
        reported.contains("repo") && reported.contains("user"),
        "the line names the scope that won and the scope that lost: {reported}"
    );
    assert!(
        reported.contains(&lost.display().to_string()),
        "and the losing skill by the path a person can go and read: {reported}"
    );
}

#[test]
fn a_sandbox_that_will_not_build_is_refused_as_a_run_is_and_exits_three() {
    let ground = Ground::new();
    let path = ground.machine(RESTRICTED);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    let err = text(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(3),
        "a sandbox that will not build is the setup refusal a run exits with: stdout:\n{out}\nstderr:\n{err}"
    );
    assert!(
        err.contains(
            "sindri: cannot create the sandbox: bubblewrap creates an unprivileged sandbox"
        ),
        "the refusal names the check that failed, in the check's own words: {err}"
    );
    assert!(
        err.contains("setting up uid map: Permission denied"),
        "and carries what the check said: {err}"
    );
    assert!(
        err.contains("run with --yolo-unsafe"),
        "and the one thing a person can do about it: {err}"
    );
    assert!(
        out.is_empty(),
        "a run's refusal goes to stderr, and a report was never asked for: {out}"
    );
    assert!(
        kept_sessions(&ground).is_empty(),
        "a launch refused before it held a run leaves no session behind: {:?}",
        kept_sessions(&ground)
    );
}

const RUN_KEY: &str = "sk-ant-a-key-no-refusal-may-draw";

#[test]
fn a_sandbox_refusal_is_the_words_a_run_refuses_in_byte_for_byte() {
    let ground = Ground::new();
    let path = ground.machine(RESTRICTED);

    let doctor = run(ground.command(&path).args(["doctor"]));
    let asked = run(ground
        .command(&path)
        .env("ANTHROPIC_API_KEY", RUN_KEY)
        .args(["-b", "triage this"]));

    assert_eq!(
        doctor.status.code(),
        asked.status.code(),
        "a doctor and a run refused by the same sandbox exit the same: doctor said {:?}, the run said {:?}\ndoctor stderr:\n{}\nrun stderr:\n{}",
        doctor.status.code(),
        asked.status.code(),
        text(&doctor.stderr),
        text(&asked.stderr)
    );
    assert_eq!(
        text(&doctor.stderr),
        text(&asked.stderr),
        "the refusal is the run's own words, byte for byte, and never a report's"
    );
}

#[test]
fn the_proof_is_a_real_bubblewrap_invocation_rather_than_a_version_probe() {
    let ground = Ground::new();
    let log = ground.config.join("argv.log");
    let body = format!(
        "echo \"$@\" >> {}\n\
         if [ \"${{1:-}}\" = --version ]; then\n  \
           echo 'bubblewrap 0.12.0 (stand-in)'\n  exit 0\nfi\n\
         exit 0",
        log.display()
    );
    let path = ground.machine(&body);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "stdout:\n{out}");
    assert!(
        out.contains("sandbox proved (3 checks)"),
        "the report says what was proved, check by check:\n{out}"
    );

    let seen = std::fs::read_to_string(&log).expect("the stand-in was handed an argv");
    let invocations: Vec<&str> = seen.lines().collect();
    assert!(
        invocations.contains(&"--version"),
        "one call asks the version, which is the check that it runs: {invocations:?}"
    );
    let sandbox: Vec<&&str> = invocations
        .iter()
        .filter(|args| args.contains("--ro-bind") && args.ends_with("true"))
        .collect();
    assert_eq!(
        sandbox.len(),
        1,
        "and one builds the sandbox the boundary describes: {invocations:?}"
    );
    assert!(
        sandbox[0].contains("--die-with-parent") && sandbox[0].contains("--bind"),
        "the argv is the one a command is run with, writable set and all: {}",
        sandbox[0]
    );
    assert!(
        sandbox[0].ends_with("true"),
        "and the command inside it is the smallest thing that proves it starts: {}",
        sandbox[0]
    );
    let helpers = invocations
        .iter()
        .find(|args| args.contains("for helper in"))
        .expect("helper availability is probed inside the sandbox");
    assert!(
        helpers.contains("--clearenv")
            && helpers.contains("--setenv PATH /usr/local/bin:/usr/bin:/bin")
    );
    assert!(helpers.contains("git python3 jq yq awk sed rg grep"));
    assert!(
        kept_sessions(&ground).is_empty(),
        "the temp the proof borrowed went with the session it borrowed it from: {:?}",
        kept_sessions(&ground)
    );
}

#[test]
fn a_report_that_was_made_leaves_no_session_behind() {
    let ground = Ground::new();
    let path = ground.machine(PROVES);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    let err = text(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "the report is whole over a sandbox this machine proved: stdout:\n{out}\nstderr:\n{err}"
    );
    assert!(out.contains("sindri doctor"), "a report was made:\n{out}");
    assert!(
        kept_sessions(&ground).is_empty(),
        "a diagnostic records no run, so no session is left for a reader: {:?}",
        kept_sessions(&ground)
    );
}

#[test]
fn a_skill_file_that_will_not_parse_is_reported_where_it_lies() {
    let ground = Ground::new();
    let broken = ground.broken_repo_skill("nameless");
    ground.repo_skill("review", "read the diff before you commit it");
    let path = ground.machine(PROVES);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    a_report_was_made(&output);
    assert!(
        out.contains(&format!(
            "{}:1",
            broken.canonicalize().unwrap_or(broken).display()
        )),
        "the file it is in, and the line to open it at:\n{out}"
    );
    assert!(
        out.contains("no frontmatter"),
        "and what is wrong with it, in the words a person would use:\n{out}"
    );
    assert!(
        row(&out, "review").trim_start().starts_with("repo"),
        "while the skill beside it still loads, which is the point of a diagnostic:\n{out}"
    );
}

#[test]
fn a_builtin_shadowed_by_a_nearer_scope_is_named_by_the_scope_alone() {
    let ground = Ground::new();
    ground.repo_skill("web-access", "the repository's own way with a subject");
    let path = ground.machine(PROVES);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    a_report_was_made(&output);
    assert!(
        row(&out, "web-access").trim_start().starts_with("repo"),
        "a repository skill may take a compiled-in name:\n{out}"
    );
    let reported = shadow(&out, "web-access");
    assert!(
        reported.trim_end().ends_with("repo wins over builtin"),
        "a builtin has no path to name, so its scope word is the whole of it: {reported}"
    );
}

#[test]
fn an_unsafe_run_is_told_so_and_has_no_sandbox_to_prove() {
    let ground = Ground::new();
    let empty = ground.config.join("no-bwrap");
    std::fs::create_dir_all(&empty).expect("an empty machine directory");

    let output = run(ground
        .command(&empty.display().to_string())
        .args(["--yolo-unsafe", "doctor"]));

    let out = text(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(0),
        "there is nothing to prove and nothing to fail: stdout:\n{out}"
    );
    assert!(
        out.contains("enforcement   unsafe"),
        "the report says how the run would be confined, in the two-valued words:\n{out}"
    );
    assert!(
        out.contains("network       shared"),
        "and the network beside it is the machine's own, since an unsafe run confines none of it:\n{out}"
    );
    assert!(
        out.contains("sandbox not proved: this run asked for no sandbox"),
        "and claims no proof it did not make:\n{out}"
    );
}

#[test]
fn a_report_states_the_network_directly_after_its_enforcement() {
    let ground = Ground::new();
    std::fs::write(
        ground.config.join("sindri").join("config.toml"),
        "provider = \"anthropic\"\nmodel = \"claude-sonnet-4-5\"\nnetwork_isolation = true\n",
    )
    .expect("a config asking for isolation");
    let path = ground.machine(PROVES);

    let output = run(ground.command(&path).args(["doctor"]));

    let out = text(&output.stdout);
    a_report_was_made(&output);
    let lines: Vec<&str> = out.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.starts_with("enforcement"))
        .unwrap_or_else(|| panic!("a report names enforcement before any network:\n{out}"));
    assert_eq!(
        lines[at + 1],
        "network       isolated",
        "the network fact sits directly under the enforcement fact:\n{out}"
    );
}

#[test]
fn doctor_reports_recommended_helpers_without_requiring_them() {
    let ground = Ground::new();
    let output = run(ground
        .command("/usr/bin:/bin")
        .args(["--yolo-unsafe", "doctor"]));
    assert!(output.status.success(), "{}", text(&output.stderr));
    let out = text(&output.stdout);
    assert!(out.contains("recommended helpers (execution environment)"));
    assert!(out.contains("Available recommended helpers on the execution PATH:"));
    for name in sindri_core::helpers::RECOMMENDED {
        assert!(
            out.contains(name),
            "helper {name} absent from report: {out}"
        );
    }
}
