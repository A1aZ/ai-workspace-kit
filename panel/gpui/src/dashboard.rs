use crate::{
    card_preferences::{CardPreferences, project_key},
    config::Config,
    feed::Worker,
    host,
    icons::Icon,
    layout::Layout,
    model::{Latest, Project, Step, Task, Ticket, Update},
    native::{self, COMPACT, Geometry, PIN},
};
use futures::{FutureExt, StreamExt, select_biased};
use gpui::{
    AnyView, App, ClickEvent, Context, Div, Entity, EventEmitter, FontWeight, Hsla, Image,
    MouseDownEvent, ScrollHandle, SharedString, Stateful, StyleRefinement, Svg, Transformation,
    Window, WindowAppearance, WindowControlArea, div, img, prelude::*, px, radians, rgb,
};
use std::{collections::HashSet, f32::consts::PI, sync::Arc, time::Duration};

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
        let body = cx.new(|_| Board::new(config.clone()));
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
        let (refresh_id, refresh) = if self.refreshing {
            ("refreshing", "刷新中")
        } else {
            ("refresh", "刷新工单")
        };
        // GPUI keeps an open tooltip with its element ID. Changing the action
        // also changes the ID so a tooltip for the previous action is dropped.
        let (pin_id, pinned) = if self.pinned {
            ("unpin", "取消置顶")
        } else {
            ("pin", "置顶窗口")
        };
        let (compact_id, compact) = if self.compact {
            ("expand", "展开窗口")
        } else {
            ("compact", "收起窗口")
        };
        let clock = match (self.refreshing, &self.error, self.clock.is_empty()) {
            (true, _, _) => "刷新中…".to_owned(),
            (false, Some(_), true) => "读取失败".to_owned(),
            (false, Some(_), false) => format!("上次更新 {}", self.clock),
            (false, None, true) => "等待读取".to_owned(),
            (false, None, false) => format!("更新于 {}", self.clock),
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
        let compact_icon = Icon::CHEVRONS_UP
            .render(16.0, colors.blue)
            .when(self.compact, flip_arrow);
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
                icon_button(
                    refresh_id,
                    Icon::REFRESH.render(16.0, colors.blue),
                    refresh,
                    colors,
                )
                .when(self.refreshing, |button| button.bg(colors.highlight))
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                icon_button(pin_id, Icon::PIN.render(16.0, colors.blue), pinned, colors)
                    .when(self.pinned, |button| button.bg(colors.highlight))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.pinned = !this.pinned;
                        native::post(window, PIN, this.pinned);
                        cx.notify();
                    })),
            )
            .child(
                icon_button(compact_id, compact_icon, compact, colors).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.compact = !this.compact;
                        native::post(window, COMPACT, this.compact);
                        cx.notify();
                    },
                )),
            )
            .child(
                button("close", colors)
                    .child("×")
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
    card_preferences: CardPreferences,
    first_header_click: Option<String>,
    expanded: HashSet<String>,
    scroll: ScrollHandle,
}

impl EventEmitter<ActionResult> for Board {}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::new(window.appearance());
        let layout = Layout::for_width(f32::from(window.viewport_size().width));
        let body = div().flex().flex_col().p_3().pt_1().gap_3().w_full().when(
            self.projects.is_empty() && self.cancelled.is_empty(),
            |body| {
                body.child(
                    div()
                        .p_4()
                        .text_color(colors.muted)
                        .child(if self.received_feed {
                            "当前没有工单"
                        } else {
                            "等待导出器提供数据"
                        }),
                )
            },
        );
        let mut projects: Vec<_> = self
            .projects
            .iter()
            .map(|project| (project, project_key(project)))
            .collect();
        // The feed stays in activity order. A stable sort keeps that order for unpinned cards.
        projects.sort_by_cached_key(|(_, key)| {
            self.card_preferences.pin_rank(key).unwrap_or(usize::MAX)
        });
        let body = if layout.columns == 1 {
            body.children(
                projects
                    .iter()
                    .map(|(project, key)| self.project(project, key, &layout, colors, cx)),
            )
        } else {
            body.children(projects.chunks(layout.columns).map(|projects| {
                let row = div().flex().items_start().w_full().gap_3().children(
                    projects
                        .iter()
                        .map(|(project, key)| self.project(project, key, &layout, colors, cx)),
                );
                row.when(projects.len() < layout.columns, |row| {
                    row.child(div().flex_1().min_w_0())
                })
            }))
        };
        div()
            .id("project-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                // GPUI counts clicks across the window. Each new sequence needs its own header.
                if event.click_count == 1 {
                    this.first_header_click = None;
                }
            }))
            .child(body.when(!self.cancelled.is_empty(), |body| {
                body.child(self.cancelled(colors, &layout, cx))
            }))
    }
}

impl Board {
    fn new(config: Arc<Config>) -> Self {
        Self {
            card_preferences: CardPreferences::load(&config.state_dir),
            config,
            projects: Vec::new(),
            cancelled: Vec::new(),
            received_feed: false,
            first_header_click: None,
            expanded: HashSet::new(),
            scroll: ScrollHandle::new(),
        }
    }

    fn project(
        &self,
        project: &Project,
        key: &str,
        layout: &Layout,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let collapsed = self.card_preferences.is_collapsed(key);
        let pinned = self.card_preferences.pin_rank(key).is_some();
        let name = if project.name.is_empty() {
            "未命名项目"
        } else {
            &project.name
        };
        let title = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(17.0))
                    .line_height(px(22.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.to_owned()),
            )
            .child(self.project_pin_button(key, pinned, colors, cx))
            .child(self.project_fold_button(key, collapsed, colors, cx));
        let counts = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .text_color(colors.muted)
                    .text_size(px(12.0))
                    .child(format!("{} 张", project.total)),
            )
            .when(project.needs_you > 0, |row| {
                row.child(colored_count("需要你出手", project.needs_you, colors))
            })
            .when(project.review > 0, |row| {
                row.child(colored_count("待验收", project.review, colors))
            });
        #[cfg(test)]
        let title = layout_tests::measure_card(title, &format!("{name}/title"), cx);
        #[cfg(test)]
        let counts = layout_tests::measure_card(counts, &format!("{name}/counts"), cx);
        let header_key = key.to_owned();
        let header = div()
            .id(SharedString::from(format!("project-header/{key}")))
            .flex()
            .flex_col()
            .gap_1()
            .when(!collapsed, |header| header.pb_2())
            .child(title)
            .child(counts)
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if !event.standard_click() {
                    return;
                }
                let first = this.first_header_click.take();
                match event.click_count() {
                    1 => this.first_header_click = Some(header_key.clone()),
                    2 if first.as_deref() == Some(header_key.as_str()) => {
                        this.toggle_project_collapsed(&header_key, cx);
                    }
                    _ => {}
                }
            }));
        let card = card(colors)
            .when(layout.columns > 1, |card| card.flex_1())
            .min_w_0()
            .child(header)
            .when(!collapsed, |card| {
                self.project_body(card, project, key, layout, colors, cx)
            });
        #[cfg(test)]
        let card = layout_tests::measure_card(card, &project.name, cx);
        card
    }

    fn project_pin_button(
        &self,
        key: &str,
        pinned: bool,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hint = if pinned {
            "取消置顶项目卡"
        } else {
            "置顶项目卡"
        };
        let icon = Icon::PIN.render(16.0, if pinned { colors.blue } else { colors.muted });
        let action = if pinned { "unpin" } else { "pin" };
        let id = format!("project-{action}/{key}");
        let key = key.to_owned();
        icon_button(id, icon, hint, colors)
            .w(px(32.0))
            .when(pinned, |button| button.bg(colors.highlight))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.card_preferences.toggle_pinned(&key);
                this.save_card_preferences(cx);
            }))
    }

    fn project_fold_button(
        &self,
        key: &str,
        collapsed: bool,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hint = if collapsed {
            "展开项目卡"
        } else {
            "收起项目卡"
        };
        let icon = Icon::CHEVRON_DOWN
            .render(16.0, colors.blue)
            .when(!collapsed, flip_arrow);
        let action = if collapsed { "expand" } else { "collapse" };
        let id = format!("project-{action}/{key}");
        let key = key.to_owned();
        icon_button(id, icon, hint, colors)
            .w(px(32.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_project_collapsed(&key, cx);
            }))
    }

    fn toggle_project_collapsed(&mut self, key: &str, cx: &mut Context<Self>) {
        self.card_preferences.toggle_collapsed(key);
        self.save_card_preferences(cx);
    }

    fn save_card_preferences(&self, cx: &mut Context<Self>) {
        if let Err(error) = self.card_preferences.save(&self.config.state_dir) {
            cx.emit(ActionResult(format!("无法保存项目卡偏好：{error:#}")));
        }
        cx.notify();
    }

    fn project_body(
        &self,
        card: Div,
        project: &Project,
        key: &str,
        layout: &Layout,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Div {
        let tasks_key = format!("{key}/tasks");
        let pool_key = format!("{key}/pool");
        let (shown_tasks, extra_tasks) = project
            .tasks
            .split_at(project.shown_tasks.min(project.tasks.len()));
        let tasks_open = self.expanded.contains(&tasks_key);
        let shown_pool = if self.expanded.contains(&pool_key) {
            project.pool.len()
        } else {
            project.shown_pool.min(project.pool.len())
        };
        card.children(
            shown_tasks
                .iter()
                .map(|task| self.task(task, &project.root, key, layout, colors, cx)),
        )
        .when(!extra_tasks.is_empty(), |card| {
            card.child(self.chevron_fold(
                tasks_key,
                "其余主任务",
                extra_tasks.len(),
                "个",
                colors,
                cx,
            ))
            .when(tasks_open, |card| {
                card.children(
                    extra_tasks
                        .iter()
                        .map(|task| self.task(task, &project.root, key, layout, colors, cx)),
                )
            })
        })
        .when(!project.pool.is_empty(), |card| {
            card.child(heading("工单池", colors))
                .children(project.pool.iter().take(shown_pool).enumerate().map(
                    |(index, ticket)| {
                        self.ticket(
                            ticket,
                            &project.root,
                            layout.inline_ticket,
                            false,
                            index + 1 < shown_pool,
                            colors,
                            cx,
                        )
                    },
                ))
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
    ) -> impl IntoElement + use<> {
        let first = task
            .tickets
            .first()
            .map(|ticket| ticket.id.as_str())
            .unwrap_or_default();
        let key = format!("{project}/task/{}/{first}", task.key);
        let open = self.expanded.contains(&key);
        let mut rows = task_rows(task, open).peekable();
        let task_view = div()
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
            .children(std::iter::from_fn(|| {
                Some(match rows.next()? {
                    TaskRow::Ticket(ticket) => self
                        .ticket(
                            ticket,
                            root,
                            layout.inline_ticket,
                            false,
                            matches!(rows.peek(), Some(TaskRow::Ticket(_))),
                            colors,
                            cx,
                        )
                        .into_any_element(),
                    TaskRow::Older(count) => self
                        .chevron_fold(key.clone(), "较早工单", count, "张", colors, cx)
                        .into_any_element(),
                })
            }));
        #[cfg(test)]
        let task_view = layout_tests::measure_card(task_view, &task.name, cx);
        task_view
    }

    fn cancelled(&self, colors: Colors, layout: &Layout, cx: &mut Context<Self>) -> Div {
        let key = "cancelled".to_owned();
        let open = self.expanded.contains(&key);
        card(colors)
            .child(self.fold(key, "已取消工单", self.cancelled.len(), colors, cx))
            .when(open, |card| {
                card.children(self.cancelled.iter().map(|ticket| {
                    self.ticket(ticket, "", layout.inline_ticket, true, true, colors, cx)
                }))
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
        self.fold_button(key, colors, cx).child(label)
    }

    fn chevron_fold(
        &self,
        key: String,
        caption: &str,
        count: usize,
        unit: &str,
        colors: Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = self.expanded.contains(&key);
        let action = if open { "收起" } else { "展开" };
        self.fold_button(key, colors, cx)
            .gap_1()
            .child(
                Icon::CHEVRON_DOWN
                    .render(13.0, colors.blue)
                    .when(open, flip_arrow),
            )
            .child(format!("{action}{caption}（{count} {unit}）"))
    }

    fn fold_button(&self, key: String, colors: Colors, cx: &mut Context<Self>) -> Stateful<Div> {
        button(key.clone(), colors)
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
        button(key, colors)
            .size(px(44.0))
            .text_size(px(16.0))
            .child(if cancelled { "⊘" } else { "↗" })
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
        divider: bool,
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
        let mut actions = div().flex().flex_none().items_center().gap_1();
        if ticket.resolve {
            let hint = host::handoff_hint(ticket, root);
            let row = ticket.clone();
            let root = root.to_owned();
            actions = actions.child(
                icon_button(
                    format!("resolve/{}", ticket.id),
                    Icon::BUG_OFF.render(18.0, colors.blue),
                    hint,
                    colors,
                )
                .h(px(44.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let detail = host::handoff(&row, &root, &this.config, cx);
                    cx.emit(ActionResult(detail));
                })),
            );
        }
        if ticket.arrow {
            actions = actions.child(self.arrow(
                &ticket.session_id,
                format!("arrow/{}", ticket.id),
                cancelled,
                colors,
                cx,
            ));
        }
        let controls = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .justify_between()
            .child(track(ticket, colors))
            .when(ticket.resolve || ticket.arrow, |row| row.child(actions));
        let row = div()
            .flex()
            .gap_2()
            .py_2()
            .when(divider, |row| row.border_b_1().border_color(colors.line))
            .when(inline, |row| row.items_center().justify_between())
            .when(!inline, |row| row.flex_col())
            .child(label)
            .child(controls);
        #[cfg(test)]
        let row = layout_tests::record_divider(row, &ticket.id, cx);
        row
    }
}

enum TaskRow<'a> {
    Ticket(&'a Ticket),
    Older(usize),
}

fn task_rows(task: &Task, open: bool) -> impl Iterator<Item = TaskRow<'_>> {
    let newer = task.tickets.iter().filter(|ticket| ticket.show);
    let older = task.tickets.iter().filter(|ticket| !ticket.show);
    let count = older.clone().count();
    newer
        .map(TaskRow::Ticket)
        .chain((count > 0).then_some(TaskRow::Older(count)))
        .chain(older.filter(move |_| open).map(TaskRow::Ticket))
}

const STEPS: [(&str, Icon); 5] = [
    ("计划", Icon::CHECKLIST),
    ("派发", Icon::SEND),
    ("执行", Icon::PLAY),
    ("验收", Icon::CHECK),
    ("合并", Icon::MERGE),
];
const REVIEW_STEP: usize = 3;

fn step_status(index: usize, step: Step) -> &'static str {
    match step {
        Step::Done => "已完成",
        Step::Current if index == REVIEW_STEP => "待验收",
        Step::Current => "当前",
        Step::Next => "下一步",
        Step::Todo => "未到",
        Step::Landed => "已经合入，待补记录",
        Step::Unlanded => "已记录，提交未合入",
    }
}

fn track(ticket: &Ticket, colors: Colors) -> Div {
    let mut line = div().flex().items_center().flex_none();
    for (index, ((label, icon), step)) in STEPS.into_iter().zip(ticket.steps).enumerate() {
        let status = step_status(index, step);
        let (fill, ink) = match step {
            Step::Done => (colors.green_soft, colors.green),
            Step::Current => (colors.orange, colors.on_orange),
            Step::Next | Step::Landed => (colors.highlight, colors.blue),
            Step::Todo => (colors.inactive, colors.muted),
            Step::Unlanded => (colors.warning_soft, colors.warning_text),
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
                .bg(fill)
                .child(icon.render(13.0, ink))
                .tooltip(tooltip(format!("{label} · {status}"), colors)),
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
        .flex_none()
        .px_2()
        .py(px(2.0))
        .rounded_md()
        .bg(colors.warning_soft)
        .text_size(px(11.0))
        .text_color(colors.warning_text)
        .child(format!("{name} {count}"))
}

fn button(id: impl Into<SharedString>, colors: Colors) -> Stateful<Div> {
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
}

fn icon_button(
    id: impl Into<SharedString>,
    icon: Svg,
    hint: &'static str,
    colors: Colors,
) -> Stateful<Div> {
    button(id, colors)
        .w(px(44.0))
        .child(icon)
        .tooltip(tooltip(hint, colors))
}

fn flip_arrow(icon: Svg) -> Svg {
    icon.with_transformation(Transformation::rotate(radians(PI)))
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

#[cfg(test)]
#[path = "dashboard_layout_tests.rs"]
mod layout_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn task(tickets: &[(&str, bool)], shown: usize) -> Task {
        let tickets: Vec<_> = tickets
            .iter()
            .map(|(id, show)| serde_json::json!({
                "id": id, "title": "", "steps": ["todo", "todo", "todo", "todo", "todo"], "resolve": false,
                "arrow": false, "sessionId": "", "note": "", "show": show,
            }))
            .collect();
        serde_json::from_value(serde_json::json!({
            "key": "test-task", "name": "测试主任务", "tickets": tickets, "shown": shown,
        }))
        .unwrap()
    }

    fn rows(task: &Task, open: bool) -> Vec<&str> {
        task_rows(task, open)
            .map(|row| match row {
                TaskRow::Ticket(ticket) => ticket.id.as_str(),
                TaskRow::Older(count) => {
                    assert_eq!(count, 2);
                    "fold"
                }
            })
            .collect()
    }

    #[test]
    fn keeps_the_older_ticket_button_between_marked_rows_and_history() {
        let task = task(
            &[
                ("recent", true),
                ("old-a", false),
                ("running", true),
                ("old-b", false),
            ],
            2,
        );
        assert_eq!(rows(&task, false), ["recent", "running", "fold"]);
        assert_eq!(
            rows(&task, true),
            ["recent", "running", "fold", "old-a", "old-b"]
        );
    }

    #[test]
    fn counts_older_tickets_from_the_marks() {
        let task = task(&[("old-a", false), ("recent", true), ("old-b", false)], 3);
        assert_eq!(rows(&task, false), ["recent", "fold"]);
    }

    #[test]
    fn has_no_older_ticket_button_without_older_rows() {
        let all_recent = task(&[("recent", true)], 0);
        let empty = task(&[], 0);
        for open in [false, true] {
            assert_eq!(rows(&all_recent, open), ["recent"]);
            assert!(rows(&empty, open).is_empty());
        }
    }

    #[test]
    fn review_and_merge_tooltips_describe_feed_states() {
        assert_eq!(step_status(3, Step::Current), "待验收");
        assert_eq!(step_status(2, Step::Current), "当前");
        assert_eq!(step_status(4, Step::Landed), "已经合入，待补记录");
        assert_eq!(step_status(4, Step::Unlanded), "已记录，提交未合入");
    }
}
