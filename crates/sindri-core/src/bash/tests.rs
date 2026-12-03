use tempfile::TempDir;

use super::*;
use crate::config::Config;
use crate::policy::Network;

struct Ground {
    _root: TempDir,
    path: PathBuf,
}

impl Ground {
    fn new() -> Ground {
        let root = tempfile::tempdir().expect("a temp ground");
        let path = std::fs::canonicalize(root.path()).expect("the ground resolves");
        Ground { _root: root, path }
    }

    fn directory(&self, name: &str) -> PathBuf {
        let directory = self.path.join(name);
        std::fs::create_dir_all(&directory).expect("the directory");
        std::fs::canonicalize(&directory).expect("the directory resolves")
    }
}

fn boundary(ground: &Ground, extra: &[&str], enforcement: Enforcement) -> Boundary {
    let workspace = ground.directory("workspace");
    let config = Config {
        extra_writable_paths: Some(
            extra
                .iter()
                .map(|name| ground.directory(name))
                .collect::<Vec<PathBuf>>(),
        ),
        ..Config::default()
    };
    Boundary::from_config(&config, &workspace, enforcement).expect("the boundary holds")
}

const TEMP: &str = "/run/sindri/7f3c/tmp";

#[test]
fn the_sandbox_argv_is_the_boundary_and_nothing_else() {
    let ground = Ground::new();
    let boundary = boundary(&ground, &["zdata", "adata"], Enforcement::Bubblewrap);
    let workspace = ground.path.join("workspace");
    let adata = ground.path.join("adata");
    let zdata = ground.path.join("zdata");

    let argv = invocation(&boundary, Path::new(TEMP), "echo hi")
        .expect("the boundary renders an argv")
        .argv();

    let expected: Vec<String> = vec![
        "bwrap",
        "--unshare-all",
        "--share-net",
        "--die-with-parent",
        "--new-session",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--bind",
        &adata.display().to_string(),
        &adata.display().to_string(),
        "--bind",
        &workspace.display().to_string(),
        &workspace.display().to_string(),
        "--bind",
        &zdata.display().to_string(),
        &zdata.display().to_string(),
        "--bind",
        TEMP,
        TEMP,
        "--clearenv",
        "--setenv",
        "TMPDIR",
        TEMP,
        "--setenv",
        "PATH",
        "/usr/local/bin:/usr/bin:/bin",
        "--",
        "/bin/bash",
        "-c",
        "echo hi",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    assert_eq!(argv, expected);
}

fn isolated_boundary(ground: &Ground, extra: &[&str]) -> Boundary {
    let workspace = ground.directory("workspace");
    let config = Config {
        extra_writable_paths: Some(
            extra
                .iter()
                .map(|name| ground.directory(name))
                .collect::<Vec<PathBuf>>(),
        ),
        network_isolation: Some(true),
        ..Config::default()
    };
    Boundary::from_config(&config, &workspace, Enforcement::Bubblewrap).expect("the boundary holds")
}

#[test]
fn an_isolated_boundary_commands_no_network() {
    let ground = Ground::new();
    let isolated = isolated_boundary(&ground, &["adata"]);
    let shared = boundary(&ground, &["adata"], Enforcement::Bubblewrap);
    assert_eq!(isolated.network(), Network::Isolated);
    assert_eq!(shared.network(), Network::Shared);

    let shared_argv = invocation(&shared, Path::new(TEMP), "echo hi")
        .expect("the boundary renders an argv")
        .argv();
    let mut expected = shared_argv.clone();
    let at = expected
        .iter()
        .position(|arg| arg == "--share-net")
        .expect("a shared boundary shares the host's network");
    expected.remove(at);

    assert_eq!(
        invocation(&isolated, Path::new(TEMP), "echo hi")
            .expect("the boundary renders an argv")
            .argv(),
        expected,
        "isolation is the removal of the share flag and nothing else"
    );
}

#[test]
fn an_unsafe_boundary_is_never_isolated() {
    let ground = Ground::new();
    let workspace = ground.directory("workspace");
    let config = Config {
        network_isolation: Some(true),
        ..Config::default()
    };

    let boundary = Boundary::from_config(&config, &workspace, Enforcement::Unsafe)
        .expect("the boundary holds");

    assert_eq!(
        boundary.network(),
        Network::Shared,
        "an unsafe launch claims no network that is not confined"
    );
    assert_eq!(
        invocation(&boundary, Path::new(TEMP), "echo hi")
            .expect("the boundary renders an argv")
            .argv(),
        vec!["/bin/bash", "-c", "echo hi"]
    );
}

#[test]
fn the_description_names_the_missing_network_and_nothing_that_still_reaches() {
    let ground = Ground::new();
    let isolated = isolated_boundary(&ground, &[]);
    let shared = boundary(&ground, &[], Enforcement::Bubblewrap);

    let description = isolated
        .description()
        .replace(&ground.path.display().to_string(), "<fixture-root>");
    assert!(
        description.contains(
            "Commands run with no network: no route out, no name resolved, only a loopback \
             nothing answers on."
        ),
        "the model is told commands have no network: {description}"
    );
    for reach in ["ssh", "open", "agent", "socket", "wire", "unix"] {
        assert!(
            !description.contains(reach),
            "the description names no way out, and it names `{reach}`: {description}"
        );
    }
    assert!(
        !shared.description().contains("no network"),
        "a shared boundary says nothing about the network: {}",
        shared.description()
    );
}

#[test]
fn the_unsafe_argv_is_the_shell_alone() {
    let ground = Ground::new();
    let boundary = boundary(&ground, &["adata"], Enforcement::Unsafe);

    let argv = invocation(&boundary, Path::new(TEMP), "echo hi")
        .expect("the boundary renders an argv")
        .argv();

    assert_eq!(argv, vec!["/bin/bash", "-c", "echo hi"]);
}

#[test]
fn a_relative_session_temp_is_a_usage_error() {
    let ground = Ground::new();
    let boundary = boundary(&ground, &[], Enforcement::Bubblewrap);

    let error = invocation(&boundary, Path::new("relative/tmp"), "echo hi")
        .expect_err("a relative temp names no directory a sandbox could mount");

    assert_eq!(
        error.exit_code(),
        2,
        "a bad call is a usage error, not a best effort"
    );
    assert!(
        error.to_string().contains("relative/tmp"),
        "the refusal names the path to fix: {error}"
    );
}

#[test]
fn an_invalid_writable_set_is_a_usage_error_not_a_best_effort() {
    let ground = Ground::new();
    let workspace = ground.directory("workspace");
    let data = ground.directory("data");
    let inner = data.join("inner");
    std::fs::create_dir_all(&inner).expect("the inner directory");
    let (data_name, inner_name) = (data.display().to_string(), inner.display().to_string());

    let broken: Vec<(&str, Vec<PathBuf>, &str)> = vec![
        ("duplicate", vec![data.clone(), data.clone()], &data_name),
        ("nested", vec![data.clone(), inner.clone()], &inner_name),
        ("root", vec![PathBuf::from("/")], "/"),
        ("relative", vec![PathBuf::from("data")], "data"),
    ];

    for (shape, paths, named) in broken {
        let config = Config {
            extra_writable_paths: Some(paths),
            ..Config::default()
        };
        let refused = Boundary::from_config(&config, &workspace, Enforcement::Bubblewrap)
            .expect_err(&format!("a {shape} writable set must be refused"));
        let error = BashError::from(refused);

        assert_eq!(
            error.exit_code(),
            2,
            "a {shape} writable set is a usage error, not a best effort"
        );
        assert!(
            error.to_string().contains(named),
            "the {shape} refusal names the path that broke it: {error}"
        );
    }
}

#[test]
fn the_sandbox_mounts_the_staged_ssh_config_over_the_hosts_drop_ins() {
    let ground = Ground::new();
    let workspace = ground.directory("workspace");
    let staged = ground.directory("ssh_config.d");
    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Bubblewrap)
        .expect("the boundary holds")
        .with_ssh_config(Some(staged.clone()));

    let argv = invocation(&boundary, Path::new(TEMP), "ssh host")
        .expect("the boundary renders an argv")
        .argv();

    let staged = staged.display().to_string();
    assert!(
        argv.windows(3)
            .any(|three| three == ["--ro-bind", &staged, SYSTEM_SSH_CONFIG_D]),
        "the staged drop-ins are read-only and stand where ssh reads them: {argv:?}"
    );
}

#[test]
fn the_sandbox_binds_the_record_of_hosts_an_agent_writes() {
    let ground = Ground::new();
    let workspace = ground.directory("workspace");
    let hosts = ground.directory("ssh").join("known_hosts");
    std::fs::write(&hosts, "192.168.50.21 ssh-ed25519 AAAA\n").expect("a record of hosts");
    let boundary = Boundary::from_config(&Config::default(), &workspace, Enforcement::Bubblewrap)
        .expect("the boundary holds")
        .with_known_hosts(Some(hosts.clone()));

    let argv = invocation(&boundary, Path::new(TEMP), "ssh -F /dev/null host")
        .expect("the boundary renders an argv")
        .argv();

    let hosts = hosts.display().to_string();
    assert!(
        argv.windows(3)
            .any(|three| three == ["--bind", &hosts, &hosts]),
        "the record of hosts is bound where the agent will write it: {argv:?}"
    );
    assert!(
        argv.windows(3).any(|three| three
            == [
                "--bind",
                &workspace.display().to_string(),
                &workspace.display().to_string()
            ]),
        "and the workspace it stands beside is unchanged: {argv:?}"
    );
}
