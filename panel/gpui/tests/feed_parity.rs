use std::path::Path;
use std::process::Command;

const STREAM_TEST: &str = r#"
import json, os, pathlib, queue, subprocess, sys, tempfile, threading

worker, fixture = map(pathlib.Path, sys.argv[1:])
with tempfile.TemporaryDirectory() as root:
    root = pathlib.Path(root)
    producer = root / "export-progress.py"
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
    python = pathlib.Path(sys.executable)
    pythonw = python.with_name("pythonw.exe")
    process = subprocess.Popen(
        [str(pythonw if pythonw.is_file() else python), "-B", "-u", "-X", "utf8",
         str(worker), "--producer", str(producer), "--without-sessions"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
    )
    lines = queue.Queue()
    def read():
        for line in process.stdout:
            lines.put(line)
    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    try:
        first = json.loads(lines.get(timeout=12))
        assert first["feed"]["schemaVersion"] == 3, first
        process.stdin.write(b"refresh\n")
        process.stdin.flush()
        second = json.loads(lines.get(timeout=12))
        assert second == first
        process.stdin.close()
        assert process.wait(timeout=4) == 0
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
"#;

#[test]
fn persistent_worker_reads_git_output_with_the_control_pipe_open() {
    let panel = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let output = Command::new("python")
        .args(["-B", "-c", STREAM_TEST])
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
