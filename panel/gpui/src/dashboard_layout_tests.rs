use super::{Board, Config, Dashboard, Project, Step, Task, Ticket, Update};
use crate::model::Feed;
use crate::{icons::Icons, native};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AnyWindowHandle, App, Application, AsyncApp, Bounds, Div, Global, Pixels, Point, ScrollHandle,
    SharedString, Stateful, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, point,
    prelude::*, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::RefCell, collections::HashMap, fs, path::PathBuf, rc::Rc, sync::Arc};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendMessageW,
        SetWindowPos, WM_LBUTTONDOWN, WM_LBUTTONUP,
    },
};

#[derive(Debug)]
struct CardBounds {
    outer: Bounds<Pixels>,
    children: Vec<Bounds<Pixels>>,
}

#[derive(Default)]
struct CardMeasurements {
    elements: RefCell<HashMap<String, ScrollHandle>>,
    dividers: RefCell<HashMap<String, bool>>,
}

impl Global for CardMeasurements {}

pub(super) fn measure_card(card: Div, name: &str, cx: &App) -> Stateful<Div> {
    // A scroll handle records prepaint bounds even with the card's default overflow style.
    let handle = ScrollHandle::new();
    if let Some(measurements) = cx.try_global::<CardMeasurements>() {
        measurements
            .elements
            .borrow_mut()
            .insert(name.into(), handle.clone());
    }
    card.id(SharedString::from(format!("layout-test/{name}")))
        .track_scroll(&handle)
}

pub(super) fn record_divider(mut row: Div, id: &str, cx: &App) -> Div {
    if let Some(measurements) = cx.try_global::<CardMeasurements>() {
        let border = row.style().border_widths.bottom;
        measurements
            .dividers
            .borrow_mut()
            .insert(id.into(), border.is_some_and(|width| !width.is_zero()));
    }
    row
}

const FIRST_PROJECT: &str = "跨平台工作台与长标题布局回归测试项目";
const SECOND_PROJECT: &str = "每周报告工具";
const THIRD_PROJECT: &str = "数据对账";
const TASK_NAME: &str = "核对工作台在不同窗口尺寸下的项目卡和主任务排列";
const TEST_HEIGHT: f32 = 1400.0;

fn ticket(id: &str, title: &str) -> Ticket {
    Ticket {
        id: id.into(),
        title: title.into(),
        steps: [
            Step::Done,
            Step::Current,
            Step::Todo,
            Step::Todo,
            Step::Todo,
        ],
        resolve: false,
        arrow: true,
        session_id: format!("fixture-{id}"),
        session_gone: false,
        note: String::new(),
        show: true,
    }
}

fn projects() -> Vec<Project> {
    vec![
        Project {
            name: FIRST_PROJECT.into(),
            root: "C:/fixture/workbench".into(),
            total: 7,
            review: 3,
            needs_you: 2,
            tasks: vec![Task {
                key: "fixture-task".into(),
                name: TASK_NAME.into(),
                arrow: true,
                tickets: vec![
                    ticket("LAYOUT-01", "检查带长标题的工单在窄窗里的换行和留白"),
                    ticket("LAYOUT-04", "检查另一条近期工单"),
                    Ticket {
                        show: false,
                        ..ticket("LAYOUT-05", "第一条较早工单")
                    },
                    Ticket {
                        show: false,
                        ..ticket("LAYOUT-06", "第二条较早工单")
                    },
                ],
            }],
            shown_tasks: 1,
            pool: vec![
                Ticket {
                    resolve: true,
                    arrow: false,
                    session_id: String::new(),
                    ..ticket("LAYOUT-02", "核对工单池的操作按钮与下方项目卡的位置")
                },
                ticket("LAYOUT-07", "第二条池中工单"),
                ticket("LAYOUT-08", "第三条池中工单"),
            ],
            shown_pool: 1,
        },
        Project {
            name: SECOND_PROJECT.into(),
            root: "C:/fixture/reports".into(),
            total: 1,
            review: 0,
            needs_you: 0,
            tasks: vec![],
            shown_tasks: 0,
            pool: vec![ticket("LAYOUT-03", "整理本周的合成测试结果")],
            shown_pool: 1,
        },
        Project {
            name: THIRD_PROJECT.into(),
            root: String::new(),
            total: 1,
            review: 1,
            needs_you: 0,
            tasks: vec![],
            shown_tasks: 0,
            pool: vec![ticket("LAYOUT-09", "核对三张项目卡的活动顺序")],
            shown_pool: 1,
        },
    ]
}

fn dashboard(cx: &mut App, state_dir: PathBuf) -> gpui::Entity<Dashboard> {
    // Supply the model directly so the test never loads configuration or starts a worker.
    let config = Arc::new(Config {
        python: Default::default(),
        worker: Default::default(),
        producer: None,
        export: None,
        cindy_data: None,
        cindy_exe: None,
        workspace: None,
        state_dir,
        instance: "layout-test".into(),
    });
    let body = cx.new(|_| {
        let mut board = Board::new(config.clone());
        board.projects = projects();
        board.received_feed = true;
        board
    });
    cx.new(|_| Dashboard {
        config,
        title_icon: None,
        body,
        worker: None,
        clock: "12:34:56".into(),
        error: None,
        action: None,
        latest: None,
        pending: false,
        refreshing: false,
        pinned: false,
        compact: false,
    })
}

#[derive(Debug)]
struct Frame {
    width: Pixels,
    scale_factor: f32,
    cards: HashMap<String, CardBounds>,
    dividers: HashMap<String, bool>,
}

type BoardWindow = WindowHandle<Dashboard>;

fn open_board(cx: &mut App, width: f32, state_dir: PathBuf) -> Result<BoardWindow> {
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(width), px(TEST_HEIGHT)),
            })),
            show: false,
            focus: false,
            kind: WindowKind::PopUp,
            titlebar: None,
            ..Default::default()
        },
        |_, cx| dashboard(cx, state_dir),
    )?;
    handle.update(cx, |_, window, _| {
        window.resize(size(px(width), px(TEST_HEIGHT)));
    })?;
    Ok(handle)
}

fn measure(window: &mut Window, cx: &mut App) -> Frame {
    let measurements = cx.global::<CardMeasurements>();
    measurements.elements.borrow_mut().clear();
    measurements.dividers.borrow_mut().clear();
    window.refresh();
    window.draw(cx).clear();
    let measurements = cx.global::<CardMeasurements>();
    Frame {
        width: window.viewport_size().width,
        scale_factor: window.scale_factor(),
        cards: measurements
            .elements
            .take()
            .into_iter()
            .map(|(name, handle)| {
                let bounds = CardBounds {
                    outer: handle.bounds(),
                    children: (0..handle.children_count())
                        .map(|index| handle.bounds_for_item(index).unwrap())
                        .collect(),
                };
                (name, bounds)
            })
            .collect(),
        dividers: measurements.dividers.take(),
    }
}

fn with_boards<T: 'static>(
    scenario: impl FnOnce(&mut AsyncApp, [BoardWindow; 2], PathBuf) -> Result<T> + 'static,
) -> T {
    native::setup_dpi();
    let state_dir = std::env::temp_dir().join(format!(
        "cindy-dashboard-cards-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    fs::create_dir(&state_dir).expect("create isolated test state directory");
    let test_state = state_dir.clone();
    let result = Rc::new(RefCell::new(None));
    let output = result.clone();
    Application::new().with_assets(Icons).run(move |cx| {
        cx.set_global(CardMeasurements::default());
        let windows = [
            open_board(cx, 320.0, test_state.clone()),
            open_board(cx, 900.0, test_state.clone()),
        ];
        // Windows queues both resizes on this same foreground executor.
        cx.spawn(async move |cx| {
            let outcome = (|| {
                let [narrow, wide] = windows;
                scenario(cx, [narrow?, wide?], test_state)
            })();
            output.replace(Some(outcome));
            cx.update(|cx| cx.quit())
                .expect("layout test app closed early");
        })
        .detach();
    });
    fs::remove_dir_all(state_dir).expect("remove isolated test state directory");
    result.take().expect("layout test did not draw").unwrap()
}

fn capture(handle: BoardWindow, cx: &mut AsyncApp) -> Result<Frame> {
    AnyWindowHandle::from(handle).update(cx, |_, window, cx| measure(window, cx))
}

fn native_target(handle: BoardWindow, cx: &mut AsyncApp) -> Result<(HWND, f32)> {
    handle.update(cx, |_, window, _| {
        let handle = window
            .window_handle()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            anyhow::bail!("expected a Win32 Dashboard window");
        };
        Ok((HWND(raw.hwnd.get() as *mut _), window.scale_factor()))
    })?
}

fn click(handle: BoardWindow, bounds: Bounds<Pixels>, cx: &mut AsyncApp) -> Result<Frame> {
    click_at(handle, bounds.center(), 1, cx)
}

fn click_at(
    handle: BoardWindow,
    point: Point<Pixels>,
    clicks: usize,
    cx: &mut AsyncApp,
) -> Result<Frame> {
    let (hwnd, scale) = native_target(handle, cx)?;
    let x = (f32::from(point.x) * scale).round() as isize;
    let y = (f32::from(point.y) * scale).round() as isize;
    let position = LPARAM(x | (y << 16));
    // GPUI's Win32 backend counts consecutive button-down messages for client clicks.
    // Dispatch directly to the hidden HWND outside the GPUI App borrow.
    for _ in 0..clicks {
        unsafe {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(position));
            SendMessageW(hwnd, WM_LBUTTONUP, None, Some(position));
        }
    }
    capture(handle, cx)
}

fn resize(handle: BoardWindow, width: f32, cx: &mut AsyncApp) -> Result<Frame> {
    let (hwnd, scale) = native_target(handle, cx)?;
    let mut outer = RECT::default();
    let mut client = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut outer)?;
        GetClientRect(hwnd, &mut client)?;
        let frame_width = (outer.right - outer.left) - (client.right - client.left);
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            (width * scale).round() as i32 + frame_width,
            outer.bottom - outer.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    let frame = capture(handle, cx)?;
    ensure!((f32::from(frame.width) - width).abs() <= 1.0);
    Ok(frame)
}

fn control(frame: &Frame, project: &str, index: usize) -> Result<Bounds<Pixels>> {
    let title = &frame.cards[&format!("{project}/title")];
    ensure!(
        title.children.len() == 3,
        "expected project name and two independent card controls"
    );
    Ok(title.children[index])
}

fn project_order(frame: &Frame) -> [&'static str; 3] {
    let mut names = [FIRST_PROJECT, SECOND_PROJECT, THIRD_PROJECT];
    names.sort_by_key(|name| {
        let bounds = frame.cards[*name].outer;
        (bounds.top(), bounds.left())
    });
    names
}

fn is_collapsed(frame: &Frame, project: &str) -> bool {
    frame.cards[project].children.len() == 1
}

fn check_ticket_dividers(cx: &mut AsyncApp, narrow: BoardWindow) -> Result<()> {
    let initial = capture(narrow, cx)?;
    let history = click(narrow, initial.cards[TASK_NAME].children[3], cx)?;
    let full_pool = click(
        narrow,
        *history.cards[FIRST_PROJECT].children.last().unwrap(),
        cx,
    )?;
    let reset = click(narrow, full_pool.cards[TASK_NAME].children[3], cx)?;
    let reset_pool = click(
        narrow,
        *reset.cards[FIRST_PROJECT].children.last().unwrap(),
        cx,
    )?;
    eprintln!(
        "Narrow ticket dividers: initial={:?}, history={:?}, pool={:?}",
        initial.dividers, history.dividers, full_pool.dividers
    );
    ensure!(
        initial.dividers
            == HashMap::from([
                ("LAYOUT-01".into(), true),
                ("LAYOUT-04".into(), false),
                ("LAYOUT-02".into(), false),
                ("LAYOUT-03".into(), false),
                ("LAYOUT-09".into(), false),
            ]),
        "trailing ticket rows should have no bottom divider, got {:?}",
        initial.dividers
    );
    ensure!(history.dividers.get("LAYOUT-05") == Some(&true));
    ensure!(history.dividers.get("LAYOUT-06") == Some(&false));
    ensure!(full_pool.dividers.get("LAYOUT-02") == Some(&true));
    ensure!(full_pool.dividers.get("LAYOUT-07") == Some(&true));
    ensure!(full_pool.dividers.get("LAYOUT-08") == Some(&false));
    ensure!(!reset.dividers.contains_key("LAYOUT-05"));
    ensure!(reset.dividers.get("LAYOUT-04") == Some(&false));
    ensure!(!reset_pool.dividers.contains_key("LAYOUT-07"));
    ensure!(reset_pool.dividers.get("LAYOUT-02") == Some(&false));
    Ok(())
}

fn replace_projects(handle: BoardWindow, projects: Vec<Project>, cx: &mut AsyncApp) -> Result<()> {
    handle.update(cx, |dashboard, _, cx| {
        dashboard.receive(
            Ok(Update {
                feed: Some(Feed {
                    generated_clock: "12:34:57".into(),
                    projects,
                    cancelled: vec![],
                }),
                latest: None,
                error: None,
            }),
            cx,
        );
    })
}

fn check_header_double_clicks(
    cx: &mut AsyncApp,
    window: BoardWindow,
    project: &str,
    state_dir: PathBuf,
) -> Result<()> {
    let initial = capture(window, cx)?;
    let width = f32::from(initial.width);
    let counts_id = format!("{project}/counts");
    let title = control(&initial, project, 0)?.center();
    let single_title = click_at(window, title, 1, cx)?;
    ensure!(
        !is_collapsed(&single_title, project),
        "one title click folded {project}"
    );
    let count = single_title.cards[&counts_id].children[0].center();
    let single_count = click_at(window, count, 1, cx)?;
    ensure!(
        !is_collapsed(&single_count, project),
        "one count click folded {project}"
    );

    let closed = click_at(window, title, 2, cx)?;
    ensure!(
        is_collapsed(&closed, project),
        "two title clicks did not fold {project} at {width}px"
    );
    for other in project_order(&closed)
        .into_iter()
        .filter(|name| *name != project)
    {
        ensure!(
            !is_collapsed(&closed, other),
            "folding {project} also folded {other}"
        );
    }
    let count = closed.cards[&counts_id].children[0].center();
    let open = click_at(window, count, 2, cx)?;
    ensure!(
        !is_collapsed(&open, project),
        "two count clicks did not open {project} at {width}px"
    );

    let counts = &open.cards[&counts_id];
    let blank = point(
        counts.outer.right() - px(4.0),
        counts.children[0].center().y,
    );
    ensure!(counts.children.iter().all(|count| !count.contains(&blank)));
    let closed = click_at(window, blank, 2, cx)?;
    ensure!(
        is_collapsed(&closed, project),
        "two clicks on blank header space did not fold {project}"
    );

    let mut refreshed = projects();
    refreshed.rotate_right(1);
    replace_projects(window, refreshed, cx)?;
    let refreshed = capture(window, cx)?;
    ensure!(
        is_collapsed(&refreshed, project),
        "refresh lost the collapsed card"
    );
    let reopened = cx.update(|cx| open_board(cx, width, state_dir))??;
    let reopened = capture(reopened, cx)?;
    ensure!(
        is_collapsed(&reopened, project),
        "reopening lost the collapsed card"
    );

    let restored = click_at(window, control(&refreshed, project, 0)?.center(), 2, cx)?;
    ensure!(!is_collapsed(&restored, project));
    eprintln!(
        "At {width}px, single clicks kept {project} open, double clicks toggled its header, and refresh and reopen preserved the fold"
    );
    Ok(())
}

#[test]
fn project_header_double_clicks_toggle_and_persist_each_card() {
    let (narrow, wide) = with_boards(|cx, [narrow, wide], state_dir| {
        Ok((
            check_header_double_clicks(cx, narrow, FIRST_PROJECT, state_dir.clone()),
            check_header_double_clicks(cx, wide, SECOND_PROJECT, state_dir),
        ))
    });
    assert!(
        narrow.is_ok() && wide.is_ok(),
        "narrow: {narrow:?}; wide: {wide:?}"
    );
}

#[test]
fn project_header_buttons_stay_independent_during_rapid_clicks() {
    with_boards(|cx, windows, _| {
        for window in windows {
            let initial = capture(window, cx)?;
            let arrow = control(&initial, FIRST_PROJECT, 2)?;
            let closed = click(window, arrow, cx)?;
            ensure!(
                is_collapsed(&closed, FIRST_PROJECT),
                "the arrow did not fold the card"
            );
            let open = click(window, arrow, cx)?;
            ensure!(
                !is_collapsed(&open, FIRST_PROJECT),
                "the second arrow click did not reopen the card"
            );
            let pin = control(&open, FIRST_PROJECT, 1)?.center();
            let after_pin = click_at(window, pin, 2, cx)?;
            ensure!(
                !is_collapsed(&after_pin, FIRST_PROJECT),
                "two pin clicks folded the card"
            );
        }

        let wide = windows[1];
        let long_name = FIRST_PROJECT.repeat(3);
        let mut reordered = projects();
        reordered[0].name = long_name.clone();
        reordered.swap(0, 1);
        replace_projects(wide, reordered, cx)?;
        let before = capture(wide, cx)?;
        let pin = control(&before, &long_name, 1)?;
        let short_pin = control(&before, SECOND_PROJECT, 1)?;
        let short_header = before.cards[SECOND_PROJECT].children[0];
        let top = pin.top().max(short_pin.bottom());
        let bottom = pin.bottom().min(short_header.bottom());
        ensure!(
            bottom - top > px(4.0),
            "fixture needs the long card's pin to overlap the short header vertically"
        );
        let position = point(pin.center().x, (top + bottom) / 2.0);

        let moved = click_at(wide, position, 1, cx)?;
        ensure!(moved.cards[&long_name].outer.left() < moved.cards[SECOND_PROJECT].outer.left());
        ensure!(moved.cards[SECOND_PROJECT].children[0].contains(&position));
        ensure!(!control(&moved, SECOND_PROJECT, 1)?.contains(&position));
        ensure!(!control(&moved, SECOND_PROJECT, 2)?.contains(&position));
        let after = click_at(wide, position, 1, cx)?;
        ensure!(
            !is_collapsed(&after, SECOND_PROJECT),
            "the second click at the old pin position folded the other card"
        );
        ensure!(
            !is_collapsed(&after, &long_name),
            "the pin click folded its own card"
        );
        eprintln!(
            "Rapid arrow and pin clicks stayed independent in both widths, including a second click at the pin's old position on another card's header"
        );
        Ok(())
    });
}

fn check_extra_main_tasks(cx: &mut AsyncApp, window: BoardWindow) -> Result<()> {
    let mut overflow = projects();
    let first = &mut overflow[0];
    let extras = ["补充界面测试", "整理归档记录"];
    for (name, id) in ["核对测试数据", "整理项目工单"]
        .into_iter()
        .chain(extras)
        .zip(["LAYOUT-10", "LAYOUT-11", "LAYOUT-12", "LAYOUT-13"])
    {
        first.tasks.push(Task {
            key: format!("fixture-{id}"),
            name: name.into(),
            arrow: false,
            tickets: vec![ticket(id, name)],
        });
    }
    first.total += 4;
    first.shown_tasks = 3;
    replace_projects(window, overflow, cx)?;
    let closed = capture(window, cx)?;
    let fold = closed.cards[FIRST_PROJECT].children[4];
    ensure!(closed.cards["整理项目工单"].outer.bottom() < fold.top());
    ensure!(extras.iter().all(|name| !closed.cards.contains_key(*name)));

    let open = click(window, fold, cx)?;
    let open_fold = open.cards[FIRST_PROJECT].children[4];
    ensure!(
        open_fold == fold,
        "main-task fold moved on expansion: closed={fold:?}, open={open_fold:?}"
    );
    ensure!(open.cards[extras[0]].outer.top() > fold.bottom());
    ensure!(open.cards[extras[1]].outer.top() > open.cards[extras[0]].outer.bottom());
    ensure!(open.cards[FIRST_PROJECT].children[7].top() > open.cards[extras[1]].outer.bottom());
    ensure!(!open.dividers.contains_key("LAYOUT-05"));
    ensure!(!open.dividers.contains_key("LAYOUT-07"));

    let older = click(window, open.cards[TASK_NAME].children[3], cx)?;
    ensure!(older.dividers.contains_key("LAYOUT-05"));
    let fold_with_older = older.cards[FIRST_PROJECT].children[4];
    ensure!(older.cards[extras[0]].outer.top() > fold_with_older.bottom());
    let closed = click(window, fold_with_older, cx)?;
    ensure!(closed.cards[FIRST_PROJECT].children[4] == fold_with_older);
    ensure!(extras.iter().all(|name| !closed.cards.contains_key(*name)));
    ensure!(closed.dividers.contains_key("LAYOUT-05"));
    let reset = click(window, closed.cards[TASK_NAME].children[3], cx)?;
    ensure!(reset.cards[FIRST_PROJECT].children[4] == fold);
    eprintln!(
        "At {:?} logical width the main-task fold stayed at {fold:?}; two additional tasks appeared below it and the older-ticket fold remained independent",
        reset.width
    );
    replace_projects(window, projects(), cx)
}

fn check_project_controls(
    cx: &mut AsyncApp,
    narrow: BoardWindow,
    state_dir: PathBuf,
) -> Result<()> {
    let initial = capture(narrow, cx)?;
    let fold = control(&initial, FIRST_PROJECT, 2)?;
    let pin = control(&initial, FIRST_PROJECT, 1)?;
    ensure!(pin.right() < fold.left(), "card controls overlap");
    ensure!(project_order(&initial) == [FIRST_PROJECT, SECOND_PROJECT, THIRD_PROJECT]);
    ensure!(
        initial.cards[FIRST_PROJECT].children.len() > 1,
        "new cards start expanded"
    );
    let history = click(narrow, initial.cards[TASK_NAME].children[3], cx)?;
    ensure!(
        history.dividers.contains_key("LAYOUT-06"),
        "older rows did not open"
    );
    let collapsed = click(narrow, control(&history, FIRST_PROJECT, 2)?, cx)?;
    let card = &collapsed.cards[FIRST_PROJECT];
    ensure!(card.children.len() == 1, "collapsed body still takes space");
    ensure!(
        card.outer.bottom() - card.children[0].bottom() <= px(14.0),
        "extra space below collapsed header"
    );
    ensure!(
        !collapsed.dividers.contains_key("LAYOUT-02"),
        "collapsed pool was still rendered"
    );
    let counts = &collapsed.cards[&format!("{FIRST_PROJECT}/counts")];
    ensure!(
        counts.children.len() == 3,
        "expected total, needs attention and review counts"
    );
    for child in &counts.children {
        ensure!(
            card.outer.contains(&child.origin) && card.outer.contains(&child.bottom_right()),
            "count is clipped"
        );
    }
    eprintln!(
        "Collapsed card at {:?} logical pixels ({}x): {card:?}, counts={counts:?}, pin={pin:?}, fold={fold:?}",
        collapsed.width, collapsed.scale_factor
    );

    let second = click(narrow, control(&collapsed, SECOND_PROJECT, 1)?, cx)?;
    ensure!(project_order(&second) == [SECOND_PROJECT, FIRST_PROJECT, THIRD_PROJECT]);
    let pinned = click(narrow, control(&second, FIRST_PROJECT, 1)?, cx)?;
    ensure!(project_order(&pinned) == [FIRST_PROJECT, SECOND_PROJECT, THIRD_PROJECT]);
    ensure!(
        pinned.cards[FIRST_PROJECT].children.len() == 1,
        "pin click opened the collapsed card"
    );
    let wide = resize(narrow, 900.0, cx)?;
    ensure!(project_order(&wide) == [FIRST_PROJECT, SECOND_PROJECT, THIRD_PROJECT]);
    ensure!(wide.cards[FIRST_PROJECT].children.len() == 1);
    ensure!(wide.cards[FIRST_PROJECT].outer.top() == wide.cards[SECOND_PROJECT].outer.top());
    let stacked = resize(narrow, 320.0, cx)?;
    ensure!(project_order(&stacked) == [FIRST_PROJECT, SECOND_PROJECT, THIRD_PROJECT]);
    ensure!(stacked.cards[FIRST_PROJECT].children.len() == 1);
    ensure!(
        stacked.cards[FIRST_PROJECT].outer.bottom() < stacked.cards[SECOND_PROJECT].outer.top()
    );
    eprintln!(
        "Resized the same board from 320 to 900 and back: two columns then one, card order and collapse preserved"
    );

    let mut refreshed = projects();
    refreshed.rotate_right(1);
    replace_projects(
        narrow,
        refreshed
            .into_iter()
            .filter(|project| project.name != FIRST_PROJECT)
            .collect(),
        cx,
    )?;
    let missing = capture(narrow, cx)?;
    ensure!(
        !missing.cards.contains_key(FIRST_PROJECT),
        "pin and collapse preferences rendered a project that has no feed rows"
    );
    ensure!(
        missing.cards.contains_key(SECOND_PROJECT) && missing.cards.contains_key(THIRD_PROJECT)
    );
    eprintln!("A project removed from the feed disappeared while pinned and collapsed");

    let mut refreshed = projects();
    refreshed.rotate_right(1);
    replace_projects(narrow, refreshed, cx)?;
    let refreshed = capture(narrow, cx)?;
    ensure!(project_order(&refreshed) == [FIRST_PROJECT, SECOND_PROJECT, THIRD_PROJECT]);
    ensure!(refreshed.cards[FIRST_PROJECT].children.len() == 1);
    let expanded = click(narrow, control(&refreshed, FIRST_PROJECT, 2)?, cx)?;
    ensure!(
        expanded.dividers.contains_key("LAYOUT-06"),
        "expanding lost the older-ticket setting"
    );
    let collapsed = click(narrow, control(&expanded, FIRST_PROJECT, 2)?, cx)?;
    let unpinned = click(narrow, control(&collapsed, FIRST_PROJECT, 1)?, cx)?;
    ensure!(project_order(&unpinned) == [SECOND_PROJECT, THIRD_PROJECT, FIRST_PROJECT]);
    let unpinned = click(narrow, control(&unpinned, SECOND_PROJECT, 1)?, cx)?;
    ensure!(project_order(&unpinned) == [THIRD_PROJECT, FIRST_PROJECT, SECOND_PROJECT]);
    let pinned = click(narrow, control(&unpinned, THIRD_PROJECT, 1)?, cx)?;
    let pinned = click(narrow, control(&pinned, SECOND_PROJECT, 1)?, cx)?;
    ensure!(project_order(&pinned) == [SECOND_PROJECT, THIRD_PROJECT, FIRST_PROJECT]);

    let reopened = cx.update(|cx| open_board(cx, 900.0, state_dir))??;
    let wide = capture(reopened, cx).context("draw reopened Dashboard")?;
    ensure!(project_order(&wide) == [SECOND_PROJECT, THIRD_PROJECT, FIRST_PROJECT]);
    ensure!(
        wide.cards[FIRST_PROJECT].children.len() == 1,
        "reopening lost the collapsed card"
    );
    eprintln!("Project order after reopening: {:?}", project_order(&wide));
    Ok(())
}

#[test]
fn lays_out_project_cards_without_overlap() {
    let ([narrow, wide], dividers, extra_tasks, controls) =
        with_boards(|cx, [narrow, wide], state_dir| {
            let initial = [capture(narrow, cx)?, capture(wide, cx)?];
            let dividers = check_ticket_dividers(cx, narrow);
            let extra_tasks =
                check_extra_main_tasks(cx, wide).and_then(|()| check_extra_main_tasks(cx, narrow));
            let controls = check_project_controls(cx, narrow, state_dir);
            Ok((initial, dividers, extra_tasks, controls))
        });
    // A logical width can round to a fractional pixel at a custom Windows scale.
    for (frame, width) in [(&narrow, 320.0), (&wide, 900.0)] {
        assert!(
            (f32::from(frame.width) - width).abs() <= 1.0,
            "expected a {width}px viewport, drew {:?}",
            frame.width
        );
    }
    for frame in [&narrow, &wide] {
        let bounds = project_order(frame).map(|name| frame.cards[name].outer);
        eprintln!(
            "Board at {:?} logical width ({}x): {bounds:?}",
            frame.width, frame.scale_factor
        );
    }

    let first = &narrow.cards[FIRST_PROJECT];
    let second = narrow.cards[SECOND_PROJECT].outer;
    let [_, task, pool_heading, pool_ticket, pool_fold] = first.children.as_slice() else {
        panic!("expected a card with a main task and one pool ticket: {first:?}");
    };
    let pool = pool_heading.union(pool_ticket).union(pool_fold);
    assert!(
        first.outer.contains(&pool.origin) && first.outer.contains(&pool.bottom_right()),
        "the ticket pool must fit inside the first project card: card={:?}, pool={pool:?}",
        first.outer
    );
    assert!(
        second.top() > pool.bottom(),
        "the pool overlaps the second card: pool bottom={:?}, second card top={:?}",
        pool.bottom(),
        second.top()
    );
    assert_eq!(first.outer.left(), second.left());
    assert_eq!(first.outer.size.width, second.size.width);
    let gap = second.top() - first.outer.bottom();
    assert!(
        (px(11.0)..=px(13.0)).contains(&gap),
        "expected a 12px gap between stacked cards, got {gap:?}"
    );
    let before_pool = pool.top() - task.bottom();
    let after_pool = first.outer.bottom() - pool.bottom();
    assert!(
        (px(7.0)..=px(9.0)).contains(&before_pool) && (px(12.0)..=px(14.0)).contains(&after_pool),
        "unexpected space around the pool: before={before_pool:?}, after={after_pool:?}"
    );

    let left = wide.cards[FIRST_PROJECT].outer;
    let right = wide.cards[SECOND_PROJECT].outer;
    assert_eq!(left.top(), right.top(), "wide cards must share a row");
    assert!(f32::from(left.size.width - right.size.width).abs() <= 1.0);
    assert!(left.size.width > px(0.0));
    let gap = right.left() - left.right();
    assert!(
        (px(11.0)..=px(13.0)).contains(&gap),
        "expected a 12px gap between wide cards, got {gap:?}"
    );
    assert!(
        dividers.is_ok() && extra_tasks.is_ok() && controls.is_ok(),
        "ticket dividers: {dividers:?}; main-task fold: {extra_tasks:?}; project controls: {controls:?}"
    );
}
