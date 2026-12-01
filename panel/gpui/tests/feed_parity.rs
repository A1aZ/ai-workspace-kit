use std::path::Path;
use std::process::Command;

const WORKER_TEST_HELPERS: &str = r#"
import json, os, pathlib, queue, sqlite3, subprocess, sys, tempfile, threading
from contextlib import closing, contextmanager

worker, fixture = map(pathlib.Path, sys.argv[1:])

@contextmanager
def worker_stream(*args):
    python = pathlib.Path(sys.executable)
    pythonw = python.with_name("pythonw.exe")
    process = subprocess.Popen(
        [str(pythonw if pythonw.is_file() else python), "-B", "-u", "-X", "utf8",
         str(worker), *args],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
    )
    lines = queue.Queue()
    def read():
        for line in process.stdout:
            lines.put(line)
    reader = threading.Thread(target=read, daemon=True)
    reader.start()

    def receive(refresh=False):
        if refresh:
            process.stdin.write(b"refresh\n")
            process.stdin.flush()
        return json.loads(lines.get(timeout=12))

    try:
        yield receive
        process.stdin.close()
        assert process.wait(timeout=4) == 0
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
"#;

const STREAM_TEST: &str = r#"
with tempfile.TemporaryDirectory() as root:
    producer = pathlib.Path(root) / "export-progress.py"
    producer.write_text(
        "import json, subprocess, sys\n"
        "def build_payload():\n"
        "    child = subprocess.run([sys.executable, '-c', 'print(3)'], "
        "capture_output=True, text=True, check=True, timeout=8)\n"
        f"    with open({str(fixture)!r}, encoding='utf-8') as file:\n"
        "        payload = json.load(file)\n"
        "    payload['schemaVersion'] = int(child.stdout)\n"
        "    return payload\n",
        encoding="utf-8",
    )
    with worker_stream("--producer", str(producer), "--without-sessions") as receive:
        first = receive()
        assert first["feed"]["schemaVersion"] == 3, first
        assert receive(refresh=True) == first
"#;

const ARCHIVE_TEST: &str = r#"
def at(hour):
    return f"2026-11-20T{hour:02}:00:00+00:00"

def ticket(id, project, hour, session=""):
    return {"id": id, "title": id, "project": project, "lastActivityAt": at(hour),
            "ticketSessionId": session}

def task(session, name, hour, *tickets):
    return {"sessionId": session, "title": name, "lastActivityAt": at(hour), "tickets": tickets}

def ids(rows):
    return [row["id"] for row in rows]

def projects(event):
    return {project["name"]: project for project in event["feed"]["projects"]}

with tempfile.TemporaryDirectory() as root:
    root = pathlib.Path(root)
    db = root / "cindy-test.db"
    export = root / "progress-export.json"
    active = [
        "main", "still-running", "single-ticket-main", "single-ticket", "mixed-main",
        "review-archive", "review-keep", "empty-main", "needs-archive", "pool-archive", "pool-live",
        "cancel-archive", "cancel-keep",
    ]
    archive = [("main",), ("single-ticket",), ("review-archive",),
               ("needs-archive",), ("pool-archive",), ("cancel-archive",)]
    with closing(sqlite3.connect(db)) as con:
        with con:
            con.execute("CREATE TABLE sessions (id TEXT PRIMARY KEY, status TEXT NOT NULL)")
            con.executemany("INSERT INTO sessions VALUES (?, 'active')", [(id,) for id in active])
            con.execute("INSERT INTO sessions VALUES ('deleted', 'deleted')")
        export.write_text(json.dumps({
            "schemaVersion": 3,
            "source": {"sessionsDb": str(db)},
            "cancelled": [
                {"id": "CANCEL-ARCHIVE", "sessionId": "cancel-archive"},
                {"id": "CANCEL-KEEP", "sessionId": "cancel-keep"},
                {"id": "CANCEL-MISSING", "sessionId": "missing"},
                {"id": "CANCEL-DELETED", "sessionId": "deleted"},
                {"id": "CANCEL-UNASSOCIATED"},
            ],
            "groups": [
                {"key": "review", "tasks": [
                    task("main", "Archived main", 20, ticket("MAIN", "Main only", 20, "still-running")),
                    task("single-ticket-main", "One ticket", 19,
                         ticket("CHILD", "Child only", 19, "single-ticket")),
                    task("mixed-main", "Current reviews", 17,
                         ticket("REVIEW-ARCHIVE", "Mixed", 17, "review-archive"),
                         ticket("REVIEW-KEEP", "Mixed", 15, "review-keep"),
                         ticket("REVIEW-MISSING", "Mixed", 11, "missing")),
                ]},
                {"key": "needs-you", "tasks": [
                    task("empty-main", "Empty group", 14,
                         ticket("NEEDS-ARCHIVE", "Mixed", 14, "needs-archive")),
                    task("missing-main", "Missing main session", 16, ticket("DELETED", "Mixed", 13, "deleted"),
                         ticket("UNASSOCIATED", "Mixed", 12)),
                ]},
                {"key": "pool", "tickets": [
                    ticket("POOL-ARCHIVE", "Mixed", 16, "pool-archive"),
                    ticket("POOL-READY", "Mixed", 14),
                    ticket("POOL-LIVE", "Mixed", 10, "pool-live"),
                    ticket("POOL-OLDER", "Mixed", 9),
                    ticket("STANDALONE-READY", "Pool only", 8),
                ]},
            ],
        }), encoding="utf-8")
        with worker_stream("--export", str(export), "--cindy-data", str(root)) as receive:
            before = receive()
            assert list(projects(before)) == ["Main only", "Child only", "Mixed", "Pool only"], before
            assert before["latest"]["id"] == "MAIN"
            assert ids(before["feed"]["cancelled"]) == [
                "CANCEL-ARCHIVE", "CANCEL-KEEP", "CANCEL-MISSING", "CANCEL-DELETED", "CANCEL-UNASSOCIATED",
            ]
            with con:
                con.executemany("UPDATE sessions SET status = 'archived' WHERE id = ?", archive)
            archived = receive(refresh=True)
            remaining = projects(archived)
            assert list(remaining) == ["Mixed", "Pool only"], f"Projects after archive: {list(remaining)}"
            assert archived["latest"] == {"id": "REVIEW-KEEP", "title": "REVIEW-KEEP"}
            cancelled = [(row["id"], row["arrow"], row.get("sessionGone", False))
                         for row in archived["feed"]["cancelled"]]
            assert cancelled == [
                ("CANCEL-KEEP", True, False),
                ("CANCEL-MISSING", False, True),
                ("CANCEL-DELETED", False, True),
                ("CANCEL-UNASSOCIATED", False, False),
            ], f"Cancelled tickets after archive: {cancelled}"
            mixed = remaining["Mixed"]
            assert (mixed["total"], mixed["review"], mixed["needsYou"]) == (7, 2, 2), mixed
            assert [task["name"] for task in mixed["tasks"]] == ["Missing main session", "Current reviews"]
            assert mixed["shownTasks"] == 2
            assert not mixed["tasks"][0]["arrow"]
            assert ids(mixed["tasks"][0]["tickets"]) == ["DELETED", "UNASSOCIATED"]
            assert ids(mixed["tasks"][1]["tickets"]) == ["REVIEW-KEEP", "REVIEW-MISSING"]
            assert ids(mixed["pool"]) == ["POOL-READY", "POOL-LIVE", "POOL-OLDER"]
            assert mixed["shownPool"] == 2
            assert ids(remaining["Pool only"]["pool"]) == ["STANDALONE-READY"]
            missing = mixed["tasks"][1]["tickets"][1]
            deleted, unassociated = mixed["tasks"][0]["tickets"]
            for row in [missing, deleted]:
                assert row["sessionGone"] and row["resolve"] and not row["arrow"], row
            for row in [unassociated, mixed["pool"][0]]:
                assert not row.get("sessionGone") and row["resolve"] and not row["arrow"], row

            with con:
                con.execute("ALTER TABLE sessions RENAME TO unavailable")
            fallback = receive(refresh=True)
            assert list(projects(fallback)) == list(projects(before)), fallback
            assert fallback["latest"] == before["latest"]
            assert ids(fallback["feed"]["cancelled"]) == ids(before["feed"]["cancelled"])
            fallback_rows = projects(fallback)["Mixed"]["tasks"][1]["tickets"]
            assert ids(fallback_rows) == ["DELETED", "UNASSOCIATED"]
            assert fallback_rows[0]["arrow"] and not fallback_rows[0].get("sessionGone")
            with con:
                con.execute("ALTER TABLE unavailable RENAME TO sessions")
                con.executemany("UPDATE sessions SET status = 'active' WHERE id = ?", archive)
            assert receive(refresh=True) == before
"#;

fn run_worker_test(scenario: &str) {
    let panel = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let output = Command::new("python")
        .args(["-B", "-c"])
        .arg(format!("{WORKER_TEST_HELPERS}\n{scenario}"))
        .arg(panel.join("tools/gpui_feed.py"))
        .arg(panel.join("tests/fixtures/export-golden.json"))
        .output()
        .expect("Python is required to validate the Dashboard's feed adapter");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn persistent_worker_reads_git_output_with_the_control_pipe_open() {
    run_worker_test(STREAM_TEST);
}

#[test]
fn persistent_worker_filters_archived_sessions_and_restores_them_on_refresh() {
    run_worker_test(ARCHIVE_TEST);
}

#[test]
fn python_adapter_matches_the_electron_golden_fixture() {
    let panel = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let output = Command::new("python")
        .arg(panel.join("tools/gpui_feed.py"))
        .arg("--export")
        .arg(panel.join("tests/fixtures/export-golden.json"))
        .args(["--once", "--now", "1795176000", "--without-sessions"])
        .output()
        .expect("Python is required to validate the Dashboard's feed adapter");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let event: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/export-golden.expected.json"
    ))
    .unwrap();
    assert_eq!(event["feed"], expected);
    assert_eq!(event["latest"]["id"], "MY-1");
}
