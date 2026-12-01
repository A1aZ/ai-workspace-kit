use crate::model::Project;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    path::Path,
};

const FILE_NAME: &str = "project-cards.json";

pub(crate) fn project_key(project: &Project) -> String {
    if project.root.is_empty() {
        // Legacy exports identify the card by its project name.
        format!("name/{}", project.name)
    } else {
        let root = project.root.replace('\\', "/").to_lowercase();
        format!("root/{}", root.trim_end_matches('/'))
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct CardPreferences {
    collapsed: BTreeSet<String>,
    // Most recently pinned project first.
    pinned: Vec<String>,
}

impl CardPreferences {
    pub(crate) fn load(state_dir: &Path) -> Self {
        fs::read(state_dir.join(FILE_NAME))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, state_dir: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(self)?;
        let path = state_dir.join(FILE_NAME);
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = File::create(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, &path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result.map_err(Into::into)
    }

    pub(crate) fn is_collapsed(&self, key: &str) -> bool {
        self.collapsed.contains(key)
    }

    pub(crate) fn toggle_collapsed(&mut self, key: &str) {
        if !self.collapsed.remove(key) {
            self.collapsed.insert(key.to_owned());
        }
    }

    pub(crate) fn pin_rank(&self, key: &str) -> Option<usize> {
        self.pinned.iter().position(|pinned| pinned == key)
    }

    pub(crate) fn toggle_pinned(&mut self, key: &str) {
        if let Some(index) = self.pin_rank(key) {
            self.pinned.remove(index);
        } else {
            self.pinned.insert(0, key.to_owned());
        }
    }
}
