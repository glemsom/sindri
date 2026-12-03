use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use sindri_core::bash;
use sindri_core::config::Config;
use sindri_core::policy::{
    Boundary, BoundaryError, Enforcement, MAX_TIMEOUT_SECONDS, Network, WritableSet,
    agent_known_hosts, agent_ssh_config,
};
use tempfile::TempDir;

fn environment(vars: &[(&str, &str)]) -> BTreeMap<String, String> {
    vars.iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

fn config_home(text: &str) -> TempDir {
    let home = tempfile::tempdir().expect("a temp dir");
    let directory = home.path().join("sindri");
    std::fs::create_dir_all(&directory).expect("the sindri directory");
    std::fs::write(directory.join("config.toml"), text).expect("the config file");
    home
}

fn resolved(home: &Path, vars: &[(&str, &str)], flags: Config) -> Config {
    let mut environment = environment(vars);
    environment.insert(String::from("XDG_CONFIG_HOME"), home.display().to_string());
    Config::resolve(&environment, flags).expect("the config resolves")
}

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

    fn workspace(&self) -> PathBuf {
        self.directory("workspace")
    }
}

fn boundary(config: &Config, workspace: &Path, enforcement: Enforcement) -> Boundary {
    Boundary::from_config(config, workspace, enforcement).expect("the boundary holds")
}

#[test]
fn the_description_names_every_writable_path_the_timeout_and_the_budgets() {
    let ground = Ground::new();
    let data = ground.directory("data");
    let workspace = ground.workspace();
    let home = config_home(&format!(
        "extra_writable_paths = [\"{}\"]\n",
        data.display()
    ));
    let boundary = boundary(
        &resolved(home.path(), &[], Config::default()),
        &workspace,
        Enforcement::Bubblewrap,
    );

    let paths = format!("  {}\n  {}", data.display(), workspace.display());
    let expected = format!(
        "Run commands sequentially in one launch-owned persistent Bash. The initial directory is the workspace; cd, variables, functions, options, traps and redirects persist across calls and prompts. Use native `&`, `$!`, `jobs`, `kill` and `wait`; name the job or pid, because a bare `wait` blocks on every job including services from earlier calls; redirect background logs to files. After background work starts, shared output is labelled unassigned asynchronous shell output, not attributed to the current command; exit status still belongs to the submitted command. This is a scripting shell, not a terminal. Shell death is permanent for this launch.\n\n\
         Commands run in unprivileged bubblewrap: the filesystem is read-only except the writable paths below.\n\n\
         {paths}\n\n\
         The per-call timeout is 120s; timeout interrupts foreground work as `timed_out`, never promotion. Cancellation interrupts foreground work too; a healthy shell and earlier background work survive where recovery is safe, otherwise shell loss is explicit.\n\
         The run's budgets are 3600000ms of command wall clock and 8388608 bytes of command output. Active foreground/background wall time counts once, including between prompts; idle Bash is free. All captured bytes count once, including between calls and discarded overflow. Budget exhaustion terminates launch-owned work."
    );

    assert_eq!(boundary.description(), expected);
}

#[test]
fn the_configured_limits_are_the_ones_the_description_names() {
    let ground = Ground::new();
    let workspace = ground.workspace();
    let home =
        config_home("timeout = 300\ncommand_budget_ms = 60000\noutput_budget_bytes = 1024\n");
    let boundary = boundary(
        &resolved(home.path(), &[], Config::default()),
        &workspace,
        Enforcement::Bubblewrap,
    );

    let description = boundary.description();

    assert!(
        description.contains("300s")
            && description.contains("60000ms")
            && description.contains("1024 bytes"),
        "the description is the policy in force, not the defaults: {description}"
    );
    assert!(
        !description.contains("120s"),
        "a configured timeout must not be rendered as the default: {description}"
    );
}

#[test]
fn the_description_is_byte_identical_every_time_it_is_rendered() {
    let ground = Ground::new();
    let data = ground.directory("data");
    let workspace = ground.workspace();
    let home = config_home(&format!(
        "extra_writable_paths = [\"{}\"]\n",
        data.display()
    ));
    let config = resolved(home.path(), &[], Config::default());

    let once = boundary(&config, &workspace, Enforcement::Bubblewrap);
    let twice = boundary(&config, &workspace, Enforcement::Bubblewrap);

    assert_eq!(
        once.description().as_bytes(),
        once.description().as_bytes(),
        "one boundary renders one string, however often it is asked"
    );
    assert_eq!(
        once.description().as_bytes(),
        twice.description().as_bytes(),
        "two runs of one policy render one string, byte for byte"
    );
}

#[test]
fn the_same_boundary_reached_by_file_environment_or_flags_renders_identical_bytes() {
    let ground = Ground::new();
    let data = ground.directory("data");
    let logs = ground.directory("logs");
    let workspace = ground.workspace();
    let (data, logs) = (data.display().to_string(), logs.display().to_string());

    let through_file = boundary(
        &resolved(
            config_home(&format!(
                "extra_writable_paths = [\"{data}\", \"{logs}\"]\n"
            ))
            .path(),
            &[],
            Config::default(),
        ),
        &workspace,
        Enforcement::Bubblewrap,
    );

    let through_environment = boundary(
        &resolved(
            config_home("").path(),
            &[("SINDRI_EXTRA_WRITABLE_PATHS", &format!("{logs}:{data}"))],
            Config::default(),
        ),
        &workspace,
        Enforcement::Bubblewrap,
    );

    let through_flags = boundary(
        &resolved(
            config_home("").path(),
            &[],
            Config {
                extra_writable_paths: Some(vec![PathBuf::from(&data), PathBuf::from(&logs)]),
                ..Config::default()
            },
        ),
        &workspace,
        Enforcement::Bubblewrap,
    );

    assert_eq!(through_file, through_environment);
    assert_eq!(through_file, through_flags);
    assert_eq!(
        through_file.description().as_bytes(),
        through_environment.description().as_bytes(),
        "a boundary reached through the environment renders the file's bytes"
    );
    assert_eq!(
        through_file.description().as_bytes(),
        through_flags.description().as_bytes(),
        "a boundary reached through flags renders the file's bytes"
    );
}

fn argv(boundary: &Boundary, temp: &Path) -> Vec<String> {
    bash::invocation(boundary, temp, "curl example.com")
        .expect("a confined boundary builds an invocation")
        .argv()
}

#[test]
fn the_environment_that_asks_for_isolation_makes_commands_run_with_no_network() {
    let ground = Ground::new();
    let workspace = ground.workspace();
    let temp = ground.directory("tmp");

    let boundary = boundary(
        &resolved(
            config_home("").path(),
            &[("SINDRI_NETWORK_ISOLATION", "true")],
            Config::default(),
        ),
        &workspace,
        Enforcement::Bubblewrap,
    );

    assert_eq!(
        boundary.network(),
        Network::Isolated,
        "a launch asked for isolation through the environment is isolated"
    );
    let argv = argv(&boundary, &temp);
    assert!(
        !argv.iter().any(|arg| arg == "--share-net"),
        "and the argv it runs commands with shares no network back: {argv:?}"
    );
}

#[test]
fn an_unset_setting_and_an_off_setting_are_one_and_the_same_run() {
    let ground = Ground::new();
    let workspace = ground.workspace();
    let temp = ground.directory("tmp");

    let unset = boundary(
        &resolved(config_home("").path(), &[], Config::default()),
        &workspace,
        Enforcement::Bubblewrap,
    );
    let off = boundary(
        &resolved(
            config_home("").path(),
            &[],
            Config {
                network_isolation: Some(false),
                ..Config::default()
            },
        ),
        &workspace,
        Enforcement::Bubblewrap,
    );

    assert_eq!(unset, off);
    assert_eq!(
        unset.network(),
        Network::Shared,
        "the default run keeps the machine's network"
    );
    assert_eq!(
        argv(&unset, &temp),
        argv(&off, &temp),
        "and an off setting asks for exactly the argv an unset one does"
    );
}

#[test]
fn the_record_stores_the_description_the_model_was_given() {
    let ground = Ground::new();
    let data = ground.directory("data");
    let workspace = ground.workspace();
    let home = config_home(&format!(
        "extra_writable_paths = [\"{}\"]\n",
        data.display()
    ));
    let boundary = boundary(
        &resolved(home.path(), &[], Config::default()),
        &workspace,
        Enforcement::Bubblewrap,
    );

    let record = boundary.record_policy();
    let json = serde_json::to_value(&record).expect("the record serialises");

    assert_eq!(
        record.description.as_bytes(),
        boundary.description().as_bytes(),
        "the record's policy block holds the bytes the model was given"
    );
    assert_eq!(
        json["description"],
        serde_json::Value::from(boundary.description()),
        "and it holds them through a serialise, which is how #18 writes them"
    );
    assert_eq!(json["enforcement"], serde_json::Value::from("bubblewrap"));
    assert_eq!(
        json["writable"],
        serde_json::json!([data.display().to_string(), workspace.display().to_string()])
    );
    assert_eq!(json["timeout_seconds"], serde_json::Value::from(120));
    assert_eq!(
        json["command_budget_ms"],
        serde_json::Value::from(3_600_000u64)
    );
    assert_eq!(
        json["output_budget_bytes"],
        serde_json::Value::from(8_388_608u64)
    );
}

#[test]
fn enforcement_is_two_values_each_with_the_words_its_surfaces_use() {
    for (enforcement, word, rail) in [
        (Enforcement::Bubblewrap, "bubblewrap", "bwrap"),
        (Enforcement::Unsafe, "unsafe", "unsafe"),
    ] {
        assert_eq!(enforcement.word(), word);
        assert_eq!(enforcement.to_string(), word);
        assert_eq!(enforcement.rail_label(), rail);
        assert_eq!(
            serde_json::to_value(enforcement).expect("the enforcement serialises"),
            serde_json::Value::from(word),
            "the record and the JSON use the spec's word"
        );
    }
}

#[test]
fn unsafe_is_reachable_by_invocation_only_and_says_so() {
    let ground = Ground::new();
    let workspace = ground.workspace();

    assert!(
        !Config::SCHEMA
            .iter()
            .any(|field| field.name.contains("yolo")),
        "the escape hatch cannot be persisted, so it is not a key"
    );

    let home = config_home("yolo_unsafe = true\n");
    let mut environment = environment(&[]);
    environment.insert(
        String::from("XDG_CONFIG_HOME"),
        home.path().display().to_string(),
    );
    assert!(
        Config::resolve(&environment, Config::default()).is_err(),
        "a file cannot grant the escape hatch"
    );

    let nothing = resolved(
        config_home("").path(),
        &[("SINDRI_YOLO_UNSAFE", "true")],
        Config::default(),
    );
    assert_eq!(
        nothing,
        Config::default(),
        "no variable can grant the escape hatch"
    );

    let boundary = boundary(&nothing, &workspace, Enforcement::Unsafe);
    let description = boundary.description();

    assert!(
        description.contains("Unsafe"),
        "an unsafe run says so to the model: {description}"
    );
    assert!(
        !description.contains("read-only"),
        "an unsafe run must not claim a confinement it does not have: {description}"
    );
    assert_eq!(
        boundary.record_policy().enforcement.word(),
        "unsafe",
        "the record says unsafe too"
    );
    assert_eq!(boundary.enforcement().rail_label(), "unsafe");
}

#[test]
fn a_relative_path_is_refused_naming_it() {
    let error: BoundaryError =
        WritableSet::new(["relative/data"]).expect_err("a relative path grants nothing");

    assert_eq!(
        error.to_string(),
        "writable path relative/data is not absolute"
    );
}

#[test]
fn the_root_directory_is_refused_naming_it() {
    let error = WritableSet::new(["/"]).expect_err("the root grants every path");

    assert!(
        error.to_string().contains("is the root directory"),
        "it says: {error}"
    );
}

#[test]
fn a_path_that_is_not_there_is_refused_naming_it() {
    let ground = Ground::new();
    let missing = ground.path.join("missing");

    let error =
        WritableSet::new([&missing]).expect_err("a directory that is not there grants nothing");

    assert!(
        error.to_string().contains(&missing.display().to_string()),
        "it names the path: {error}"
    );
}

#[test]
fn two_spellings_of_one_directory_are_one_directory_and_are_refused() {
    let ground = Ground::new();
    let data = ground.directory("data");
    let doubled = data.join("..").join("data");

    for spelling in [data.join("."), doubled] {
        let error =
            WritableSet::new([&data, &spelling]).expect_err("one directory twice is not a set");
        assert!(
            error.to_string().contains(&data.display().to_string())
                && error.to_string().contains("appears twice"),
            "it names the path that appeared twice: {error}"
        );
    }

    let link = ground.path.join("alias");
    std::os::unix::fs::symlink(&data, &link).expect("a symlink to the same directory");
    let error = WritableSet::new([&data, &link]).expect_err("a symlink is the same directory");
    assert!(
        error.to_string().contains("appears twice"),
        "a symlink spelling is resolved, not taken as a second path: {error}"
    );
}

#[test]
fn a_path_nested_inside_another_is_refused_naming_both() {
    let ground = Ground::new();
    let data = ground.directory("data");
    let cache = ground.directory("data/cache");

    for paths in [[&data, &cache], [&cache, &data]] {
        let error = WritableSet::new(paths).expect_err("a nested path grants nothing new");
        let message = error.to_string();
        assert!(
            message.contains(&cache.display().to_string())
                && message.contains(&data.display().to_string())
                && message.contains("is inside"),
            "it names the nested path and the one containing it: {message}"
        );
    }
}

#[test]
fn the_writable_set_holds_one_sorted_order_whatever_order_it_was_given_in() {
    let ground = Ground::new();
    let data = ground.directory("data");
    let logs = ground.directory("logs");

    let forwards = WritableSet::new([&data, &logs]).expect("two sibling directories");
    let backwards = WritableSet::new([&logs, &data]).expect("the same two, named the other way");

    assert_eq!(forwards, backwards);
    assert_eq!(forwards.paths(), [data, logs]);
}

#[test]
fn a_timeout_above_the_ceiling_is_refused_naming_the_limit() {
    assert_eq!(MAX_TIMEOUT_SECONDS, 3_600, "the ceiling is 3600s");

    let ground = Ground::new();
    let workspace = ground.workspace();
    let home = config_home("timeout = 3601\n");

    let error = Boundary::from_config(
        &resolved(home.path(), &[], Config::default()),
        &workspace,
        Enforcement::Bubblewrap,
    )
    .expect_err("a timeout above the ceiling is refused, not clamped");

    assert!(
        error.to_string().contains("3601") && error.to_string().contains("3600"),
        "it names the timeout and the ceiling: {error}"
    );
}

fn known_hosts(home: &Path) -> PathBuf {
    let directory = home.join(".ssh");
    std::fs::create_dir_all(&directory).expect("an ssh directory");
    let path = directory.join("known_hosts");
    std::fs::write(&path, "192.168.50.21 ssh-ed25519 AAAA\n").expect("a record of hosts");
    std::fs::canonicalize(&path).expect("the record resolves")
}

#[test]
fn a_run_that_forwards_an_agent_may_write_the_record_of_hosts() {
    let ground = Ground::new();
    let workspace = ground.workspace();
    let home = tempfile::tempdir().expect("a temp home");
    let hosts = known_hosts(home.path());
    let config = Config {
        ssh_agent: Some(true),
        ..Config::default()
    };
    let vars = environment(&[("HOME", &home.path().display().to_string())]);

    let granted = agent_known_hosts(&config, &vars).expect("the record of hosts is granted");
    let boundary =
        boundary(&config, &workspace, Enforcement::Bubblewrap).with_known_hosts(Some(granted));

    assert_eq!(
        boundary.granted(),
        vec![workspace.as_path(), hosts.as_path()],
        "the declared set stands, and the record of hosts joins it"
    );
    assert_eq!(
        boundary.record_policy().writable,
        vec![workspace.display().to_string(), hosts.display().to_string()],
        "and the record of what the run may write says so"
    );
    assert!(
        boundary
            .description()
            .contains(&hosts.display().to_string()),
        "as does what the model is told: {}",
        boundary.description()
    );
}

#[test]
fn a_run_that_names_no_agent_grants_no_record_of_hosts() {
    let ground = Ground::new();
    let workspace = ground.workspace();
    let home = tempfile::tempdir().expect("a temp home");
    known_hosts(home.path());
    let vars = environment(&[("HOME", &home.path().display().to_string())]);

    for config in [
        Config::default(),
        Config {
            ssh_agent: Some(false),
            ..Config::default()
        },
    ] {
        assert!(
            agent_known_hosts(&config, &vars).is_none(),
            "a run that did not ask for an agent is granted nothing for one"
        );
        assert_eq!(
            boundary(&config, &workspace, Enforcement::Bubblewrap).granted(),
            vec![workspace.as_path()],
            "and its boundary names only what the reader allowed"
        );
    }
}

#[test]
fn a_run_that_asks_for_an_agent_with_no_record_of_hosts_yet_is_granted_none() {
    let home = tempfile::tempdir().expect("a temp home");
    std::fs::create_dir_all(home.path().join(".ssh")).expect("an ssh directory");
    let config = Config {
        ssh_agent: Some(true),
        ..Config::default()
    };
    let vars = environment(&[("HOME", &home.path().display().to_string())]);

    assert!(
        agent_known_hosts(&config, &vars).is_none(),
        "there is no file to write yet, and a boundary creates none"
    );
    assert!(
        agent_known_hosts(&config, &environment(&[])).is_none(),
        "a launch without a home has nowhere to look"
    );
}

fn drop_ins(names: &[(&str, &str, u32)]) -> TempDir {
    let directory = tempfile::tempdir().expect("a temp drop-in directory");
    for (name, text, mode) in names {
        let path = directory.path().join(name);
        std::fs::write(&path, text).expect("a drop-in");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(*mode))
            .expect("the mode the host gave it");
    }
    directory
}

fn staged_mode(path: &Path) -> u32 {
    std::fs::metadata(path)
        .expect("the staged copy")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn a_run_that_forwards_an_agent_reads_its_own_copy_of_the_ssh_drop_ins() {
    let temp = tempfile::tempdir().expect("a temp");
    let host = drop_ins(&[
        ("20-systemd-ssh-proxy.conf", "Host .host\n", 0o644),
        ("30-corp.conf", "Host corp\n", 0o660),
        ("README", "not a config\n", 0o644),
    ]);
    let config = Config {
        ssh_agent: Some(true),
        ..Config::default()
    };

    let staged =
        agent_ssh_config(&config, host.path(), temp.path()).expect("the drop-ins are staged");

    assert!(
        staged.starts_with(temp.path()),
        "the copy lands in the run's own temp"
    );
    for (name, text) in [
        ("20-systemd-ssh-proxy.conf", "Host .host\n"),
        ("30-corp.conf", "Host corp\n"),
    ] {
        let copy = staged.join(name);
        assert_eq!(
            std::fs::read_to_string(&copy).expect("the staged copy"),
            text,
            "{name} is copied whole, so the drop-in ssh reads is the drop-in the host ships"
        );
        assert_eq!(
            staged_mode(&copy),
            0o644,
            "{name} is readable by the user and writable by nobody"
        );
    }
    assert!(
        !staged.join("README").exists(),
        "only what ssh's own include glob would read is copied"
    );
}

#[test]
fn a_run_that_names_no_agent_stages_no_ssh_config() {
    let temp = tempfile::tempdir().expect("a temp");
    let host = drop_ins(&[("20-systemd-ssh-proxy.conf", "Host .host\n", 0o644)]);

    for config in [
        Config::default(),
        Config {
            ssh_agent: Some(false),
            ..Config::default()
        },
    ] {
        assert!(
            agent_ssh_config(&config, host.path(), temp.path()).is_none(),
            "a run that did not ask for an agent is handed no config for one"
        );
    }
}

#[test]
fn a_run_whose_host_ships_no_ssh_drop_ins_stages_nothing() {
    let temp = tempfile::tempdir().expect("a temp");
    let empty = tempfile::tempdir().expect("an empty drop-in directory");
    let config = Config {
        ssh_agent: Some(true),
        ..Config::default()
    };

    assert!(agent_ssh_config(&config, empty.path(), temp.path()).is_none());
    assert!(
        agent_ssh_config(&config, &empty.path().join("absent"), temp.path()).is_none(),
        "a host without the directory has nothing to replace"
    );
}

#[test]
fn command_guidance_explains_interruption_and_native_background_charging() {
    let ground = Ground::new();
    let boundary = boundary(&Config::default(), &ground.path, Enforcement::Unsafe);
    let description = boundary.description();
    for fact in [
        "earlier background work",
        "idle Bash is free",
        "captured bytes count once",
    ] {
        assert!(description.contains(fact), "{description}");
    }
}
