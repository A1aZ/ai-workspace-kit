use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use std::{env, fs, path::PathBuf};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Config {
    pub python: PathBuf,
    pub worker: PathBuf,
    pub producer: Option<PathBuf>,
    pub export: Option<PathBuf>,
    pub cindy_data: Option<PathBuf>,
    pub cindy_exe: Option<PathBuf>,
    pub workspace: Option<String>,
    pub state_dir: PathBuf,
    #[serde(default = "default_instance")]
    pub instance: String,
}

fn default_instance() -> String {
    "default".into()
}

impl Config {
    pub fn load() -> Result<Self> {
        let mut args = env::args_os().skip(1);
        let path = match args.next() {
            None => env::current_exe()?.with_file_name("dashboard.json"),
            Some(arg) if arg == "--config" => {
                let path = args.next().context("--config 需要一个文件路径")?;
                ensure!(
                    args.next().is_none(),
                    "用法为 cindy-dashboard.exe [--config 文件]"
                );
                PathBuf::from(path)
            }
            Some(_) => anyhow::bail!("用法为 cindy-dashboard.exe [--config 文件]"),
        };
        let bytes = fs::read(&path).with_context(|| format!("读不到配置 {}", path.display()))?;
        let config: Self =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .with_context(|| format!("配置格式有误 {}", path.display()))?;
        ensure!(
            config.producer.is_some() ^ config.export.is_some(),
            "配置需要指定 producer 或 export"
        );
        ensure!(
            !config.instance.is_empty()
                && config.instance.len() <= 40
                && config
                    .instance
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "instance 只能包含英文字母、数字和连字符"
        );
        fs::create_dir_all(&config.state_dir).context("无法创建面板状态目录")?;
        Ok(config)
    }

    pub fn title(&self) -> String {
        if self.instance == "default" {
            "Cindy Dashboard".into()
        } else {
            format!("Cindy Dashboard · {}", self.instance)
        }
    }
}
