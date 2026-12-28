//! Everything about the one selected download: which parts of the file are here, how fast it was in the last minute,
//! and the facts.

use gpui_kit::{
    component::{ActiveTheme as _, StyledExt as _, h_flex, label::Label, v_flex},
    *,
};

use super::workspace::Workspace;
use crate::{
    engine::{Shown, State, transfer::Stretch},
    format, theme,
};

const HEIGHT: f32 = 212.;

pub fn render(shown: &Shown, workspace: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    let download = &shown.download;
    let muted = cx.theme().muted_foreground;
    let fact = |name: &'static str, value: String| {
        h_flex()
            .items_start()
            .gap_3()
            .text_xs()
            .child(div().flex_shrink_0().w(px(84.)).text_color(muted).child(name))
            .child(div().flex_1().min_w_0().truncate().child(Label::new(value).id(name).selectable(true)))
    };
    let size = match download.size {
        Some(size) if download.state != State::Finished => {
            format!("{} of {}", format::bytes(shown.received), format::bytes(size))
        }
        Some(size) => format::bytes(size),
        None => format::bytes(shown.received),
    };
    let resuming = match download.is_resumable {
        Some(true) => "Can be paused and continued",
        Some(false) => "Starts over after a pause",
        None => "Not known yet",
    };
    let connections = match shown.connections {
        0 => resuming.to_owned(),
        1 => format!("1, {}", resuming.to_lowercase()),
        count => format!("{count}, {}", resuming.to_lowercase()),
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
                .child(div().flex_shrink_0().w(px(84.)).text_color(muted).child("Problem"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(cx.theme().danger)
                        .child(Label::new(error).id("problem").selectable(true)),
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
                    .child("Last minute")
                    .child(format!("Peak {}", format::speed(highest))),
            )
            .child(speed_chart(speeds, cx).h(px(84.)).w_full())
    });
    let size = download.size;
    v_flex()
        .id("details")
        .flex_shrink_0()
        .h(px(HEIGHT))
        .p_3()
        .gap_3()
        .border_t_1()
        .border_color(cx.theme().border)
        .overflow_y_scroll()
        .child(div().text_sm().font_medium().truncate().child(download.name.clone()))
        .child(parts_map(shown.stretches.clone(), size, download.state, cx).h(px(14.)).w_full())
        .child(h_flex().items_start().gap_6().child(facts).children(chart))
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
