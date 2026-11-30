use super::{Board, Config, Dashboard, Project, Step, Task, Ticket};
use crate::{icons::Icons, native};
use gpui::{
    AnyWindowHandle, App, Application, Bounds, Div, Global, Pixels, ScrollHandle, SharedString,
    Stateful, WindowKind, WindowOptions, prelude::*, px, size,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

#[derive(Debug)]
struct CardBounds {
    outer: Bounds<Pixels>,
    children: Vec<Bounds<Pixels>>,
}

#[derive(Default)]
struct CardMeasurements(RefCell<HashMap<String, ScrollHandle>>);

impl Global for CardMeasurements {}

pub(super) fn measure_card(card: Div, name: &str, cx: &App) -> Stateful<Div> {
    // A scroll handle records prepaint bounds even with the card's default overflow style.
    let handle = ScrollHandle::new();
    if let Some(measurements) = cx.try_global::<CardMeasurements>() {
        measurements
            .0
            .borrow_mut()
            .insert(name.into(), handle.clone());
    }
    card.id(SharedString::from(format!("layout-test/{name}")))
        .track_scroll(&handle)
}

const FIRST_PROJECT: &str = "跨平台工作台与长标题布局回归测试项目";
const SECOND_PROJECT: &str = "每周报告工具";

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

fn dashboard(cx: &mut App) -> gpui::Entity<Dashboard> {
    let projects = vec![
        Project {
            name: FIRST_PROJECT.into(),
            root: String::new(),
            total: 2,
            review: 0,
            needs_you: 0,
            tasks: vec![Task {
                key: "fixture-task".into(),
                name: "核对工作台在不同窗口尺寸下的项目卡和主任务排列".into(),
                arrow: true,
                tickets: vec![ticket(
                    "LAYOUT-01",
                    "检查带长标题和流程图标的主任务工单在窄窗里的换行和留白",
                )],
            }],
            shown_tasks: 1,
            pool: vec![Ticket {
                resolve: true,
                arrow: false,
                session_id: String::new(),
                ..ticket("LAYOUT-02", "核对工单池的操作按钮与下方项目卡的位置")
            }],
            shown_pool: 1,
        },
        Project {
            name: SECOND_PROJECT.into(),
            root: String::new(),
            total: 1,
            review: 0,
            needs_you: 0,
            tasks: vec![],
            shown_tasks: 0,
            pool: vec![ticket("LAYOUT-03", "整理本周的合成测试结果")],
            shown_pool: 1,
        },
    ];
    // Supply the model directly so the test never loads configuration or starts a worker.
    let config = Arc::new(Config {
        python: Default::default(),
        worker: Default::default(),
        producer: None,
        export: None,
        cindy_data: None,
        cindy_exe: None,
        workspace: None,
        state_dir: Default::default(),
        instance: "layout-test".into(),
    });
    let body = cx.new(|_| Board {
        config: config.clone(),
        projects,
        cancelled: vec![],
        received_feed: true,
        expanded: Default::default(),
        scroll: ScrollHandle::new(),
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
}

fn open_board(cx: &mut App, width: f32) -> anyhow::Result<AnyWindowHandle> {
    let handle = cx.open_window(
        WindowOptions {
            show: false,
            focus: false,
            kind: WindowKind::PopUp,
            titlebar: None,
            ..Default::default()
        },
        |_, cx| dashboard(cx),
    )?;
    let handle = AnyWindowHandle::from(handle);
    handle.update(cx, |_, window, _| {
        window.resize(size(px(width), px(680.0)));
    })?;
    Ok(handle)
}

fn draw_boards() -> [Frame; 2] {
    native::setup_dpi();
    let result = Rc::new(RefCell::new(None));
    let frames = result.clone();
    Application::new().with_assets(Icons).run(move |cx| {
        cx.set_global(CardMeasurements::default());
        let windows = [open_board(cx, 320.0), open_board(cx, 900.0)];
        // Windows queues both resizes on this same foreground executor.
        cx.spawn(async move |cx| {
            let measured = windows.map(|handle| {
                handle?.update(cx, |_, window, cx| {
                    cx.global::<CardMeasurements>().0.borrow_mut().clear();
                    window.refresh();
                    window.draw(cx).clear();
                    window.remove_window();
                    Frame {
                        width: window.viewport_size().width,
                        scale_factor: window.scale_factor(),
                        cards: cx
                            .global::<CardMeasurements>()
                            .0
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
                    }
                })
            });
            frames.replace(Some(measured));
            cx.update(|cx| cx.quit())
                .expect("layout test app closed early");
        })
        .detach();
    });
    let frames = result.take().expect("layout test did not draw");
    frames.map(|frame| frame.expect("failed to draw a hidden Dashboard window"))
}

#[test]
fn lays_out_project_cards_without_overlap() {
    let [narrow, wide] = draw_boards();
    // A logical width can round to a fractional pixel at a custom Windows scale.
    for (frame, width) in [(&narrow, 320.0), (&wide, 900.0)] {
        assert!(
            (f32::from(frame.width) - width).abs() <= 1.0,
            "expected a {width}px viewport, drew {:?}",
            frame.width
        );
    }
    eprintln!(
        "Narrow board at {}x scale: {:?}",
        narrow.scale_factor, narrow.cards
    );
    eprintln!(
        "Wide board at {}x scale: {:?}",
        wide.scale_factor, wide.cards
    );

    let first = &narrow.cards[FIRST_PROJECT];
    let second = narrow.cards[SECOND_PROJECT].outer;
    let [_, task, pool_heading, pool_ticket] = first.children.as_slice() else {
        panic!("expected a card with a main task and one pool ticket: {first:?}");
    };
    let pool = pool_heading.union(pool_ticket);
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
}
