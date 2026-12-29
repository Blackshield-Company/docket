use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("docket-cli-test-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_docket"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn invalid_due_dates_fail_before_creating_database() {
    for due in ["not-a-date", "2026-02-29", "2026-1-2"] {
        let dir = TestDir::new();
        let output = dir.run(&[
            "deadline",
            "add",
            "--case",
            "missing-case",
            "--kind",
            "trial",
            "--due",
            due,
        ]);
        assert!(!output.status.success(), "unexpected success for {due}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("--due must be YYYY-MM-DD"), "{stderr}");
        assert!(!dir.0.join("docket.db").exists());
    }
}

#[test]
fn case_add_without_name_or_pseudonym_does_not_create_database() {
    let dir = TestDir::new();
    let output = dir.run(&["case", "add", "--number", "CR-2026-1"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--defendant"), "{stderr}");
    assert!(stderr.contains("--pseudonym"), "{stderr}");
    assert!(!dir.0.join("docket.db").exists());
}

#[test]
fn days_flag_parses_negative_values_and_extremes() {
    let dir = TestDir::new();

    for subcommand in ["deadlines", "remind"] {
        let separate = dir.run(&[subcommand, "--days", "-5"]);
        let equals = dir.run(&[subcommand, "--days=-5"]);
        assert!(separate.status.success(), "{:?}", separate.stderr);
        assert!(equals.status.success(), "{:?}", equals.stderr);
        assert_eq!(separate.stdout, equals.stdout);
    }

    let huge = dir.run(&["deadlines", "--days", "9223372036854775807"]);
    assert!(huge.status.success(), "{:?}", huge.stderr);
    let tiny = dir.run(&["deadlines", "--days", "-9223372036854775808"]);
    assert!(tiny.status.success(), "{:?}", tiny.stderr);
}
