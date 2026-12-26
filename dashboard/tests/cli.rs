use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = env::temp_dir().join(format!(
            "{}-cli-{}-{}",
            env!("CARGO_PKG_NAME"),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!(concat!("CARGO_BIN_EXE_", env!("CARGO_PKG_NAME"))));
        cmd.env("HOME", &self.0);
        cmd
    }

    fn write(&self, name: &str, data: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn snapshot(&self, args: &[&str]) {
        let output = self
            .command()
            .current_dir(&self.0)
            .arg("--once")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 agents"),
            "{output:?}"
        );
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn dashboard(args: &[&str]) -> Output {
    Sandbox::new().command().args(args).output().unwrap()
}

#[test]
fn help_lists_supported_options() {
    let output = dashboard(&["--help"]);
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--once") && help.contains("--sessions") && help.contains("--config"));
    assert!(!help.contains("--codex"));
}

#[test]
fn removed_option_is_unknown() {
    let output = dashboard(&["--codex"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unexpected argument '--codex'"));
}

#[test]
fn interactive_mode_requires_a_terminal() {
    let output = dashboard(&[]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("端末で実行するか --once を指定してください")
    );
}

#[test]
fn once_reads_the_specified_sessions_without_a_terminal() {
    let output = dashboard(&["--once", "--sessions", "tests/fixtures/sessions", "."]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    let snapshot = String::from_utf8_lossy(&output.stdout);
    assert!(snapshot.contains("1 agents"), "{snapshot}");
    assert!(
        snapshot.contains("role=developer  model=test-model"),
        "{snapshot}"
    );
}

const SESSION: &str = include_str!("fixtures/sessions/agent.jsonl");

#[test]
fn defaults_use_the_launch_directory_and_codex_sessions_without_loading_config() {
    let sandbox = Sandbox::new();
    sandbox.write(".codex/sessions/agent.jsonl", SESSION);
    sandbox.snapshot(&[]);
    assert_eq!(fs::read_dir(&sandbox.0).unwrap().count(), 1);
    sandbox.write("config.json", "invalid");
    sandbox.snapshot(&[]);
}

#[test]
fn config_paths_are_relative_to_the_file_and_cli_overrides_each_setting() {
    let sandbox = Sandbox::new();
    let config = "custom/settings.json";
    sandbox.write("custom/logs/agent.jsonl", SESSION);
    sandbox.write(config, r#"{"sessions":"logs","directory":".."}"#);
    sandbox.snapshot(&["--config", config]);
    sandbox.write(config, r#"{"sessions":"logs","directory":"wrong"}"#);
    sandbox.snapshot(&["--config", config, "."]);
    sandbox.write(config, r#"{"sessions":"wrong"}"#);
    sandbox.snapshot(&["--config", config, "--sessions", "custom/logs"]);
}

#[test]
fn explicit_config_and_settings_expand_home_paths() {
    let sandbox = Sandbox::new();
    sandbox.write("logs/agent.jsonl", SESSION);
    sandbox.write(
        "custom/settings.json",
        r#"{"sessions":"~/logs","directory":"~"}"#,
    );
    sandbox.snapshot(&["--config", "~/custom/settings.json"]);
}

#[test]
fn missing_explicit_config_and_invalid_settings_report_the_filename() {
    let sandbox = Sandbox::new();
    for data in [
        None,
        Some("{"),
        Some("[]"),
        Some("null"),
        Some(r#"{"dir":"."}"#),
        Some(r#"{"directory":" "}"#),
        Some(r#"{"sessions":null}"#),
    ] {
        if let Some(data) = data {
            sandbox.write("custom.json", data);
        }
        let output = sandbox
            .command()
            .current_dir(&sandbox.0)
            .args(["--config", "custom.json", "--once"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("custom.json"),
            "{output:?}"
        );
    }
}
