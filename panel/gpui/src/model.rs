use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Latest {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Update {
    pub feed: Option<Feed>,
    pub latest: Option<Latest>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Feed {
    pub generated_clock: String,
    pub projects: Vec<Project>,
    pub cancelled: Vec<Ticket>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Project {
    pub name: String,
    pub root: String,
    pub total: usize,
    pub review: usize,
    pub needs_you: usize,
    pub tasks: Vec<Task>,
    pub shown_tasks: usize,
    pub pool: Vec<Ticket>,
    pub shown_pool: usize,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Task {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub arrow: bool,
    pub tickets: Vec<Ticket>,
    pub shown: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Ticket {
    pub id: String,
    pub title: String,
    pub steps: [Step; 5],
    pub resolve: bool,
    pub arrow: bool,
    pub session_id: String,
    #[serde(default)]
    pub session_gone: bool,
    pub note: String,
    #[serde(default)]
    pub show: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Step {
    Done,
    Current,
    Next,
    Todo,
    Landed,
    Unlanded,
}
