// Otherwise Windows opens a console beside the window. A browser talks over pipes, which work without one.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use downspout::{
    assets::DownspoutAssets,
    browser,
    engine::{Engine, parse_address},
    inbox::{self, Letter},
    language, platform, runtime, settings,
    view::Workspace,
};
use gpui_kit::{component::TitleBar, *};

const ID: &str = "app.downspout";

fn main() -> anyhow::Result<()> {
    let data_folder = platform::data_folder();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("--version") => {
            println!("downspout {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help") => {
            println!("downspout [ADDRESS…]\n\nOpens the window, and downloads the addresses.");
            return Ok(());
        }
        Some(first) if browser::is_called_by_browser(first) => return browser::serve(&data_folder),
        _ => {}
    }
    // macOS and debuggers pass on arguments of their own, which begin with a minus.
    for address in arguments.iter().filter(|argument| !argument.starts_with('-')) {
        let url = parse_address(address).map_err(|error| error.context(address.clone()))?;
        inbox::send(&data_folder, &Letter::add(url.into()))?;
    }
    // Two windows would write over each other's list. Held until the end.
    let Some(_lock) = inbox::lock(&data_folder)? else {
        return inbox::send(&data_folder, &Letter::Show);
    };
    let settings = settings::load(&data_folder);
    language::choose(settings.language.as_deref());
    let runtime = runtime::build()?;
    if settings.is_connected {
        let folder = data_folder.clone();
        // The app may have moved, and an update may bring a new extension. Without it everything else still works.
        runtime.handle().spawn_blocking(move || {
            _ = browser::unpack_extension(&folder);
            _ = browser::connect(&folder);
        });
    }
    let engine = Engine::start(data_folder.clone(), settings.rules(), runtime.handle())?;
    gpui_kit::application().with_assets(DownspoutAssets).run(move |cx| {
        // Windows shows notifications under this name.
        cx.set_app_identity(ID, "Downspout");
        gpui_kit::init(cx);
        downspout::theme::init(cx);
        downspout::view::init(cx);
        cx.set_global(settings);
        cx.set_global(runtime);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(1120.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(820.), px(420.))),
            // A Linux desktop finds the name and the icon in the menu entry called like this.
            app_id: Some("downspout".into()),
            titlebar: Some(TitlebarOptions {
                // Not drawn in the window. The task bar and the window list show it.
                title: Some("Downspout".into()),
                // Centres the window buttons in the 44 px bar.
                traffic_light_position: Some(point(px(14.), px(14.))),
                ..TitleBar::title_bar_options()
            }),
            ..TitleBar::window_options()
        };
        // Also when the system ends the app, which asks nobody.
        let closing = engine.clone();
        cx.on_app_quit(move |cx| {
            let handle = cx.global::<runtime::Runtime>().handle();
            handle.block_on(closing.close());
            async {}
        })
        .detach();
        let window = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Workspace::new(engine, data_folder, window, cx))
        });
        cx.spawn(async move |_| {
            if let Err(error) = window.await {
                // Without a window nobody could see what goes on.
                eprintln!("Downspout could not open its window: {error:#}");
                std::process::exit(1);
            }
        })
        .detach();
        cx.activate(true);
    });
    Ok(())
}
