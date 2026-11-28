use crate::{
    config::Config,
    feed::Worker,
    host,
    layout::Layout,
    model::{Latest, Project, Step, Task, Ticket, Update},
    native::{self, COMPACT, Geometry, PIN},
};
use futures::{FutureExt, StreamExt, select_biased};
use gpui::{
    AnyView, App, Context, Div, Entity, EventEmitter, FontWeight, Hsla, Image, ScrollHandle,
    SharedString, Stateful, StyleRefinement, Window, WindowAppearance, WindowControlArea, div, img,
    prelude::*, px, rgb,
};
use std::{collections::HashSet, sync::Arc, time::Duration};

const REFRESH_INTERVAL: Duration = Duration::from_secs(15);

pub(crate) struct Dashboard {
    config: Arc<Config>,
    title_icon: Option<Arc<Image>>,
    body: Entity<Board>,
    worker: Option<Worker>,
    clock: String,
    error: Option<String>,
    action: Option<String>,
    latest: Option<Latest>,
    pending: bool,
    refreshing: bool,
    pinned: bool,
    compact: bool,
}

impl Dashboard {
    pub fn new(config: Arc<Config>, geometry: Geometry, cx: &mut Context<Self>) -> Self {
        let body = cx.new(|_| Board {
            config: config.clone(),
            projects: Vec::new(),
            cancelled: Vec::new(),
            received_feed: false,
            expanded: HashSet::new(),
            scroll: ScrollHandle::new(),
        });
        cx.subscribe(&body, |this, _, event: &ActionResult, cx| {
            this.action = Some(event.0.clone());
            cx.notify();
        })
        .detach();
        let mut this = Self {
            config,
            title_icon: native::title_icon(),
            body,
            worker: None,
            clock: String::new(),
            error: None,
            action: None,
            latest: None,
            pending: false,
            refreshing: false,
            pinned: geometry.pinned,
            compact: geometry.compact,
        };
        this.start_feed(cx);
        this
    }

    fn start_feed(&mut self, cx: &mut Context<Self>) {
        match Worker::start(&self.config) {
            Ok((worker, mut events)) => {
                self.worker = Some(worker);
                self.pending = true;
                self.refreshing = true;
                let executor = cx.background_executor().clone();
                cx.spawn(async move |this, cx| {
                    let mut timer = executor.timer(REFRESH_INTERVAL).fuse();
                    loop {
                        select_biased! {
                            event = events.next() => {
                                let Some(event) = event else { break };
                                if this.update(cx, |dashboard, cx| dashboard.receive(event, cx)).is_err() {
                                    return;
                                }
                            }
                            () = timer => {
                                if this.update(cx, |dashboard, cx| dashboard.request_refresh(false, cx)).is_err() {
                                    return;
                                }
                                timer = executor.timer(REFRESH_INTERVAL).fuse();
                            }
                        }
                    }
                    let _ = this.update(cx, |dashboard, cx| {
                        dashboard.worker = None;
                        dashboard.pending = false;
                        dashboard.refreshing = false;
                        dashboard.error = Some("导出器已退出，点刷新可重试".into());
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        if self.worker.is_none() {
            self.start_feed(cx);
            cx.notify();
        } else {
            self.request_refresh(true, cx);
        }
    }

    fn request_refresh(&mut self, show_activity: bool, cx: &mut Context<Self>) {
        if !self.pending {
            let Some(worker) = self.worker.as_mut() else {
                return;
            };
            if let Err(error) = worker.refresh() {
                self.error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
            self.pending = true;
        }
        if show_activity {
            self.refreshing = true;
            cx.notify();
        }
    }

    fn receive(&mut self, event: anyhow::Result<Update>, cx: &mut Context<Self>) {
        let (next_error, mut changed) = match event {
            Ok(Update {
                feed: Some(feed),
                latest,
                error: None,
            }) => {
                let changed = self.clock != feed.generated_clock || self.latest != latest;
                self.clock = feed.generated_clock;
                self.latest = latest;
                self.body.update(cx, |body, cx| {
                    if !body.received_feed
                        || body.projects != feed.projects
                        || body.cancelled != feed.cancelled
                    {
                        body.projects = feed.projects;
                        body.cancelled = feed.cancelled;
                        body.received_feed = true;
                        cx.notify();
                    }
                });
                (None, changed)
            }
            Ok(update) => (
                Some(update.error.unwrap_or_else(|| "导出器未返回数据".into())),
                false,
            ),
            Err(error) => (Some(format!("{error:#}")), false),
        };
        changed |= self.error != next_error || self.refreshing;
        self.error = next_error;
        self.pending = false;
        self.refreshing = false;
        if changed {
            cx.notify();
        }
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::new(window.appearance());
        let refresh = self.refreshing.then_some("刷新中").unwrap_or("刷新");
        let pinned = if self.pinned { "已置顶" } else { "置顶" };
        let compact = if self.compact { "展开" } else { "收起" };
        let clock = match (&self.error, self.clock.is_empty()) {
            (Some(_), true) => "读取失败".to_owned(),
            (Some(_), false) => format!("上次更新 {}", self.clock),
            (None, true) => "等待读取".to_owned(),
            (None, false) => format!("更新于 {}", self.clock),
        };
        let latest = self
            .latest
            .as_ref()
            .map(|ticket| format!("{} · {}", ticket.id, ticket.title));
        let status = self
            .error
            .as_ref()
            .or(if self.compact { latest.as_ref() } else { None });
        let title = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap_2()
            .window_control_area(WindowControlArea::Drag)
            .when_some(self.title_icon.clone(), |title, icon| {
                title.child(img(icon).size(px(16.0)).flex_none())
            })
            .child(
                div()
                    .text_ellipsis()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Cindy Dashboard"),
            );
        let header = div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(46.0))
            .gap_1()
            .px_3()
            .bg(colors.panel)
            .border_b_1()
            .border_color(colors.line)
            .child(title)
            .child(
                button("refresh", refresh, colors)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                button("pin", pinned, colors).on_click(cx.listener(|this, _, window, cx| {
                    this.pinned = !this.pinned;
                    native::post(window, PIN, this.pinned);
                    cx.notify();
                })),
            )
            .child(button("compact", compact, colors).on_click(cx.listener(
                |this, _, window, cx| {
                    this.compact = !this.compact;
                    native::post(window, COMPACT, this.compact);
                    cx.notify();
                },
            )))
            .child(
                button("close", "×", colors)
                    .window_control_area(WindowControlArea::Close)
                    .tooltip(tooltip("关窗并收入托盘", colors)),
            );

        let status_line = div()
            .flex()
            .items_center()
            .h(px(29.0))
            .flex_none()
            .gap_2()
            .px_3()
            .text_size(px(11.5))
            .text_color(colors.muted)
            .child(
                div()
                    .size(px(6.0))
                    .rounded_full()
                    .flex_none()
                    .bg(if self.error.is_some() {
                        colors.orange
                    } else {
                        colors.green
                    }),
            )
            .child(div().flex_none().child(clock))
            .when_some(status, |line, status| {
                line.child(
                    div()
                        .id("feed-status")
                        .min_w_0()
                        .text_ellipsis()
                        .tooltip(tooltip(status.clone(), colors))
                        .child(status.clone()),
                )
            });

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(colors.surface)
            .text_color(colors.text)
            .text_size(px(13.0))
            .child(header)
            .child(status_line)
            .when(!self.compact, |root| {
                root.when_some(self.action.as_ref(), |root, detail| {
                    root.child(
                        div()
                            .id("action-status")
                            .mx_3()
                            .mb_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(colors.highlight)
                            .text_color(colors.blue)
                            .text_size(px(12.0))
                            .text_ellipsis()
                            .tooltip(tooltip(detail.clone(), colors))
                            .child(detail.clone()),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .relative()
                        .overflow_hidden()
                        .child(
                            AnyView::from(self.body.clone())
                                .cached(StyleRefinement::default().size_full()),
                        ),
                )
            })
    }
}

struct ActionResult(String);

struct Board {
    config: Arc<Config>,
    projects: Vec<Project>,
    cancelled: Vec<Ticket>,
    received_feed: bool,
    expanded: HashSet<String>,
    scroll: ScrollHandle,
}

impl EventEmitter<ActionResult> for Board {}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::new(window.appearance());
        let layout = Layout::for_width(f32::from(window.viewport_size().width));
        let groups = self.projects.chunks(layout.columns).map(|projects| {
            let row = div().flex().items_start().w_full().gap_3().children(
                projects
                    .iter()
                    .map(|project| self.project(project, &layout, colors, cx)),
            );
            row.when(projects.len() < layout.columns, |row| {
                row.child(div().flex_1().min_w_0())
            })
        });
        div()
            .id("project-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p_3()
                    .pt_1()
                    .gap_3()
                    .w_full()
                    .when(
                        self.projects.is_empty() && self.cancelled.is_empty(),
                        |body| {
                            body.child(div().p_4().text_color(colors.muted).child(
                                if self.received_feed {
                                    "当前没有工单"
                                } else {
                                    "等待导出器提供数据"
                                },
                            ))
                        },
                    )
                    .children(groups)
                    .when(!self.cancelled.is_empty(), |body| {
                        body.child(self.cancelled(colors, &layout, cx))
                    }),
            )
    }
}

impl Board {
    fn project(
        &self,
        project: &Project,
        layout: &Layout,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = format!("project/{}", project.name);
        let tasks_key = format!("{key}/tasks");
        let pool_key = format!("{key}/pool");
        let tasks_open = self.expanded.contains(&tasks_key);
        let pool_open = self.expanded.contains(&pool_key);
        let name = if project.name.is_empty() {
            "未命名项目"
        } else {
            &project.name
        };
        let header = div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_2()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(colors.muted)
                            .text_size(px(12.0))
                            .child(format!("{} 张", project.total)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(project.needs_you > 0, |row| {
                        row.child(colored_count("需要你出手", project.needs_you, colors))
                    })
                    .when(project.review > 0, |row| {
                        row.child(colored_count("待验收", project.review, colors))
                    }),
            );
        let shown_tasks = if tasks_open {
            project.tasks.len()
        } else {
            project.shown_tasks
        };
        let shown_pool = if pool_open {
            project.pool.len()
        } else {
            project.shown_pool
        };
        let rows = project
            .tasks
            .iter()
            .take(shown_tasks)
            .map(|task| self.task(task, &project.root, &key, layout, colors, cx));
        card(colors)
            .flex_1()
            .min_w_0()
            .child(header)
            .children(rows)
            .when(project.tasks.len() > project.shown_tasks, |card| {
                card.child(self.fold(
                    tasks_key,
                    "其余主任务",
                    project.tasks.len() - project.shown_tasks,
                    colors,
                    cx,
                ))
            })
            .when(!project.pool.is_empty(), |card| {
                card.child(heading("工单池", colors))
                    .children(project.pool.iter().take(shown_pool).map(|ticket| {
                        self.ticket(
                            ticket,
                            &project.root,
                            layout.inline_ticket,
                            false,
                            colors,
                            cx,
                        )
                    }))
                    .when(project.pool.len() > project.shown_pool, |card| {
                        card.child(self.fold(
                            pool_key,
                            "其余池中工单",
                            project.pool.len() - project.shown_pool,
                            colors,
                            cx,
                        ))
                    })
            })
    }

    fn task(
        &self,
        task: &Task,
        root: &str,
        project: &str,
        layout: &Layout,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Div {
        let first = task
            .tickets
            .first()
            .map(|ticket| ticket.id.as_str())
            .unwrap_or_default();
        let key = format!("{project}/task/{}/{first}", task.key);
        let open = self.expanded.contains(&key);
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_h(px(31.0))
                    .px_2()
                    .rounded_md()
                    .bg(colors.highlight)
                    .text_color(colors.blue)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(task.name.clone()),
                    )
                    .when(task.arrow, |row| {
                        row.child(self.arrow(&task.key, format!("{key}/arrow"), false, colors, cx))
                    }),
            )
            .children(
                task.tickets
                    .iter()
                    .filter(|ticket| open || ticket.show)
                    .map(|ticket| {
                        self.ticket(ticket, root, layout.inline_ticket, false, colors, cx)
                    }),
            )
            .when(task.tickets.len() > task.shown, |group| {
                group.child(self.fold(key, "较早工单", task.tickets.len() - task.shown, colors, cx))
            })
    }

    fn cancelled(&self, colors: Colors, layout: &Layout, cx: &mut Context<Self>) -> Div {
        let key = "cancelled".to_owned();
        let open = self.expanded.contains(&key);
        card(colors)
            .child(self.fold(key, "已取消工单", self.cancelled.len(), colors, cx))
            .when(open, |card| {
                card.children(
                    self.cancelled.iter().map(|ticket| {
                        self.ticket(ticket, "", layout.inline_ticket, true, colors, cx)
                    }),
                )
            })
    }

    fn fold(
        &self,
        key: String,
        caption: &str,
        count: usize,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = self.expanded.contains(&key);
        let label = format!("{}  {caption} · {count}", if open { "▾" } else { "▸" });
        button(key.clone(), label, colors)
            .justify_start()
            .w_full()
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.expanded.remove(&key) {
                    this.expanded.insert(key.clone());
                }
                cx.notify();
            }))
    }

    fn arrow(
        &self,
        session: &str,
        key: String,
        cancelled: bool,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let session = session.to_owned();
        button(key, if cancelled { "⊘" } else { "↗" }, colors)
            .w(px(36.0))
            .text_size(px(16.0))
            .tooltip(tooltip("在 Cindy 中打开会话", colors))
            .on_click(cx.listener(move |_, _, _, cx| {
                let detail = match host::open_session(&session) {
                    Ok(_) => "已请求 Cindy 打开会话".into(),
                    Err(error) => format!("{error:#}"),
                };
                cx.emit(ActionResult(detail));
            }))
    }

    fn ticket(
        &self,
        ticket: &Ticket,
        root: &str,
        inline: bool,
        cancelled: bool,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(colors.muted)
                    .child(ticket.id.clone()),
            )
            .child(
                div()
                    .text_color(if cancelled { colors.muted } else { colors.text })
                    .child(ticket.title.clone()),
            )
            .when(!ticket.note.is_empty(), |row| {
                row.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(colors.muted)
                        .child(ticket.note.clone()),
                )
            });
        let mut controls = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .justify_between()
            .child(track(ticket, colors));
        if ticket.resolve {
            let row = ticket.clone();
            let root = root.to_owned();
            controls = controls.child(
                button(format!("resolve/{}", ticket.id), "交回", colors)
                    .tooltip(tooltip("请求打开会话并复制交回文案", colors))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let detail = host::handoff(&row, &root, &this.config, cx);
                        cx.emit(ActionResult(detail));
                    })),
            );
        }
        if ticket.arrow {
            controls = controls.child(self.arrow(
                &ticket.session_id,
                format!("arrow/{}", ticket.id),
                cancelled,
                colors,
                cx,
            ));
        }
        div()
            .flex()
            .gap_2()
            .py_2()
            .border_b_1()
            .border_color(colors.line)
            .when(inline, |row| row.items_center().justify_between())
            .when(!inline, |row| row.flex_col())
            .child(label)
            .child(controls)
    }
}

fn track(ticket: &Ticket, colors: Colors) -> Div {
    const LABELS: [&str; 5] = ["计划", "派发", "执行", "验收", "合并"];
    const GLYPHS: [&str; 5] = ["计", "派", "执", "验", "合"];
    let mut line = div().flex().items_center().flex_none();
    for (index, step) in ticket.steps.iter().enumerate() {
        let (fill, ink, status) = match step {
            Step::Done => (colors.green_soft, colors.green, "已完成"),
            Step::Current => (colors.orange, colors.on_orange, "当前"),
            Step::Next => (colors.highlight, colors.blue, "下一步"),
            Step::Todo => (colors.inactive, colors.muted, "未到"),
            Step::Landed => (colors.highlight, colors.blue, "已经合入，待补记录"),
            Step::Unlanded => (colors.warning_soft, colors.orange, "已记录，提交未合入"),
        };
        if index > 0 {
            line = line.child(div().w(px(6.0)).h(px(1.0)).bg(colors.line));
        }
        line = line.child(
            div()
                .id(SharedString::from(format!("step/{}/{index}", ticket.id)))
                .size(px(21.0))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .bg(fill)
                .child(GLYPHS[index])
                .tooltip(tooltip(format!("{} · {status}", LABELS[index]), colors)),
        );
    }
    line
}

fn card(colors: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(colors.panel)
        .border_1()
        .border_color(colors.line)
        .rounded_xl()
}

fn heading(text: &'static str, colors: Colors) -> Div {
    div()
        .px_2()
        .py_1()
        .text_color(colors.muted)
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn colored_count(name: &str, count: usize, colors: Colors) -> Div {
    div()
        .px_2()
        .py(px(2.0))
        .rounded_md()
        .bg(colors.warning_soft)
        .text_size(px(11.0))
        .text_color(colors.warning_text)
        .child(format!("{name} {count}"))
}

fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    colors: Colors,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_h(px(33.0))
        .px_2()
        .rounded_md()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.blue)
        .cursor_pointer()
        .hover(move |button| button.bg(colors.highlight))
        .child(label.into())
}

fn tooltip(
    label: impl Into<SharedString>,
    colors: Colors,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let label = label.into();
    move |_, app| app.new(|_| Tooltip(label.clone(), colors)).into()
}

struct Tooltip(SharedString, Colors);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(296.0))
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(self.1.line)
            .bg(self.1.panel)
            .text_color(self.1.text)
            .text_size(px(12.0))
            .child(self.0.clone())
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct Colors {
    surface: Hsla,
    panel: Hsla,
    line: Hsla,
    text: Hsla,
    muted: Hsla,
    blue: Hsla,
    highlight: Hsla,
    inactive: Hsla,
    green: Hsla,
    green_soft: Hsla,
    orange: Hsla,
    on_orange: Hsla,
    warning_soft: Hsla,
    warning_text: Hsla,
}

impl Colors {
    fn new(appearance: WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let color = |light, night| Hsla::from(rgb(if dark { night } else { light }));
        Self {
            surface: color(0xf0f3f8, 0x151920),
            panel: color(0xffffff, 0x1d232e),
            line: color(0xe1e7f0, 0x343e4e),
            text: color(0x18233a, 0xf0f3f8),
            muted: color(0x586680, 0xaebad0),
            blue: color(0x2456a7, 0xa8c7ff),
            highlight: color(0xeaf1fd, 0x2b3952),
            inactive: color(0xe9eef5, 0x343e4e),
            green: color(0x166348, 0x9ce3c3),
            green_soft: color(0xe1f2e9, 0x244436),
            orange: color(0xea6b17, 0xea6b17),
            on_orange: color(0x261003, 0x261003),
            warning_soft: color(0xffefdf, 0x4b3528),
            warning_text: color(0x844016, 0xffc295),
        }
    }
}
