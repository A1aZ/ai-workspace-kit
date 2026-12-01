#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod card_preferences;
#[cfg(windows)]
mod config;
#[cfg(windows)]
mod dashboard;
#[cfg(windows)]
mod feed;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod icons;
#[cfg(any(windows, test))]
mod layout;
#[cfg(windows)]
mod model;
#[cfg(windows)]
mod native;

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        native::report_error(&format!("{error:#}"));
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run() -> anyhow::Result<()> {
    use gpui::{
        App, AppContext, Application, Bounds, Global, TitlebarOptions, WindowBounds, WindowOptions,
        px, size,
    };
    use native::{Geometry, Instance, MIN_HEIGHT, MIN_WIDTH};
    use std::sync::Arc;

    struct ActiveInstance {
        _mutex: Instance,
    }
    impl Global for ActiveInstance {}

    native::setup_dpi();
    let config = Arc::new(config::Config::load()?);
    let Some(instance) = Instance::claim(&config.instance)? else {
        return Ok(());
    };
    let file = config.state_dir.join("window-state.json");
    let geometry = Geometry::load(&file);
    let title = config.title();
    Application::new()
        .with_assets(icons::Icons)
        .run(move |cx: &mut App| {
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(geometry.width), px(geometry.height)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.clone().into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                is_minimizable: false,
                ..Default::default()
            };
            let opened = cx.open_window(options, |_, cx| {
                cx.new(|cx| dashboard::Dashboard::new(config, geometry, cx))
            });
            let attached = opened.and_then(|handle| {
                handle
                    .update(cx, |_, window, _| {
                        native::attach(window, &instance, geometry, file, &title)
                    })
                    .and_then(|result| result)
            });
            if let Err(error) = attached {
                native::report_error(&format!("无法创建 Dashboard 窗口。\n{error:#}"));
                cx.quit();
            }
            // The mutex must live as long as the message loop.
            cx.set_global(ActiveInstance { _mutex: instance });
        });
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Cindy Dashboard requires Windows.");
}
