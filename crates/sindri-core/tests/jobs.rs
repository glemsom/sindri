use std::time::{Duration, Instant};

use sindri_core::config::Config;
use sindri_core::policy::{Boundary, Enforcement};
use sindri_core::run::{Call, Executor, Loaded, Shell};
use sindri_core::skills::Catalog;
use sindri_core::turn::Exit;

#[test]
fn a_long_call_is_promoted_without_replaying_its_streams_and_dies_with_its_launch() {
    const CHILD: &str = "SINDRI_PROMOTION_TEST";
    if std::env::var_os(CHILD).is_none() {
        let root = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "a_long_call_is_promoted_without_replaying_its_streams_and_dies_with_its_launch",
                "--nocapture",
            ])
            .env(CHILD, root.path())
            .status()
            .unwrap();
        assert!(status.success());
        let pid = std::fs::read_to_string(root.path().join("jobs/1/pid")).unwrap();
        assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists());
        return;
    }
    let root = std::path::PathBuf::from(std::env::var_os(CHILD).unwrap());
    let config = Config {
        timeout: Some(1),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, &root, Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, &root, Catalog::default())
        .jobs(root.join("jobs"))
        .unwrap();
    let command = "printf secret-out; printf secret-err >&2; sleep 30";
    let started = Instant::now();
    let result = shell
        .execute(
            &Call::new(
                "1",
                "bash",
                serde_json::json!({"command":command}).to_string(),
            ),
            &Loaded::default(),
        )
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(result.exit, Exit::Promoted);
    assert_eq!(result.exit.word(), "promoted");
    assert!(!result.exit.is_ok());
    assert!(result.text.contains("not finished"));
    assert!(
        result
            .text
            .contains(&root.join("jobs/1").display().to_string())
    );
    assert!(result.text.contains("20 bytes"));
    assert_eq!(result.bytes, 20);
    assert!(result.text.contains("secret-out"));
    let job = root.join("jobs/1");
    assert_eq!(std::fs::read_to_string(job.join("cmd")).unwrap(), command);
    assert_eq!(std::fs::read(job.join("out")).unwrap(), b"secret-out");
    assert_eq!(std::fs::read(job.join("err")).unwrap(), b"secret-err");
    assert!(!job.join("status").exists());
    let pid: i32 = std::fs::read_to_string(job.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, 0);
    assert_eq!(
        std::fs::read_to_string(job.join("pgid")).unwrap(),
        pid.to_string()
    );
    drop(shell);
}

#[test]
fn promoted_streams_stop_growing_at_the_cap_but_keep_draining() {
    let root = tempfile::tempdir().unwrap();
    let config = Config {
        timeout: Some(1),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let command = "sleep 2; head -c 5000000 /dev/zero; head -c 5000000 /dev/zero >&2; touch \"$TMPDIR/drained\"; sleep 30";
    // Unsafe commands inherit the host environment, so use a literal granted path for the marker.
    let command = command.replace(
        "$TMPDIR/drained",
        &root.path().join("drained").display().to_string(),
    );
    let result = shell
        .execute(
            &Call::new(
                "1",
                "bash",
                serde_json::json!({"command":command}).to_string(),
            ),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(result.exit, Exit::Promoted);
    let deadline = Instant::now() + Duration::from_secs(8);
    while !root.path().join("drained").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        root.path().join("drained").exists(),
        "both streams must drain after their caps"
    );
    for stream in ["out", "err"] {
        assert_eq!(
            std::fs::metadata(root.path().join("jobs/1").join(stream))
                .unwrap()
                .len(),
            4 * 1024 * 1024
        );
    }
}

#[test]
fn short_calls_are_identical_with_and_without_promotion_enabled() {
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let batch = Shell::new(boundary.clone(), root.path(), Catalog::default());
    let terminal = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let call = Call::new(
        "1",
        "bash",
        r#"{"command":"printf out; printf err >&2; exit 7"}"#,
    );
    let batch = batch.execute(&call, &Loaded::default()).unwrap();
    let terminal = terminal.execute(&call, &Loaded::default()).unwrap();
    assert_eq!(terminal.text, batch.text);
    assert_eq!(terminal.exit, batch.exit);
    assert_eq!(terminal.bytes, batch.bytes);
    assert!(!root.path().join("jobs").exists());
}

#[test]
fn only_the_terminal_tool_description_promises_promotion() {
    use sindri_core::tools::{BASH, FrontEnd, ToolSet};
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let catalog = Catalog::default();
    let terminal = ToolSet::new(&boundary, &catalog, FrontEnd::Terminal);
    let batch = ToolSet::new(&boundary, &catalog, FrontEnd::Batch);
    assert!(
        terminal
            .get(BASH)
            .unwrap()
            .description()
            .contains("promoted, not killed")
    );
    assert!(
        batch
            .get(BASH)
            .unwrap()
            .description()
            .contains("killed and reports `timed_out`")
    );
}

#[test]
fn a_promoted_sandbox_keeps_its_paths_network_and_session_temp() {
    use sindri_core::tools::{FrontEnd, ToolSet};
    let probe = std::process::Command::new("bwrap")
        .args([
            "--unshare-all",
            "--ro-bind",
            "/",
            "/",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--",
            "true",
        ])
        .output();
    if !probe.is_ok_and(|output| output.status.success()) {
        eprintln!("not verified: promotion confinement requires unprivileged bubblewrap");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let workspace = root.path().join("workspace");
    let temp = root.path().join("temp");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::create_dir(&temp).unwrap();
    let config = Config {
        timeout: Some(1),
        network_isolation: Some(true),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, &workspace, Enforcement::Bubblewrap).unwrap();
    let tools = ToolSet::new(&boundary, &Catalog::default(), FrontEnd::Terminal);
    assert!(tools.tools()[0].description().contains("no network"));
    let shell = Shell::new(boundary, &temp, Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let command = format!(
        "sleep 2; printf '%s' \"$TMPDIR\"; printf writable > '{}/inside'; printf blocked > '{}/outside' 2>/dev/null; cat /proc/net/route; sleep 30",
        workspace.display(),
        root.path().display()
    );
    let result = shell
        .execute(
            &Call::new(
                "1",
                "bash",
                serde_json::json!({"command":command}).to_string(),
            ),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(result.exit, Exit::Promoted);
    let deadline = Instant::now() + Duration::from_secs(8);
    while !workspace.join("inside").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        std::fs::read(workspace.join("inside")).unwrap(),
        b"writable"
    );
    assert!(!root.path().join("outside").exists());
    std::thread::sleep(Duration::from_millis(100));
    let out = std::fs::read_to_string(root.path().join("jobs/1/out")).unwrap();
    assert!(out.starts_with(&temp.display().to_string()));
    assert!(!out.contains("eth0"));
}

#[test]
fn cancellation_still_kills_instead_of_promoting() {
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let cancel = sindri_core::run::Cancel::new();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap()
        .cancel(cancel.clone());
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        cancel.now();
    });
    let result = shell
        .execute(
            &Call::new("1", "bash", r#"{"command":"sleep 30"}"#),
            &Loaded::default(),
        )
        .unwrap();
    setter.join().unwrap();
    assert_eq!(result.exit, Exit::Cancelled);
    assert!(!root.path().join("jobs").exists());
}

#[test]
fn a_journal_failure_stops_the_process_before_returning_an_error() {
    let root = tempfile::tempdir().unwrap();
    let config = Config {
        timeout: Some(1),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, root.path(), Enforcement::Unsafe).unwrap();
    std::fs::write(root.path().join("jobs"), b"not a directory").unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let pid_path = root.path().join("pid");
    let command = format!("echo $$ > '{}'; sleep 30", pid_path.display());
    assert!(
        shell
            .execute(
                &Call::new(
                    "1",
                    "bash",
                    serde_json::json!({"command":command}).to_string()
                ),
                &Loaded::default()
            )
            .is_err()
    );
    let pid = std::fs::read_to_string(pid_path).unwrap();
    assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists());
}

#[test]
fn a_later_call_collects_an_atomic_nonzero_ending_once() {
    let root = tempfile::tempdir().unwrap();
    let config = Config {
        timeout: Some(1),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let result = shell
        .execute(
            &Call::new("1", "bash", r#"{"command":"sleep 2; exit 7"}"#),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(result.exit, Exit::Promoted);
    let status = root.path().join("jobs/1/status");
    assert!(!status.exists());
    let deadline = Instant::now() + Duration::from_secs(8);
    while !status.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let bytes = std::fs::read(&status).expect("the launch records an ending without another call");
    let ending: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(ending["exit"], 7);
    assert_eq!(ending["signal"], serde_json::Value::Null);
    assert_eq!(ending["promoted"], true);
    assert!(ending["elapsed_ms"].as_u64().unwrap() >= 2000);
    let metadata = std::fs::metadata(&status).unwrap();
    let command = format!("cat '{}'", status.display());
    let result = shell
        .execute(
            &Call::new(
                "2",
                "bash",
                serde_json::json!({"command":command}).to_string(),
            ),
            &Loaded::default(),
        )
        .unwrap();
    assert!(result.exit.is_ok());
    assert!(result.text.contains("elapsed_ms"));
    shell.stop_jobs();
    assert_eq!(std::fs::read(&status).unwrap(), bytes);
    assert_eq!(
        std::fs::metadata(&status).unwrap().modified().unwrap(),
        metadata.modified().unwrap()
    );
}

#[test]
fn signalling_the_recorded_group_records_a_signal_and_shutdown_closes_every_job() {
    let root = tempfile::tempdir().unwrap();
    let config = Config {
        timeout: Some(1),
        ..Config::default()
    };
    let boundary = Boundary::from_config(&config, root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let marker = root.path().join("descendant");
    for id in 1..=2 {
        let command = format!("sleep 30 & echo $! > '{}'; wait", marker.display());
        let result = shell
            .execute(
                &Call::new(
                    id.to_string(),
                    "bash",
                    serde_json::json!({"command":command}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap();
        assert_eq!(result.exit, Exit::Promoted);
    }
    let pgid = std::fs::read_to_string(root.path().join("jobs/1/pgid")).unwrap();
    let result = shell
        .execute(
            &Call::new(
                "kill",
                "bash",
                serde_json::json!({"command":format!("kill -TERM -- -{}", pgid.trim())})
                    .to_string(),
            ),
            &Loaded::default(),
        )
        .unwrap();
    assert!(result.exit.is_ok());
    let status = root.path().join("jobs/1/status");
    let deadline = Instant::now() + Duration::from_secs(8);
    while !status.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let ending: serde_json::Value =
        serde_json::from_slice(&std::fs::read(status).unwrap()).unwrap();
    assert_eq!(ending["exit"], serde_json::Value::Null);
    assert_eq!(ending["signal"], 15);
    let result = shell
        .execute(
            &Call::new("collect", "bash", r#"{"command":"true"}"#),
            &Loaded::default(),
        )
        .unwrap();
    assert!(!result.text.contains("jobs:"));
    let facts = shell.pending_completions();
    assert_eq!(facts[0].signal, Some(15));
    shell.acknowledge_completions(&[facts[0].id.clone()]);
    assert!(shell.pending_completions().is_empty());
    drop(shell);
    for id in 1..=2 {
        let job = root.path().join(format!("jobs/{id}"));
        let ending: serde_json::Value =
            serde_json::from_slice(&std::fs::read(job.join("status")).unwrap()).unwrap();
        assert_eq!(ending["signal"], 15);
        let pid = std::fs::read_to_string(job.join("pid")).unwrap();
        assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists());
    }
    let descendant = std::fs::read_to_string(marker).unwrap();
    assert!(!std::path::Path::new(&format!("/proc/{}", descendant.trim())).exists());
}

#[test]
fn an_abrupt_launch_leaves_an_unclosed_journal_that_later_calls_never_repair() {
    const CHILD: &str = "SINDRI_UNCLOSED_JOURNAL_TEST";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = std::path::PathBuf::from(root);
        let config = Config {
            timeout: Some(1),
            ..Config::default()
        };
        let boundary = Boundary::from_config(&config, &root, Enforcement::Unsafe).unwrap();
        let shell = Shell::new(boundary, &root, Catalog::default())
            .jobs(root.join("jobs"))
            .unwrap();
        let result = shell
            .execute(
                &Call::new(
                    "1",
                    "bash",
                    serde_json::json!({"command": format!(
                        r#"setsid bash -c 'echo $$ > "{}/escaped"; exec sleep 30' & wait"#,
                        root.display()
                    )})
                    .to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap();
        assert_eq!(result.exit, Exit::Promoted);
        std::fs::write(root.join("ready"), "").unwrap();
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let mut launch = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "an_abrupt_launch_leaves_an_unclosed_journal_that_later_calls_never_repair",
            "--nocapture",
        ])
        .env(CHILD, root.path())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    while !root.path().join("ready").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(root.path().join("ready").exists());
    launch.kill().unwrap();
    launch.wait().unwrap();
    let escaped = std::fs::read_to_string(root.path().join("escaped")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::path::Path::new(&format!("/proc/{}", escaped.trim())).exists() {
        assert!(
            Instant::now() < deadline,
            "escaped descendant survived launch death"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let command = format!("test ! -e '{}/jobs/1/status'", root.path().display());
    let result = shell
        .execute(
            &Call::new(
                "read",
                "bash",
                serde_json::json!({"command":command}).to_string(),
            ),
            &Loaded::default(),
        )
        .unwrap();
    assert!(result.exit.is_ok());
    drop(shell);
    assert!(!root.path().join("jobs/1/status").exists());
}

#[test]
fn a_launch_refuses_a_ninth_running_job_and_reuses_an_ended_slot() {
    let root = tempfile::tempdir().unwrap();
    let boundary = Boundary::from_config(
        &Config {
            timeout: Some(1),
            ..Config::default()
        },
        root.path(),
        Enforcement::Unsafe,
    )
    .unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let execute = |command: &str| {
        shell
            .execute(
                &Call::new(
                    "capacity",
                    "bash",
                    serde_json::json!({"command": command}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap()
    };
    for _ in 0..8 {
        assert_eq!(execute("sleep 60").exit, Exit::Promoted);
    }
    let refused = execute("sleep 60");
    assert_eq!(refused.exit, Exit::Code(1));
    assert!(refused.text.contains("8 running jobs"), "{}", refused.text);
    assert!(!root.path().join("jobs/9").exists());
    assert!(execute("printf continuing").text.starts_with("continuing"));
    let pid = std::fs::read_to_string(root.path().join("jobs/1/pid")).unwrap();
    assert_eq!(execute(&format!("kill -TERM {pid}")).exit, Exit::Code(0));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let state = std::fs::read_to_string(format!("/proc/{pid}/stat"));
        if state.is_err() || state.unwrap().split_whitespace().nth(2) == Some("Z") {
            break;
        }
        assert!(Instant::now() < deadline, "stopped job did not end");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(execute("sleep 60").exit, Exit::Promoted);
}

#[test]
fn the_terminal_boundary_names_its_running_job_ceiling() {
    use sindri_core::tools::{BASH, FrontEnd, ToolSet};
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let tools = ToolSet::new(&boundary, &Catalog::default(), FrontEnd::Terminal);
    assert!(
        tools
            .get(BASH)
            .unwrap()
            .description()
            .contains("8 running jobs")
    );
}

#[test]
fn completion_facts_wait_for_acknowledgement_and_never_enrich_unrelated_results() {
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let run = |command: &str, background: bool| {
        shell
            .execute(
                &Call::new(
                    "1",
                    "bash",
                    serde_json::json!({"command": command, "background": background}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap()
    };
    run(
        "printf 'first line\nlast line\n'; printf 'diagnostic' >&2; sleep 0.2; exit 7",
        true,
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while shell.pending_completions().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let facts = shell.pending_completions();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].exit, Some(7));
    assert!(facts[0].text.contains("stdout (untrusted)"));
    assert!(facts[0].text.contains("stderr (untrusted)"));
    assert!(facts[0].text.contains("diagnostic"));
    assert!(facts[0].text.contains("last line"));
    assert!(!run("true", false).text.contains("jobs:"));
    assert_eq!(shell.pending_completions(), facts);
    shell.acknowledge_completions(&[facts[0].id.clone()]);
    assert!(shell.pending_completions().is_empty());
    assert!(facts[0].path.join("status").exists());
}

#[test]
fn promoted_previews_and_later_headers_use_the_launch_secret_redaction() {
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .secrets(sindri_core::redact::SecretSet::of(["private-job-secret"]))
        .jobs(root.path().join("jobs"))
        .unwrap();
    for (command, background) in [
        ("printf private-job-secret; sleep 30", true),
        ("true", false),
    ] {
        let result = shell
            .execute(
                &Call::new(
                    "1",
                    "bash",
                    serde_json::json!({"command":command,"background":background}).to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap();
        assert!(!result.text.contains("private-job-secret"));
        if background {
            assert!(result.text.contains("redacted"), "{}", result.text);
        }
    }
    assert_eq!(
        std::fs::read_to_string(root.path().join("jobs/1/out")).unwrap(),
        "private-job-secret"
    );
}

#[test]
fn published_job_facts_follow_a_real_process_and_settle_its_elapsed_time() {
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    let result = shell
        .execute(
            &Call::new(
                "1",
                "bash",
                serde_json::json!({
                    "command": "sleep 0.3; exit 7", "background": true
                })
                .to_string(),
            ),
            &Loaded::default(),
        )
        .unwrap();
    assert_eq!(result.exit, Exit::Promoted);
    let live = sindri_core::records::job_facts(root.path());
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].state, "running");
    let deadline = Instant::now() + Duration::from_secs(5);
    let ended = loop {
        let facts = sindri_core::records::job_facts(root.path());
        if facts[0].state == "finished" {
            break facts;
        }
        assert!(Instant::now() < deadline, "job did not finish");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(ended[0].exit, Some(7));
    assert!(ended[0].elapsed_ms >= 250);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(sindri_core::records::job_facts(root.path()), ended);
}

#[test]
fn a_promoted_job_is_stopped_when_its_command_clock_is_spent() {
    let root = tempfile::tempdir().unwrap();
    let boundary = Boundary::from_config(
        &Config {
            timeout: Some(1),
            command_budget_ms: Some(600),
            ..Config::default()
        },
        root.path(),
        Enforcement::Unsafe,
    )
    .unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    shell
        .execute(
            &Call::new("1", "bash", r#"{"command":"sleep 30", "background":true}"#),
            &Loaded::default(),
        )
        .unwrap();
    let status = root.path().join("jobs/1/status");
    let deadline = Instant::now() + Duration::from_secs(4);
    while !status.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        status.exists(),
        "a background command must not escape its clock budget"
    );
    let status: serde_json::Value =
        serde_json::from_slice(&std::fs::read(status).unwrap()).unwrap();
    assert!(status["elapsed_ms"].as_u64().unwrap() < 3000);
    assert!(status["signal"].is_number());
}

#[test]
fn completion_batches_preserve_more_than_eight_endings_and_leave_overflow_pending() {
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    for id in 1..=20 {
        shell.execute(
            &Call::new(id.to_string(), "bash", serde_json::json!({
                "command": "printf output; printf diagnostic >&2; sleep 0.1", "background": true
            }).to_string()),
            &Loaded::default(),
        ).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let status = root.path().join(format!("jobs/{id}/status"));
        while !status.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(status.exists());
    }
    let first = shell.pending_completions();
    assert!(first.len() > 8);
    assert!(first.len() < 20);
    assert_eq!(shell.pending_completions(), first);
    shell.acknowledge_completions(&first.iter().map(|fact| fact.id.clone()).collect::<Vec<_>>());
    let second = shell.pending_completions();
    assert_eq!(first.len() + second.len(), 20);
    assert!(
        second
            .iter()
            .all(|fact| !first.iter().any(|old| old.id == fact.id))
    );
    shell.acknowledge_completions(
        &second
            .iter()
            .map(|fact| fact.id.clone())
            .collect::<Vec<_>>(),
    );
    assert!(shell.pending_completions().is_empty());
    assert_eq!(
        std::fs::read_dir(root.path().join("jobs")).unwrap().count(),
        20
    );
}

#[test]
fn completion_batches_prioritize_late_failures_without_losing_successes() {
    let root = tempfile::tempdir().unwrap();
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let shell = Shell::new(boundary, root.path(), Catalog::default())
        .jobs(root.path().join("jobs"))
        .unwrap();
    for id in 1..=22 {
        let ending = match id {
            21 => "exit 7",
            22 => "kill -TERM $$",
            _ => "exit 0",
        };
        shell
            .execute(
                &Call::new(
                    id.to_string(),
                    "bash",
                    serde_json::json!({
                        "command": format!("printf output; sleep 0.1; {ending}"), "background": true
                    })
                    .to_string(),
                ),
                &Loaded::default(),
            )
            .unwrap();
        let status = root.path().join(format!("jobs/{id}/status"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !status.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(status.exists());
    }
    let first = shell.pending_completions();
    assert_eq!(first.len(), 16);
    assert_eq!(first[0].exit, Some(7));
    assert_eq!(first[1].signal, Some(15));
    assert_eq!(
        first
            .iter()
            .map(|fact| fact.path.file_name().unwrap().to_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "21", "22", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14"
        ]
    );
    assert!(first.iter().any(|fact| {
        sindri_core::config::JobCompletionWake::FailuresOnly.qualifies(fact.exit, fact.signal)
    }));
    assert!(serde_json::to_vec(&first).unwrap().len() <= 65536);
    assert_eq!(shell.pending_completions(), first);
    shell.acknowledge_completions(&first.iter().map(|fact| fact.id.clone()).collect::<Vec<_>>());
    let remaining = shell.pending_completions();
    assert_eq!(
        remaining
            .iter()
            .map(|fact| fact.path.file_name().unwrap().to_str().unwrap())
            .collect::<Vec<_>>(),
        ["15", "16", "17", "18", "19", "20"]
    );
    shell.acknowledge_completions(
        &remaining
            .iter()
            .map(|fact| fact.id.clone())
            .collect::<Vec<_>>(),
    );
    assert!(shell.pending_completions().is_empty());
}

#[test]
fn a_new_registry_does_not_adopt_stale_jobs_without_status() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("1")).unwrap();
    std::fs::write(root.path().join("1/cmd"), "sleep forever").unwrap();
    let jobs = sindri_core::bash::Jobs::new(root.path().to_path_buf());
    assert!(jobs.pending_completions().is_empty());
    assert!(!root.path().join("1/status").exists());
}

#[test]
fn a_promoted_job_outlives_its_calling_thread_and_records_its_own_exit() {
    use sindri_core::bash::{Jobs, run_with_background};
    use sindri_core::run::Cancel;
    use std::sync::Arc;

    let root = tempfile::tempdir().unwrap();
    let jobs = Arc::new(Jobs::new(root.path().join("jobs")));
    let boundary =
        Boundary::from_config(&Config::default(), root.path(), Enforcement::Unsafe).unwrap();
    let gate = root.path().join("gate");
    let command = format!(
        "while [ ! -e '{}' ]; do sleep 0.02; done; exit 7",
        gate.display()
    );
    let retained = Arc::clone(&jobs);
    let temp = root.path().to_owned();
    let outcome = std::thread::spawn(move || {
        run_with_background(
            &boundary,
            &temp,
            &command,
            &Cancel::default(),
            None,
            &retained,
            true,
        )
        .unwrap()
    })
    .join()
    .unwrap();
    let path = outcome.promoted.unwrap().path;
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        assert!(
            !path.join("status").exists(),
            "job ended after caller thread exited: {}",
            std::fs::read_to_string(path.join("status")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let pid: i32 = std::fs::read_to_string(path.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, 0);
    std::fs::write(gate, b"release").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.join("status").exists() {
        assert!(
            Instant::now() < deadline,
            "job did not finish after release"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let status: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join("status")).unwrap()).unwrap();
    assert_eq!(status["exit"], 7);
    assert!(status["signal"].is_null());
}
