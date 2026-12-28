//! Everything about the one selected download: which parts of the file are here, how fast it was in the last minute,
//! and the facts.

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        label::Label,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::workspace::Workspace;
use crate::{
    engine::{Shown, State, transfer::Stretch, video::Quality},
    format,
    language::{say, t, tf},
    platform,
    settings::Settings,
    theme,
};

const HEIGHT: f32 = 212.;
const HEIGHT_WITH_MORE: f32 = 372.;

pub fn render(shown: &Shown, workspace: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    let download = &shown.download;
    let muted = cx.theme().muted_foreground;
    let fact = |name: &'static str, value: String| {
        h_flex()
            .items_start()
            .gap_3()
            .text_xs()
            .child(div().flex_shrink_0().w(px(84.)).text_color(muted).child(t(name)))
            .child(div().flex_1().min_w_0().truncate().child(Label::new(value).id(name).selectable(true)))
    };
    let size = match download.size {
        Some(size) if download.state != State::Finished => {
            tf("{} of {}", &[&format::bytes(shown.received), &format::bytes(size)])
        }
        Some(size) => format::bytes(size),
        None => format::bytes(shown.received),
    };
    let resuming = match download.is_resumable {
        Some(true) => t("can be paused and continued"),
        Some(false) => t("starts over after a pause"),
        None => t("not known yet"),
    };
    let connections = match shown.connections {
        0 => resuming.to_owned(),
        count => format!("{count}, {resuming}"),
    };
    let folder = download.folder.as_ref().map(|folder| folder.display().to_string());
    let facts = v_flex()
        .flex_1()
        .min_w_0()
        .gap_1p5()
        .child(fact("Address", download.url.clone()))
        .children(folder.map(|folder| fact("Folder", folder)))
        .child(fact("Size", size))
        .child(fact("Connections", connections))
        .children(download.sha256.clone().map(|sum| fact("SHA-256", sum)))
        .children(download.error.clone().map(|error| {
            h_flex()
                .items_start()
                .gap_3()
                .text_xs()
                .child(div().flex_shrink_0().w(px(84.)).text_color(muted).child(t("Problem")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(cx.theme().danger)
                        .child(Label::new(say(&error)).id("problem").selectable(true)),
                )
        }));
    let speeds = workspace.engine().speeds(download.id);
    let is_running = download.state == State::Downloading;
    let chart = (is_running && speeds.len() > 1).then(|| {
        let highest = speeds.iter().copied().max().unwrap_or_default();
        v_flex()
            .flex_shrink_0()
            .w(px(280.))
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .text_xs()
                    .text_color(muted)
                    .child(t("Last minute"))
                    .child(tf("Peak {}", &[&format::speed(highest)])),
            )
            .child(speed_chart(speeds, cx).h(px(84.)).w_full())
    });
    let size = download.size;
    let shows_more = cx.global::<Settings>().shows_more;
    let more = Button::new("more")
        .ghost()
        .xsmall()
        .label(if shows_more { t("Less") } else { t("More details") })
        .on_click(|_, window, cx| {
            super::settings::change(|settings| settings.shows_more = !settings.shows_more, window, cx);
        });
    let numbers = shows_more.then(|| render_more(shown, cx));
    v_flex()
        .id("details")
        .flex_shrink_0()
        .h(px(if shows_more { HEIGHT_WITH_MORE } else { HEIGHT }))
        .p_3()
        .gap_3()
        .border_t_1()
        .border_color(cx.theme().border)
        .overflow_y_scroll()
        .child(
            h_flex()
                .gap_3()
                .child(
                    div().flex_1().min_w_0().text_sm().font_medium().truncate().child(download.name.clone()),
                )
                .child(more),
        )
        .child(
            parts_map(shown.stretches.clone(), size, download.state, cx).h(px(14.)).w_full().flex_shrink_0(),
        )
        .child(h_flex().items_start().gap_6().child(facts).children(chart))
        .children(numbers)
}

/// For those who want to know how it is done: times, the server, the disk, and every connection by itself.
fn render_more(shown: &Shown, cx: &App) -> impl IntoElement + use<> {
    let (download, muted) = (&shown.download, cx.theme().muted_foreground);
    let fact = |name: &'static str, value: String| {
        h_flex()
            .items_start()
            .gap_3()
            .text_xs()
            .child(div().flex_shrink_0().w(px(120.)).text_color(muted).child(t(name)))
            .child(div().flex_1().min_w_0().child(Label::new(value).id(name).selectable(true)))
    };
    let mut speeds = Vec::new();
    speeds.extend(shown.average().map(|speed| fact("Average speed", format::speed(speed))));
    speeds.extend((download.peak > 0).then(|| fact("Highest speed", format::speed(download.peak))));
    let time = shown.time.as_secs();
    speeds.extend((time > 0).then(|| fact("Time so far", format::duration(time))));
    let quality = download.video.map(|quality| match quality {
        Quality::Best => t("Best").to_owned(),
        Quality::Height(height) => format!("{height}p"),
        Quality::Audio => t("Only the sound").to_owned(),
    });
    speeds.extend(quality.map(|quality| fact("Quality", quality)));
    // A look at the disk, and only while this is open.
    let partial = download.file().filter(|_| !shown.stretches.is_empty() && download.video.is_none());
    let taken = partial.and_then(|file| platform::allocated(&crate::engine::name::partial(&file)).ok());
    speeds.extend(taken.map(|taken| fact("Taken on the disk", format::bytes(taken))));

    let mut server = Vec::new();
    if let Some(story) = shown.story.as_ref().filter(|story| !story.host.is_empty()) {
        let address = story.address.map(|address| format!(" ({})", address.ip())).unwrap_or_default();
        server.push(fact("Server", format!("{}{address}", story.host)));
        server.extend(story.software.clone().map(|software| fact("Server software", software)));
        server.push(fact("Answer time", format!("{} ms", story.answer.as_millis())));
        server.push(fact("Connections at most", story.connections.to_string()));
        server.push(fact("Requests", story.questions.to_string()));
        let troubles = [&story.replaced, &story.taken_over, &story.broken];
        if troubles.iter().any(|count| **count > 0) {
            let text = "{} slow replaced, {} silent taken over, {} broken off";
            server.push(fact("Trouble", tf(text, &troubles.map(|count| count as _))));
        }
    }
    let busy = shown.stretches.iter().filter(|stretch| stretch.is_active && download.video.is_none());
    let connections = busy.enumerate().map(|(index, stretch)| {
        let place = match download.size {
            Some(size) if size > 0 => format!("{} %", stretch.next * 100 / size),
            _ => format::bytes(stretch.next),
        };
        h_flex()
            .w(px(150.))
            .gap_2()
            .text_xs()
            .child(div().w(px(18.)).text_color(muted).child((index + 1).to_string()))
            .child(div().w(px(36.)).text_color(muted).child(place))
            .child(format::speed(stretch.speed))
    });
    let connections: Vec<_> = connections.collect();
    let is_running = !connections.is_empty();
    v_flex()
        .gap_3()
        .pt_3()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .items_start()
                .gap_6()
                .child(v_flex().flex_1().min_w_0().gap_1p5().children(speeds))
                .child(v_flex().flex_1().min_w_0().gap_1p5().children(server)),
        )
        .when(is_running, |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("Each connection: its place in the file and its speed")),
            )
            .child(h_flex().flex_wrap().gap_x_4().gap_y_1().children(connections))
        })
}

/// The file from its first to its last byte. What is here is filled, and each connection fills its own stretch.
fn parts_map(stretches: Vec<Stretch>, size: Option<u64>, state: State, cx: &App) -> Canvas<()> {
    let theme = cx.theme();
    let (back, active, resting) = (theme.border, theme.ring, theme.ring.opacity(0.55));
    let edge = theme::well();
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        window.paint_quad(fill(bounds, if state == State::Finished { resting } else { back }));
        let Some(size) = size.filter(|size| *size > 0) else { return };
        let place = |byte: u64| bounds.left() + bounds.size.width * (byte as f64 / size as f64) as f32;
        for stretch in stretches {
            let from = place(stretch.start);
            let done =
                Bounds::from_corners(point(from, bounds.top()), point(place(stretch.next), bounds.bottom()));
            window.paint_quad(fill(done, if stretch.is_active { active } else { resting }));
            if stretch.start > 0 {
                let line = Bounds::new(point(from, bounds.top()), gpui_kit::size(px(1.), bounds.size.height));
                window.paint_quad(fill(line, edge));
            }
        }
    };
    canvas(|_, _, _| (), paint)
}

fn speed_chart(speeds: Vec<u64>, cx: &App) -> Canvas<()> {
    let theme = cx.theme();
    let (line, below, base) = (theme.ring, theme.ring.opacity(0.15), theme.border);
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let highest = speeds.iter().copied().max().unwrap_or_default().max(1) as f32;
        // The newest is at the right, and a minute fills the width.
        let step = bounds.size.width / 119.;
        let first = bounds.right() - step * (speeds.len() - 1) as f32;
        let at = |(index, speed): (usize, &u64)| {
            // Room for the thickness of the line at the top.
            let height = (bounds.size.height - px(2.)) * (*speed as f32 / highest);
            point(first + step * index as f32, bounds.bottom() - height)
        };
        let points: Vec<Point<Pixels>> = speeds.iter().enumerate().map(at).collect();
        let foot = Bounds::new(
            point(bounds.left(), bounds.bottom() - px(1.)),
            gpui_kit::size(bounds.size.width, px(1.)),
        );
        window.paint_quad(fill(foot, base));
        let mut area = PathBuilder::fill();
        area.move_to(point(first, bounds.bottom()));
        points.iter().for_each(|point| area.line_to(*point));
        area.line_to(bounds.bottom_right());
        area.close();
        let mut curve = PathBuilder::stroke(px(1.5));
        curve.move_to(points[0]);
        points[1..].iter().for_each(|point| curve.line_to(*point));
        for (path, color) in [(area, below), (curve, line)] {
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    };
    canvas(|_, _, _| (), paint)
}
