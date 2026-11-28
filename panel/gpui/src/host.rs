use crate::{config::Config, model::Ticket};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, ClipboardItem};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::Write,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};
use windows::{
    Win32::{
        System::Threading::CREATE_NO_WINDOW,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::HSTRING,
};

#[derive(Debug, PartialEq, Eq)]
enum Destination<'a> {
    Session(&'a str),
    Folder(&'a str),
}

fn destination<'a>(ticket: &'a Ticket, root: &'a str) -> Result<Destination<'a>> {
    ensure!(!ticket.id.trim().is_empty(), "这张工单缺少单号");
    ensure!(ticket.resolve, "这张工单已经收口");
    let id = ticket.session_id.trim();
    if !ticket.session_gone && !id.is_empty() {
        return Ok(Destination::Session(id));
    }
    if !root.trim().is_empty() {
        return Ok(Destination::Folder(root.trim()));
    }
    anyhow::bail!("没有可用会话，导出物中也没有项目目录")
}

pub(crate) fn handoff_hint(ticket: &Ticket, root: &str) -> &'static str {
    match destination(ticket, root) {
        Ok(Destination::Session(_)) => "打开工单会话并复制交回文案",
        Ok(Destination::Folder(_)) => "打开项目入口并复制交回文案",
        Err(_) => "交回工单（没有可用的入口）",
    }
}

fn session_link(id: &str) -> String {
    use std::fmt::Write as _;
    let mut link = String::from("cindy://session/");
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            link.push(char::from(byte));
        } else {
            let _ = write!(link, "%{byte:02X}");
        }
    }
    link
}

pub(crate) fn open_session(id: &str) -> Result<String> {
    ensure!(!id.trim().is_empty(), "缺少会话标识");
    let uri = session_link(id.trim());
    // ShellExecute reports whether Windows accepted the request, not whether
    // Cindy found the session in its current database.
    let outcome = unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            &HSTRING::from(&uri),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    ensure!(
        outcome.0 as isize > 32,
        "Windows 无法请求打开 Cindy 会话（{}）",
        outcome.0 as isize
    );
    Ok(uri)
}

fn open_folder(root: &str, config: &Config) -> Result<()> {
    let path = Path::new(root);
    ensure!(
        path.is_absolute() && path.is_dir(),
        "项目目录不可用：{root}"
    );
    let exe = match &config.cindy_exe {
        Some(path) => path.to_owned(),
        None => {
            let answer = Command::new("reg.exe")
                .args(["query", "HKCR\\cindy\\shell\\open\\command", "/ve"])
                .creation_flags(CREATE_NO_WINDOW.0)
                .output()
                .context("无法查询 Cindy 协议注册项")?;
            ensure!(answer.status.success(), "找不到 Cindy 协议注册项");
            let output = String::from_utf8_lossy(&answer.stdout);
            let (_, command) = output
                .split_once("REG_SZ")
                .context("找不到 Cindy 启动命令")?;
            let command = command.trim();
            let end = command
                .to_ascii_lowercase()
                .find(".exe")
                .context("找不到 Cindy 可执行文件")?;
            command[..end + 4].trim_start_matches('"').into()
        }
    };
    ensure!(exe.is_absolute() && exe.is_file(), "Cindy 可执行文件不可用");
    Command::new(exe)
        .arg("--open-folder")
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("无法请求 Cindy 打开项目目录")?;
    Ok(())
}

fn prompt(ticket: &Ticket, workspace: Option<&str>) -> String {
    let id = ticket.id.trim();
    let title = ticket.title.trim();
    let heading = if title.is_empty() {
        id.to_owned()
    } else {
        format!("{id} · {title}")
    };
    let workspace = workspace.unwrap_or("工作区");
    format!(
        "涉及工单：{heading}\n\n这张单是从桌面浮窗上 resolve 回来的：它还停在那条轨道上，等你接手收口。\n先看它停在哪一步（在跑 / 待验收 / 待合并），再按工单里的验收条件走完，不要降低判据。\n自己解决不了的事（要人拍板的、要换项目的、要另一套判据的）按六节交接包交给 {workspace}。"
    )
}

fn copy_prompt(ticket: &Ticket, config: &Config, app: &App) -> Result<()> {
    let text = prompt(ticket, config.workspace.as_deref());
    app.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    ensure!(
        app.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref()
            == Some(text.as_str()),
        "无法核验剪贴板内容"
    );
    Ok(())
}

pub(crate) fn handoff(ticket: &Ticket, root: &str, config: &Config, app: &App) -> String {
    let mut kind = "blocked";
    let mut target = "";
    let action = destination(ticket, root).and_then(|destination| match destination {
        Destination::Session(id) => {
            kind = "open-session";
            target = id;
            let uri = open_session(id)?;
            copy_prompt(ticket, config, app).with_context(|| format!("已请求打开会话 {uri}"))?;
            Ok(format!(
                "已请求打开 {} 的会话，交回文案已复制。若会话已删除，Cindy 会提示找不到。",
                ticket.id
            ))
        }
        Destination::Folder(path) => {
            kind = "new-session";
            target = path;
            copy_prompt(ticket, config, app)?;
            open_folder(path, config).context("交回文案已复制")?;
            Ok(format!(
                "已请求 Cindy 打开项目目录 {path}，交回文案已复制。"
            ))
        }
    });
    let (ok, detail) = match action {
        Ok(detail) => (true, detail),
        Err(error) => (false, format!("{error:#}")),
    };
    let entry = json!({"at": chrono::Utc::now().to_rfc3339(), "ticketId": ticket.id,
                      "kind": kind, "target": target, "ok": ok, "detail": detail});
    let record = OpenOptions::new()
        .create(true)
        .append(true)
        .open(config.state_dir.join("resolve-log.jsonl"))
        .and_then(|mut file| writeln!(file, "{entry}"));
    match record {
        Ok(()) => detail,
        Err(error) => format!("{detail}。写入交回记录失败（{error}）"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Step;

    #[test]
    fn session_and_project_routes_use_the_feed_session_verdict() {
        let mut row = Ticket {
            id: "AWK-01".into(),
            title: "标题".into(),
            steps: [Step::Done; 5],
            resolve: true,
            arrow: true,
            session_id: "session-1".into(),
            session_gone: false,
            note: String::new(),
            show: true,
        };
        assert_eq!(
            destination(&row, "C:/project").unwrap(),
            Destination::Session("session-1")
        );
        row.session_gone = true;
        assert_eq!(
            destination(&row, "C:/project").unwrap(),
            Destination::Folder("C:/project")
        );
        assert!(destination(&row, "").is_err());
        row.resolve = false;
        assert!(destination(&row, "C:/project").is_err());
    }

    #[test]
    fn session_id_cannot_break_out_of_the_url_segment() {
        assert_eq!(
            session_link("dev::id/会话"),
            "cindy://session/dev%3A%3Aid%2F%E4%BC%9A%E8%AF%9D"
        );
    }
}
