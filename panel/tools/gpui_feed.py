"""Read schema 3 and send the existing panel model to the native Dashboard."""

import argparse
import importlib.util
import json
import os
import sqlite3
import sys
import time
from contextlib import closing
from pathlib import Path

import datalayer
import exportfeed


def latest_ticket(payload):
    latest = None
    best = None
    for group in payload.get("groups") or []:
        if not isinstance(group, dict):
            continue
        rows = list(group.get("tickets") or [])
        for task in group.get("tasks") or []:
            if isinstance(task, dict):
                rows.extend(task.get("tickets") or [])
        for row in rows:
            if not isinstance(row, dict):
                continue
            at = exportfeed._activity_ms(row.get("lastActivityAt"))
            ticket_id = str(row.get("id") or "")
            if at is None:
                continue
            key = (-at, ticket_id)
            if best is None or key < best:
                best = key
                latest = {"id": ticket_id, "title": str(row.get("title") or "")}
    return latest


def session_ids(payload, fallback):
    source = payload.get("source")
    declared = source.get("sessionsDb") if isinstance(source, dict) else None
    path = Path(declared) if isinstance(declared, str) and declared.strip() else None
    if path is None or not path.is_file():
        path = datalayer.find_cindy_db(fallback) if fallback else None
    if not path:
        return None
    try:
        with closing(datalayer.connect_readonly(path)) as con:
            return {row[0] for row in con.execute("SELECT id, status FROM sessions")
                    if row[0] and row[1] != "deleted"}
    except (OSError, sqlite3.Error):
        return None


def model(payload, now, *, cindy_data=None, without_sessions=False):
    feed = exportfeed.normalize(payload, int(now * 1000))
    live = None if without_sessions else session_ids(payload, cindy_data)
    if live is not None:
        def mark(row):
            if row["sessionId"] and row["sessionId"] not in live:
                row["arrow"] = False
                row["sessionGone"] = True

        for row in feed["cancelled"]:
            mark(row)
        for project in feed["projects"]:
            for row in project["pool"]:
                mark(row)
            for task in project["tasks"]:
                task["arrow"] = task["key"] in live
                for row in task["tickets"]:
                    mark(row)
    else:
        # Synthetic keys are used for fold state on tasks that have no session.
        for project in feed["projects"]:
            for task in project["tasks"]:
                if not task["key"].startswith("task-"):
                    task["arrow"] = True
    # Keep the fixture and consumers of the shared model byte-shape compatible.
    if without_sessions:
        for project in feed["projects"]:
            for task in project["tasks"]:
                task.pop("arrow", None)
    return {"feed": feed, "latest": latest_ticket(payload)}


def load_producer(path):
    # The installed script's imports resolve beside that installation, as they do
    # when the legacy launcher starts it. Its __main__ Electron entry never runs.
    spec = importlib.util.spec_from_file_location("installed_dashboard_exporter", path)
    if spec is None or spec.loader is None:
        raise ValueError(f"无法加载导出器 {path}")
    module = importlib.util.module_from_spec(spec)
    # Python otherwise reuses the Kit data layer, whose CENTER_DB may still
    # contain its installation placeholder.
    saved_path = list(sys.path)
    names = ("datalayer", "overview")
    saved_modules = {name: sys.modules.pop(name) for name in names if name in sys.modules}
    try:
        spec.loader.exec_module(module)
    finally:
        sys.path[:] = saved_path
        for name in names:
            sys.modules.pop(name, None)
        sys.modules.update(saved_modules)
    return module.build_payload


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--export", type=Path, help="Read an existing schema-3 JSON file")
    source.add_argument("--producer", type=Path, help="Refresh with installed export-progress.py")
    parser.add_argument("--cindy-data", type=Path)
    parser.add_argument("--without-sessions", action="store_true")
    parser.add_argument("--once", action="store_true")
    parser.add_argument("--now", type=float)
    args = parser.parse_args()

    sys.stdout.reconfigure(encoding="utf-8")
    producer = None
    cindy_dir = args.cindy_data
    if cindy_dir is None and os.environ.get("APPDATA"):
        # Current installed exporter uses CindyGlobal. For older exports, keep
        # the legacy %APPDATA%/Cindy fallback when CindyGlobal has no database.
        appdata = Path(os.environ["APPDATA"])
        cindy_dir = (appdata / "CindyGlobal" if datalayer.find_cindy_db(appdata / "CindyGlobal")
                     else appdata / "Cindy")
    while True:
        try:
            if args.export:
                payload = exportfeed.read_payload(args.export)
            else:
                if producer is None:
                    producer = load_producer(args.producer)
                payload = producer()
            now = time.time() if args.now is None else args.now
            event = model(payload, now, cindy_data=cindy_dir, without_sessions=args.without_sessions)
        except Exception as exc:
            event = {"error": str(exc) or type(exc).__name__}
        try:
            print(json.dumps(event, ensure_ascii=False), flush=True)
        except (BrokenPipeError, OSError):
            return 0
        if args.once:
            return int("error" in event)
        # Windows child processes used by the legacy producer inherit stdin.
        # Read a command only between exports so no pending pipe read can block
        # Git while it is starting with the same standard input handle.
        if not sys.stdin.readline():
            break
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
