use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("docket-cli-flow-{}-{id}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("failed to create temp dir {}: {e}", path.display()),
            }
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_in(&self.0, args)
    }

    fn run_in(&self, cwd: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_docket"))
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap()
    }

    fn ok_stdout(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "command {args:?} failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stderr.is_empty(),
            "unexpected stderr for {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn err_stderr(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            !out.status.success(),
            "command {args:?} unexpectedly succeeded:\n{}",
            String::from_utf8_lossy(&out.stdout)
        );
        String::from_utf8_lossy(&out.stderr).into_owned()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn case_crud_search_and_pseudonym_privacy_end_to_end() {
    let dir = TestDir::new();
    assert!(!dir.0.join("docket.db").exists());
    assert_eq!(dir.ok_stdout(&["case", "list"]), "No cases found.\n");

    assert_eq!(
        dir.ok_stdout(&[
            "case",
            "add",
            "--number",
            "CR-2026-20",
            "--defendant",
            "J. Doe",
            "--charges",
            "  theft  ",
            "--court",
            "County Court",
        ]),
        "Added case #1 (CR-2026-20) — J. Doe\n"
    );
    assert_eq!(
        dir.ok_stdout(&[
            "case",
            "add",
            "--number",
            "CR-2026-10",
            "--pseudonym",
            "Client P",
            "--defendant",
            "Secret Real Name",
            "--charges",
            "dui",
        ]),
        "Added case #2 (CR-2026-10) — pseudonym stored: Client P\n"
    );

    let db_bytes = std::fs::read(dir.0.join("docket.db")).unwrap();
    assert!(contains_subslice(&db_bytes, b"Client P"));
    assert!(!contains_subslice(&db_bytes, b"Secret Real Name"));

    let list = dir.ok_stdout(&["case", "list"]);
    assert!(!list.contains("Secret Real Name"));
    let rows: Vec<&str> = list.lines().collect();
    assert_eq!(rows.len(), 2, "{list}");
    assert!(rows[0].starts_with("#2"), "{list}");
    assert!(
        rows[0].contains("CR-2026-10") && rows[0].contains("Client P"),
        "{list}"
    );
    assert!(
        rows[0].contains("[open  ]") && rows[0].ends_with("dui"),
        "{list}"
    );
    assert!(
        rows[1].contains("CR-2026-20") && rows[1].contains("J. Doe"),
        "{list}"
    );
    assert!(rows[1].ends_with("theft"), "{list}");

    assert_eq!(
        dir.ok_stdout(&["case", "list", "--status", "closed"]),
        "No cases found.\n"
    );
    let stderr = dir.err_stderr(&["case", "list", "--status", "pending"]);
    assert!(!stderr.is_empty());

    let show_by_num = dir.ok_stdout(&["case", "show", "CR-2026-10"]);
    let show_by_id = dir.ok_stdout(&["case", "show", "2"]);
    assert_eq!(show_by_num, show_by_id);
    assert!(show_by_num.contains("Case #2 — CR-2026-10\n"));
    assert!(show_by_num.contains("  Defendant: Client P\n"));
    assert!(show_by_num.contains("  Court:     (none)\n"));
    assert!(show_by_num.contains("  Status:    open\n"));
    assert!(!show_by_num.contains("Secret Real Name"));
    assert!(!show_by_num.contains("Notes:"));
    assert!(!show_by_num.contains("  Deadlines:"));
    assert!(!show_by_num.contains("  Documents:"));

    let show_first = dir.ok_stdout(&["case", "show", "CR-2026-20"]);
    assert!(show_first.contains("  Court:     County Court\n"));
    assert!(show_first.contains("  Charges:   theft\n"));

    let err = dir.err_stderr(&["case", "show", "NOPE"]);
    assert!(err.contains("no case matching 'NOPE'"), "{err}");

    let hits = dir.ok_stdout(&["search", "dui"]);
    assert!(hits.contains("CR-2026-10") && !hits.contains("CR-2026-20"));
    assert_eq!(
        dir.ok_stdout(&["search", "no-such-term-xyz"]),
        "No cases matching 'no-such-term-xyz'.\n"
    );
}

#[test]
fn deadlines_documents_and_close_end_to_end() {
    let dir = TestDir::new();
    dir.ok_stdout(&[
        "case",
        "add",
        "--number",
        "CR-2026-50",
        "--pseudonym",
        "Client D",
    ]);

    assert_eq!(
        dir.ok_stdout(&[
            "deadline",
            "add",
            "--case",
            "CR-2026-50",
            "--kind",
            "arraignment",
            "--due",
            "2028-02-29",
            "--notes",
            "leap day",
        ]),
        "Added deadline #1 (arraignment) due 2028-02-29 on case CR-2026-50\n"
    );

    let err = dir.err_stderr(&[
        "deadline",
        "add",
        "--case",
        "CR-2026-50",
        "--kind",
        "filing",
        "--due",
        "2027-02-29",
    ]);
    assert!(err.contains("--due must be YYYY-MM-DD"), "{err}");

    let err = dir.err_stderr(&[
        "deadline",
        "add",
        "--case",
        "NOPE",
        "--kind",
        "trial",
        "--due",
        "2027-01-01",
    ]);
    assert!(err.contains("no case matching 'NOPE'"), "{err}");

    assert_eq!(
        dir.ok_stdout(&[
            "doc",
            "add",
            "--case",
            "CR-2026-50",
            "--kind",
            "discovery",
            "--path",
            "reports/police (1).pdf",
        ]),
        "Added document #1 (discovery) to case CR-2026-50: reports/police (1).pdf\n"
    );
    let err = dir.err_stderr(&[
        "doc",
        "add",
        "--case",
        "NOPE",
        "--kind",
        "discovery",
        "--path",
        "x.pdf",
    ]);
    assert!(err.contains("no case matching 'NOPE'"), "{err}");

    let show = dir.ok_stdout(&["case", "show", "CR-2026-50"]);
    assert!(
        show.contains("  Deadlines:\n") && show.contains("  Documents:\n"),
        "{show}"
    );
    assert!(
        show.contains("[ ]") && show.contains("due 2028-02-29"),
        "{show}"
    );
    assert!(show.contains("reports/police (1).pdf"), "{show}");

    assert_eq!(
        dir.ok_stdout(&["deadline", "done", "1"]),
        "Completed deadline #1 (arraignment)\n"
    );
    assert!(dir
        .ok_stdout(&["case", "show", "CR-2026-50"])
        .contains("[x]"));
    assert_eq!(
        dir.ok_stdout(&["deadline", "done", "1"]),
        "Completed deadline #1 (arraignment)\n"
    );

    let err = dir.err_stderr(&["deadline", "done", "999"]);
    assert!(err.contains("no deadline with id 999"), "{err}");

    assert_eq!(
        dir.ok_stdout(&["close", "CR-2026-50"]),
        "Closed case #1 (CR-2026-50)\n"
    );
    let closed = dir.ok_stdout(&["case", "list", "--status", "closed"]);
    assert!(
        closed.contains("CR-2026-50") && closed.contains("[closed]"),
        "{closed}"
    );
    assert_eq!(
        dir.ok_stdout(&["case", "list", "--status", "open"]),
        "No cases found.\n"
    );
    assert!(dir
        .ok_stdout(&["case", "show", "CR-2026-50"])
        .contains("  Status:    closed\n"));
    assert_eq!(
        dir.ok_stdout(&["close", "CR-2026-50"]),
        "Closed case #1 (CR-2026-50)\n"
    );

    let err = dir.err_stderr(&["close", "NOPE"]);
    assert!(err.contains("no case matching 'NOPE'"), "{err}");
}

#[test]
fn export_stdout_out_file_and_pdf_combinations() {
    let dir = TestDir::new();
    dir.ok_stdout(&[
        "case",
        "add",
        "--number",
        "CR-EXP-1",
        "--pseudonym",
        "Client E",
        "--charges",
        "theft",
    ]);

    let summary = dir.ok_stdout(&["export", "CR-EXP-1"]);
    assert!(
        summary.starts_with("DOCKET — CR-EXP-1\nDefendant: Client E\n"),
        "{summary}"
    );
    assert!(summary.ends_with('\n') && !summary.contains("Wrote "));

    assert_eq!(
        dir.ok_stdout(&["export", "CR-EXP-1", "--out", "summary.txt"]),
        "Wrote summary.txt\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.0.join("summary.txt")).unwrap(),
        summary
    );

    assert_eq!(
        dir.ok_stdout(&["export", "CR-EXP-1", "--pdf", "court.pdf"]),
        "Wrote court.pdf\n"
    );
    let pdf_bytes = std::fs::read(dir.0.join("court.pdf")).unwrap();
    assert!(pdf_bytes.starts_with(b"%PDF-1.4\n"));
    assert!(contains_subslice(&pdf_bytes, b"%%EOF\n"));
    assert!(contains_subslice(&pdf_bytes, b"CR-EXP-1"));
    assert!(contains_subslice(&pdf_bytes, b"Client E"));

    let both = dir.ok_stdout(&[
        "export", "CR-EXP-1", "--out", "both.txt", "--pdf", "both.pdf",
    ]);
    assert_eq!(both, "Wrote both.txt\nWrote both.pdf\n");
    assert_eq!(
        std::fs::read_to_string(dir.0.join("both.txt")).unwrap(),
        summary
    );
    assert_eq!(std::fs::read(dir.0.join("both.pdf")).unwrap(), pdf_bytes);

    let err = dir.err_stderr(&[
        "export",
        "NOPE",
        "--out",
        "missing.txt",
        "--pdf",
        "missing.pdf",
    ]);
    assert!(err.contains("no case matching 'NOPE'"), "{err}");
    assert!(!dir.0.join("missing.txt").exists());
    assert!(!dir.0.join("missing.pdf").exists());

    let err = dir.err_stderr(&["export", "CR-EXP-1", "--out", "nonexistent-dir/out.txt"]);
    assert!(err.contains("could not write"), "{err}");
}

#[test]
fn deadlines_board_and_remind_output_and_silence() {
    let dir = TestDir::new();
    assert_eq!(dir.ok_stdout(&["remind"]), "");
    assert_eq!(dir.ok_stdout(&["remind", "--notify"]), "");
    assert_eq!(
        dir.ok_stdout(&["deadlines"]),
        "No overdue or upcoming deadlines in the next 14 days.\n"
    );
    assert_eq!(
        dir.ok_stdout(&["deadlines", "--days", "0"]),
        "No overdue or upcoming deadlines in the next 0 days.\n"
    );

    dir.ok_stdout(&[
        "case",
        "add",
        "--number",
        "CR-REM",
        "--pseudonym",
        "Client R",
    ]);
    dir.ok_stdout(&[
        "deadline",
        "add",
        "--case",
        "CR-REM",
        "--kind",
        "arraignment",
        "--due",
        "2001-01-05",
    ]);
    dir.ok_stdout(&[
        "deadline",
        "add",
        "--case",
        "CR-REM",
        "--kind",
        "trial",
        "--due",
        "9999-11-30",
    ]);

    let board = dir.ok_stdout(&["deadlines"]);
    let rows: Vec<&str> = board.lines().collect();
    assert_eq!(rows.len(), 1, "{board}");
    assert!(rows[0].contains("2001-01-05"), "{board}");
    assert!(rows[0].contains("arraignment"), "{board}");
    assert!(rows[0].contains("CR-REM"), "{board}");
    assert!(rows[0].ends_with(" ** OVERDUE **"), "{board}");

    let expected_remind = "OVERDUE  2001-01-05  arraignment  CR-REM  Client R\n";
    assert_eq!(dir.ok_stdout(&["remind"]), expected_remind);
    assert_eq!(dir.ok_stdout(&["remind", "--days", "7"]), expected_remind);
    assert_eq!(dir.ok_stdout(&["remind", "--days=-3"]), expected_remind);

    dir.ok_stdout(&["deadline", "done", "1"]);
    assert_eq!(dir.ok_stdout(&["remind"]), "");
    assert_eq!(dir.ok_stdout(&["remind", "--days", "-5"]), "");
    assert_eq!(
        dir.ok_stdout(&["deadlines"]),
        "No overdue or upcoming deadlines in the next 14 days.\n"
    );
}

#[test]
fn database_is_created_in_working_directory_and_shared_across_runs() {
    let dir = TestDir::new();
    let inner = dir.0.join("inner");
    std::fs::create_dir(&inner).unwrap();

    let add = dir.run_in(
        &inner,
        &[
            "case",
            "add",
            "--number",
            "CR-INNER",
            "--defendant",
            "Inner Person",
        ],
    );
    assert!(add.status.success(), "{:?}", add.stderr);
    assert!(inner.join("docket.db").exists());
    assert!(!dir.0.join("docket.db").exists());

    assert_eq!(dir.ok_stdout(&["case", "list"]), "No cases found.\n");
    assert!(dir.0.join("docket.db").exists());

    let inner_list = String::from_utf8(dir.run_in(&inner, &["case", "list"]).stdout).unwrap();
    assert!(inner_list.contains("CR-INNER"), "{inner_list}");
    assert!(!inner_list.contains("No cases found."), "{inner_list}");
}

#[test]
fn ambiguous_numeric_reference_fails_without_closing_a_case() {
    let dir = TestDir::new();
    dir.ok_stdout(&["case", "add", "--number", "2", "--defendant", "Case A"]);
    dir.ok_stdout(&["case", "add", "--number", "CR-B", "--defendant", "Case B"]);

    let err = dir.err_stderr(&["case", "show", "2"]);
    assert!(err.contains("ambiguous"), "{err}");
    for expected in [
        "case #1",
        "case number '2'",
        "case #2",
        "case number 'CR-B'",
    ] {
        assert!(err.contains(expected), "missing {expected:?} in {err}");
    }

    let err = dir.err_stderr(&["export", "2"]);
    assert!(err.contains("ambiguous"), "{err}");

    let close = dir.run(&["close", "2"]);
    assert!(!close.status.success());
    assert!(close.stdout.is_empty());
    let err = String::from_utf8_lossy(&close.stderr);
    assert!(err.contains("ambiguous"), "{err}");

    let open = dir.ok_stdout(&["case", "list", "--status", "open"]);
    assert!(open.contains("Case A") && open.contains("Case B"), "{open}");
    assert_eq!(
        dir.ok_stdout(&["case", "list", "--status", "closed"]),
        "No cases found.\n"
    );
}
