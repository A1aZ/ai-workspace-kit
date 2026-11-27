use crate::{config::Config, model::Update};
use anyhow::{Context as _, Result};
use futures::channel::mpsc::{self, UnboundedReceiver};
use std::{
    fs::OpenOptions,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    thread,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub(crate) struct Worker {
    child: Child,
    input: Option<ChildStdin>,
}

impl Worker {
    pub fn start(config: &Config) -> Result<(Self, UnboundedReceiver<Result<Update>>)> {
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(config.state_dir.join("export-errors.log"))
            .context("无法打开导出器日志")?;
        let mut command = Command::new(&config.python);
        command
            .args(["-B", "-u", "-X", "utf8"])
            .arg(&config.worker)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log);
        if let Some(producer) = &config.producer {
            command.arg("--producer").arg(producer);
        }
        if let Some(export) = &config.export {
            command.arg("--export").arg(export);
        }
        if let Some(dir) = &config.cindy_data {
            command.arg("--cindy-data").arg(dir);
        }
        let mut child = command.spawn().context("无法启动 Python 导出器")?;
        let input = child.stdin.take();
        let output = child.stdout.take().context("无法读取导出器输出")?;
        let (sender, receiver) = mpsc::unbounded();
        thread::Builder::new()
            .name("dashboard-feed".into())
            .spawn(move || {
                for line in BufReader::new(output).lines() {
                    let update = line
                        .context("读取导出器输出失败")
                        .and_then(|line| serde_json::from_str(&line).context("导出器输出格式异常"));
                    if sender.unbounded_send(update).is_err() {
                        return;
                    }
                }
            })
            .context("无法启动导出读取线程")?;
        Ok((Self { child, input }, receiver))
    }

    pub fn refresh(&mut self) -> Result<()> {
        self.input
            .as_mut()
            .context("导出器已经退出")?
            .write_all(b"refresh\n")
            .context("无法请求刷新")
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.input.take();
        // Close the command pipe first. Terminate a still-busy reader on exit so
        // a repository command with a timeout cannot outlive the panel.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
