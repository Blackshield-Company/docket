use chrono::NaiveDate;
use docket::{parse_date, Store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("docket-store-test-{}-{id}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("failed to create temp dir {}: {e}", path.display()),
            }
        }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn case_numbers(cases: &[docket::Case]) -> Vec<&str> {
    cases.iter().map(|c| c.case_number.as_str()).collect()
}

#[test]
fn open_persists_state_across_reopen() {
    let dir = TestDir::new();
    let db_path = dir.0.join("cases.db");

    let (case, done_id, open_id, doc) = {
        let store = Store::open(&db_path).unwrap();
        assert!(db_path.exists());
        let case = store
            .add_case(
                "CR-PERSIST-1",
                None,
                Some("Client P"),
                "burglary",
                Some("District Court"),
                Some("persisted notes"),
            )
            .unwrap();
        let open_dl = store
            .add_deadline(case.id, "trial", date(2027, 5, 1), Some("jury trial"))
            .unwrap();
        let done_dl = store
            .add_deadline(case.id, "filing", date(2026, 5, 1), None)
            .unwrap();
        store.complete_deadline(done_dl.id).unwrap();
        let doc = store
            .add_document(case.id, "discovery", "reports/lab.pdf", Some("lab results"))
            .unwrap();
        (case, done_dl.id, open_dl.id, doc)
    };

    let reopened = Store::open(&db_path).unwrap();
    assert_eq!(reopened.get_case_by_id(case.id).unwrap(), case);
    assert_eq!(reopened.deadlines_for_case(case.id).unwrap().len(), 2);
    assert!(reopened.get_deadline(done_id).unwrap().completed);
    assert!(!reopened.get_deadline(open_id).unwrap().completed);
    assert_eq!(reopened.documents_for_case(case.id).unwrap(), vec![doc]);
    assert_eq!(reopened.list_cases(Some("open")).unwrap(), vec![case]);

    let err = match Store::open(&dir.0.join("missing-subdir").join("docket.db")) {
        Ok(_) => panic!("opening inside a missing directory should fail"),
        Err(e) => e.to_string(),
    };
    assert!(err.contains("failed to open database at"), "{err}");
}

#[test]
fn find_case_fallback_and_missing_errors() {
    let store = Store::open_memory().unwrap();
    let case = store
        .add_case("987654", Some("Numeric Case"), None, "", None, None)
        .unwrap();
    assert_ne!(case.id, 987654);

    assert_eq!(
        store.find_case(&case.id.to_string()).unwrap().case_number,
        "987654"
    );
    assert_eq!(store.find_case("987654").unwrap().id, case.id);

    let err = store.find_case("424242").unwrap_err().to_string();
    assert!(err.contains("no case matching '424242'"), "{err}");

    let err = store.find_case("-1").unwrap_err().to_string();
    assert!(err.contains("no case matching '-1'"), "{err}");

    let err = store.get_case_by_id(999).unwrap_err().to_string();
    assert!(err.contains("no case with id 999"), "{err}");
}

#[test]
fn find_case_numeric_case_number_conflicts_with_other_internal_id() {
    let store = Store::open_memory().unwrap();
    let case_a = store
        .add_case("2", Some("Case A"), None, "", None, None)
        .unwrap();
    let case_b = store
        .add_case("CR-B", Some("Case B"), None, "", None, None)
        .unwrap();
    assert_eq!(case_a.id, 1);
    assert_eq!(case_b.id, 2);

    let err = store.find_case("2").unwrap_err().to_string();
    assert!(err.contains("ambiguous"), "{err}");
    for expected in [
        "case #1",
        "case number '2'",
        "case #2",
        "case number 'CR-B'",
    ] {
        assert!(err.contains(expected), "missing {expected:?} in {err}");
    }
    assert!(store
        .export_summary("2")
        .unwrap_err()
        .to_string()
        .contains("ambiguous"));
    assert!(store
        .close_case("2")
        .unwrap_err()
        .to_string()
        .contains("ambiguous"));
    assert_eq!(store.get_case_by_id(case_a.id).unwrap().status, "open");
    assert_eq!(store.get_case_by_id(case_b.id).unwrap().status, "open");

    let case_c = store
        .add_case("CR-C", Some("Case C"), None, "", None, None)
        .unwrap();
    assert_eq!(store.find_case(&case_c.id.to_string()).unwrap(), case_c);
}

#[test]
fn find_case_same_case_matching_number_and_id_resolves() {
    let store = Store::open_memory().unwrap();
    let case = store
        .add_case("1", Some("Case A"), None, "", None, None)
        .unwrap();
    assert_eq!(case.id, 1);
    assert_eq!(store.find_case("1").unwrap(), case);
}

#[test]
fn find_case_explicit_id_selector_resolves_ambiguous_references() {
    let store = Store::open_memory().unwrap();
    let case_a = store
        .add_case("2", Some("Case A"), None, "", None, None)
        .unwrap();
    let case_b = store
        .add_case("CR-B", Some("Case B"), None, "", None, None)
        .unwrap();

    assert_eq!(store.find_case("id:1").unwrap(), case_a);
    assert_eq!(store.find_case("id:2").unwrap(), case_b);
}

#[test]
fn by_id_close_and_export_ignore_conflicting_case_number() {
    let store = Store::open_memory().unwrap();
    let case_a = store
        .add_case("2", Some("Case A"), None, "", None, None)
        .unwrap();
    let case_b = store
        .add_case("CR-B", Some("Case B"), None, "", None, None)
        .unwrap();
    assert_eq!(case_a.case_number, case_b.id.to_string());

    let summary = store.export_summary_by_id(case_b.id).unwrap();
    assert!(summary.starts_with("DOCKET — CR-B\nDefendant: Case B\n"));

    let closed = store.close_case_by_id(case_b.id).unwrap();
    assert_eq!(closed.id, case_b.id);
    assert_eq!(closed.status, "closed");
    assert_eq!(store.get_case_by_id(case_a.id).unwrap().status, "open");
}

#[test]
fn list_cases_ordering_status_filter_and_close_idempotency() {
    let store = Store::open_memory().unwrap();
    let c300 = store
        .add_case("CR-300", Some("C"), None, "", None, None)
        .unwrap();
    store
        .add_case("CR-100", Some("A"), None, "", None, None)
        .unwrap();
    store
        .add_case("CR-200", Some("B"), None, "", None, None)
        .unwrap();

    assert_eq!(
        case_numbers(&store.list_cases(None).unwrap()),
        ["CR-100", "CR-200", "CR-300"]
    );

    assert!(store
        .add_case("CR-100", Some("Dup"), None, "", None, None)
        .is_err());
    assert_eq!(store.list_cases(None).unwrap().len(), 3);

    let closed = store.close_case("CR-200").unwrap();
    assert_eq!(closed.status, "closed");
    assert_eq!(store.close_case("CR-200").unwrap().status, "closed");
    assert_eq!(c300.status, "open");

    let c100_id = store.find_case("CR-100").unwrap().id;
    assert_eq!(
        store.close_case(&c100_id.to_string()).unwrap().status,
        "closed"
    );

    assert_eq!(
        case_numbers(&store.list_cases(Some("open")).unwrap()),
        ["CR-300"]
    );
    assert_eq!(
        case_numbers(&store.list_cases(Some("closed")).unwrap()),
        ["CR-100", "CR-200"]
    );
    assert!(store.list_cases(Some("no-such-status")).unwrap().is_empty());

    let err = store.close_case("CR-999").unwrap_err().to_string();
    assert!(err.contains("no case matching 'CR-999'"), "{err}");
}

#[test]
fn add_case_validation_and_unicode_round_trip() {
    let store = Store::open_memory().unwrap();
    let err = store
        .add_case("CR-NONE", None, None, "dui", None, None)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("--defendant") && err.contains("--pseudonym"),
        "{err}"
    );
    assert!(store.list_cases(None).unwrap().is_empty());

    let plain = store
        .add_case("CR-PLAIN", Some("Pat"), None, "", None, None)
        .unwrap();
    assert_eq!(plain.court, None);
    assert_eq!(plain.notes, None);
    assert_eq!(plain.charges, "");
    assert_eq!(plain.status, "open");
    assert_eq!(plain.opened_date.len(), 10);
    assert!(parse_date(&plain.opened_date).is_ok());

    let uni = store
        .add_case(
            "CR-UNI",
            Some("Zoë 李"),
            None,
            "窃密 — theft",
            Some("Kreisgericht"),
            Some("naïve\nline two"),
        )
        .unwrap();
    assert_eq!(uni.defendant_name, "Zoë 李");
    assert_eq!(uni.charges, "窃密 — theft");
    assert_eq!(uni.notes.as_deref(), Some("naïve\nline two"));
    assert_eq!(store.get_case_by_id(uni.id).unwrap(), uni);
    assert_eq!(store.search("窃密").unwrap(), vec![uni.clone()]);
    assert_eq!(store.search("line two").unwrap(), vec![uni]);
}

#[test]
fn deadlines_validation_ordering_and_completion() {
    let store = Store::open_memory().unwrap();
    let a = store
        .add_case("CR-A", Some("A"), None, "", None, None)
        .unwrap();
    let b = store
        .add_case("CR-B", Some("B"), None, "", None, None)
        .unwrap();

    let err = store
        .add_deadline(9999, "trial", date(2027, 1, 1), None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("no case with id 9999"), "{err}");

    store
        .add_deadline(a.id, "trial", date(2027, 3, 1), Some("jury"))
        .unwrap();
    store
        .add_deadline(a.id, "arraignment", date(2026, 12, 1), None)
        .unwrap();
    store
        .add_deadline(a.id, "pretrial", date(2027, 1, 15), None)
        .unwrap();
    let b_dl = store
        .add_deadline(b.id, "hearing", date(2026, 1, 1), None)
        .unwrap();

    let for_a = store.deadlines_for_case(a.id).unwrap();
    assert_eq!(
        for_a
            .iter()
            .map(|d| d.due_date.as_str())
            .collect::<Vec<_>>(),
        ["2026-12-01", "2027-01-15", "2027-03-01"]
    );
    assert!(for_a.iter().all(|d| d.case_id == a.id && !d.completed));
    assert_eq!(for_a[2].notes.as_deref(), Some("jury"));
    assert_eq!(for_a[0].notes, None);

    assert_eq!(store.deadlines_for_case(b.id).unwrap(), vec![b_dl]);
    assert!(store.deadlines_for_case(9999).unwrap().is_empty());

    let err = store.complete_deadline(424242).unwrap_err().to_string();
    assert!(err.contains("no deadline with id 424242"), "{err}");
    let err = store.get_deadline(424242).unwrap_err().to_string();
    assert!(err.contains("no deadline with id 424242"), "{err}");

    let target = for_a[0].id;
    let done = store.complete_deadline(target).unwrap();
    assert!(done.completed);
    assert_eq!(done.due_date, "2026-12-01");
    assert_eq!(done.kind, "arraignment");
    assert!(store.complete_deadline(target).unwrap().completed);
    assert_eq!(store.deadlines_for_case(a.id).unwrap().len(), 3);
}

#[test]
fn upcoming_deadlines_public_clock_independent_and_join_fields() {
    let store = Store::open_memory().unwrap();
    let b = store
        .add_case("CR-B", None, Some("Client B"), "", None, None)
        .unwrap();
    let a = store
        .add_case("CR-A", Some("Def A"), None, "", None, None)
        .unwrap();

    store
        .add_deadline(b.id, "arraignment", date(2001, 1, 1), None)
        .unwrap();
    let done_past = store
        .add_deadline(a.id, "filing", date(2001, 1, 2), None)
        .unwrap();
    store.complete_deadline(done_past.id).unwrap();
    store
        .add_deadline(a.id, "trial", date(9999, 12, 29), None)
        .unwrap();
    let done_future = store
        .add_deadline(b.id, "hearing", date(9999, 12, 30), None)
        .unwrap();
    store.complete_deadline(done_future.id).unwrap();

    let all = store.upcoming_deadlines(i64::MAX).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].deadline.due_date, "2001-01-01");
    assert!(all[0].overdue);
    assert_eq!(all[0].case_number, "CR-B");
    assert_eq!(all[0].defendant_name, "Client B");
    assert_eq!(all[1].deadline.due_date, "9999-12-29");
    assert!(!all[1].overdue);
    assert_eq!(all[1].case_number, "CR-A");
    assert_eq!(all[1].defendant_name, "Def A");

    let negative = store.upcoming_deadlines(-5).unwrap();
    assert_eq!(negative.len(), 1);
    assert_eq!(negative[0].deadline.due_date, "2001-01-01");
    assert!(negative[0].overdue);

    let min = store.upcoming_deadlines(i64::MIN).unwrap();
    assert_eq!(min.len(), 1);
    assert_eq!(min[0].deadline.due_date, "2001-01-01");
}

#[test]
fn reminder_lines_exact_format_and_windows() {
    let store = Store::open_memory().unwrap();
    assert!(store.reminder_lines(i64::MAX).unwrap().is_empty());

    let case = store
        .add_case("CR-77", None, Some("P. Seven"), "", None, None)
        .unwrap();
    store
        .add_deadline(case.id, "filing", date(2001, 1, 5), None)
        .unwrap();
    let done = store
        .add_deadline(case.id, "trial", date(2001, 1, 4), None)
        .unwrap();
    store.complete_deadline(done.id).unwrap();
    store
        .add_deadline(case.id, "hearing", date(9999, 11, 30), None)
        .unwrap();

    let overdue_only = vec!["OVERDUE  2001-01-05  filing  CR-77  P. Seven".to_string()];
    assert_eq!(store.reminder_lines(0).unwrap(), overdue_only);
    assert_eq!(store.reminder_lines(-30).unwrap(), overdue_only);

    let wide = vec![
        "OVERDUE  2001-01-05  filing  CR-77  P. Seven".to_string(),
        "DUE  9999-11-30  hearing  CR-77  P. Seven".to_string(),
    ];
    assert_eq!(store.reminder_lines(i64::MAX).unwrap(), wide);
}

#[test]
fn search_literal_wildcards_scope_and_sorting() {
    let store = Store::open_memory().unwrap();
    let cases = [
        ("CR-20", "100% Club", "fraud", None, Some("Local Court")),
        ("CR-10", "100X Club", "fraud", None, None),
        ("CR-30", "Under_score", "fraud", None, None),
        ("CR-05", "UnderXscore", "fraud", Some("memo text"), None),
    ];
    for (num, def, chg, notes, court) in cases {
        store
            .add_case(num, Some(def), None, chg, court, notes)
            .unwrap();
    }

    assert_eq!(case_numbers(&store.search("%").unwrap()), ["CR-20"]);
    assert_eq!(case_numbers(&store.search("100%").unwrap()), ["CR-20"]);
    assert_eq!(case_numbers(&store.search("_").unwrap()), ["CR-30"]);
    assert_eq!(
        case_numbers(&store.search("Under_score").unwrap()),
        ["CR-30"]
    );
    assert_eq!(case_numbers(&store.search("memo").unwrap()), ["CR-05"]);
    assert_eq!(
        case_numbers(&store.search("").unwrap()),
        ["CR-05", "CR-10", "CR-20", "CR-30"]
    );
    assert_eq!(
        case_numbers(&store.search("fraud").unwrap()),
        ["CR-05", "CR-10", "CR-20", "CR-30"]
    );

    assert!(store.search("Local Court").unwrap().is_empty());

    store.close_case("CR-20").unwrap();
    assert_eq!(case_numbers(&store.search("100%").unwrap()), ["CR-20"]);
}

#[test]
fn documents_order_and_isolation_across_cases() {
    let store = Store::open_memory().unwrap();
    let a = store
        .add_case("CR-DOC-A", Some("A"), None, "", None, None)
        .unwrap();
    let b = store
        .add_case("CR-DOC-B", Some("B"), None, "", None, None)
        .unwrap();

    let d1 = store
        .add_document(a.id, "discovery", "first.pdf", Some("initial"))
        .unwrap();
    let d2 = store
        .add_document(a.id, "motion", "second.pdf", None)
        .unwrap();
    let d3 = store
        .add_document(b.id, "other", "b-only.pdf", None)
        .unwrap();

    assert_eq!(d1.added_date.len(), 10);
    assert!(parse_date(&d1.added_date).is_ok());
    assert_eq!(d1.notes.as_deref(), Some("initial"));
    assert_eq!(d2.notes, None);

    let docs_a = store.documents_for_case(a.id).unwrap();
    assert_eq!(docs_a, vec![d1, d2]);
    assert!(docs_a[0].id < docs_a[1].id);
    assert_eq!(store.documents_for_case(b.id).unwrap(), vec![d3]);
    assert!(store.documents_for_case(987654).unwrap().is_empty());
}

#[test]
fn export_summary_minimal_exact_layout_and_lookup_forms() {
    let store = Store::open_memory().unwrap();
    let case = store
        .add_case("CR-MIN", None, Some("Client M"), "  theft  ", None, None)
        .unwrap();

    let expected = format!(
        concat!(
            "DOCKET — CR-MIN\n",
            "Defendant: Client M\n",
            "Charges: theft\n",
            "Court: (none)\n",
            "Status: open\n",
            "Opened: {}\n",
            "\n",
            "Deadlines\n",
            "  (none)\n",
            "\n",
            "Documents\n",
            "  (none)\n",
        ),
        case.opened_date
    );

    assert_eq!(store.export_summary("CR-MIN").unwrap(), expected);
    assert_eq!(
        store.export_summary(&case.id.to_string()).unwrap(),
        expected
    );

    let err = store.export_summary("NOPE").unwrap_err().to_string();
    assert!(err.contains("no case matching 'NOPE'"), "{err}");
}

#[test]
fn export_summary_past_done_future_and_sections() {
    let store = Store::open_memory().unwrap();
    let case = store
        .add_case(
            "CR-RICH",
            None,
            Some("Client R"),
            "robbery",
            Some("Superior Court"),
            Some("case note line"),
        )
        .unwrap();
    store
        .add_deadline(
            case.id,
            "future_trial",
            date(9999, 12, 30),
            Some("witness list"),
        )
        .unwrap();
    let past_done = store
        .add_deadline(case.id, "done_past", date(2001, 1, 2), None)
        .unwrap();
    store.complete_deadline(past_done.id).unwrap();
    store
        .add_deadline(case.id, "open_past", date(2001, 1, 1), None)
        .unwrap();
    store
        .add_document(case.id, "motion", "motions/motion (1).pdf", None)
        .unwrap();
    store.close_case("CR-RICH").unwrap();

    let text = store.export_summary("CR-RICH").unwrap();
    assert!(text.starts_with(
        "DOCKET — CR-RICH\nDefendant: Client R\nCharges: robbery\nCourt: Superior Court\nStatus: closed\n"
    ));
    assert!(text.ends_with("Notes\n  case note line\n"));

    let lines: Vec<&str> = text.lines().collect();
    let pos = |needle: &str| {
        lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("missing {needle:?} in:\n{text}"))
    };

    let overdue_pos = pos("open_past");
    assert!(lines[overdue_pos].contains("[ ]"));
    assert!(lines[overdue_pos].contains("OVERDUE"));
    assert!(!lines[overdue_pos].contains("DONE"));

    let done_pos = pos("done_past");
    assert!(lines[done_pos].contains("[x]"));
    assert!(lines[done_pos].contains("DONE"));
    assert!(!lines[done_pos].contains("OVERDUE"));

    let future_pos = pos("future_trial");
    assert!(lines[future_pos].contains("[ ]"));
    assert!(!lines[future_pos].contains("OVERDUE"));
    assert!(!lines[future_pos].contains("DONE"));

    assert!(overdue_pos < done_pos && done_pos < future_pos);
    assert_eq!(lines.get(future_pos + 1), Some(&"       witness list"));

    let deadlines_hdr = pos("Deadlines");
    let docs_hdr = pos("Documents");
    let notes_hdr = pos("Notes");
    assert!(deadlines_hdr < docs_hdr && docs_hdr < notes_hdr);
    assert!(lines[docs_hdr + 1].contains("motion (1).pdf"));
    assert_eq!(lines[notes_hdr + 1], "  case note line");
}
