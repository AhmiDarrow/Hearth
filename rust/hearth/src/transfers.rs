//! The transfers panel under the files: every transfer under way or waiting, and the last
//! finished ones (eight in all when few are running), with progress, speed and time left,
//! Show (in the file manager), Cancel, Remove and Clear.

use hearth_core::transfers::{Job, Status};
use remedy_ui::reactive::{Signal, untrack};
use remedy_ui::view::Align;
use remedy_ui::widgets::{self as w, Icon};
use remedy_ui::{El, Ui};

use crate::i18n::{t, tf, tr};
use crate::state::H;

/// How many transfers the panel shows, at least (more while more are under way).
pub const SHOWN: usize = 8;

/// The transfers the panel lists, newest first: every one still running or waiting (they
/// can be canceled only from here), then the most recent finished ones, [`SHOWN`] in all
/// when there is room.
pub fn shown<T>(jobs: &[T], finished: impl Fn(&T) -> bool) -> Vec<&T> {
    let active = jobs.iter().filter(|j| !finished(j)).count();
    let mut room = SHOWN.saturating_sub(active);
    jobs.iter()
        .rev()
        .filter(|j| {
            if !finished(j) {
                return true;
            }
            let keep = room > 0;
            room = room.saturating_sub(1);
            keep
        })
        .collect()
}

/// Time left as 0.3.x words it: "12s left", "3m 5s left", "1h 2m left".
pub fn eta_text(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 60 {
        format!("{s}s left")
    } else if s < 3600 {
        format!("{}m {}s left", s / 60, s % 60)
    } else {
        format!("{}h {}m left", s / 3600, (s % 3600) / 60)
    }
}

/// The status line of a transfer, in the window's language.
pub fn status_text(ui: &Ui, j: &Job) -> String {
    match j.status {
        Status::Queued => t(ui, "Waiting…"),
        Status::Running => {
            // Without a size (a 0.x PC under a speed limit does not say it): how much so far.
            let done = if j.total > 0 {
                let pct = (j.bytes as f64 / j.total as f64 * 100.0).floor() as u64;
                format!("{}%", pct.min(100))
            } else {
                crate::state::size_in(ui, j.bytes)
            };
            let mut parts = vec![
                done,
                tf(
                    ui,
                    "{size}/s",
                    &[("size", crate::state::size_in(ui, j.speed.max(0.0) as u64))],
                ),
            ];
            if let Some(e) = j.eta {
                parts.push(tr(ui, &eta_text(e)));
            }
            parts.join(" · ")
        }
        Status::Done => t(ui, "Done"),
        Status::Canceled => t(ui, "Canceled"),
        Status::Error => {
            if j.message.is_empty() {
                t(ui, "Failed")
            } else {
                tr(ui, &j.message)
            }
        }
    }
}

fn row(h: &H, ui: &Ui, j: &Job) -> El {
    let frac = Signal::new(match j.status {
        Status::Running if j.total > 0 => Some((j.bytes as f64 / j.total as f64) as f32),
        Status::Running | Status::Queued => None,
        _ => Some(1.0),
    });
    let mut actions = w::row(ui).gap(4.0).align(Align::Center);
    if j.status == Status::Done
        && j.kind == "download"
        && let Some(dest) = j.dest.clone()
    {
        let h2 = h.clone();
        actions = actions.child(
            w::button(ui, t(ui, "Show"), move || {
                if remedy_ui::desktop::reveal(&dest).is_err() {
                    h2.toast_f("Saved to {path}", &[("path", dest.display().to_string())]);
                }
            })
            .variant("quiet"),
        );
    }
    let (h3, id) = (h.clone(), j.id.clone());
    actions = if j.status.finished() {
        actions.child(
            w::icon_button(ui, Icon::Close, t(ui, "Remove from list"), move || {
                if !h3.core.dismiss_transfer(&id) {
                    h3.toast("That transfer is still running");
                }
            })
            .variant("quiet"),
        )
    } else {
        actions.child(
            w::icon_button(ui, Icon::Close, t(ui, "Cancel"), move || {
                let _ = h3.core.cancel_transfer(&id);
            })
            .variant("quiet"),
        )
    };
    let variant = if j.status == Status::Error {
        "error"
    } else {
        "muted"
    };
    // `.transfer`: the name, what it is doing and its buttons on one line, the bar under them.
    w::column(ui)
        .fill_width()
        .gap(4.0)
        .child(
            w::row(ui)
                .fill_width()
                .gap(12.0)
                .align(Align::Center)
                .child(
                    w::text(ui, j.name.clone())
                        .variant("strong")
                        .truncate()
                        .grow(1.0)
                        .layout(|l| l.min_width = remedy_ui::layout::Length::Px(0.0))
                        .data_text(),
                )
                .child(w::text(ui, status_text(ui, j)).variant(variant).nowrap())
                .child(actions),
        )
        .child(
            w::progress(
                ui,
                tf(ui, "{name} progress", &[("name", j.name.clone())]),
                frac,
            )
            .variant(match j.status {
                Status::Done => "done",
                Status::Error => "error",
                _ => "",
            })
            .height(6.0)
            .fill_width(),
        )
}

pub fn panel(h: &H, ui: &Ui) -> El {
    let list = w::column(ui).gap(8.0).fill_width();
    let clear_btn = {
        let h2 = h.clone();
        w::button(ui, t(ui, "Clear downloads"), move || {
            h2.core.clear_transfers()
        })
        .variant("quiet")
    };
    let head = w::row(ui)
        .fill_width()
        .align(Align::Center)
        .child(w::text(ui, t(ui, "Downloads")).variant("label").grow(1.0))
        .child(clear_btn.clone());
    // `.transfers`: under the files, at most 200 tall, scrolling past that.
    let box_ = ui
        .el("transfers")
        .column()
        .fill_width()
        .gap(8.0)
        .scroll()
        .layout(|l| {
            l.max_height = remedy_ui::layout::Length::Px(200.0);
            l.shrink = 0.0;
        })
        .child(head)
        .child(list.clone());
    let (b2, h3, u3, t) = (box_.clone(), h.clone(), ui.clone(), h.transfers);
    box_.bind(move || {
        let _ = t.get();
        let jobs = h3.core.transfers();
        untrack(|| {
            list.clear();
            for j in shown(&jobs, |j| j.status.finished()) {
                let _ = list.clone().child(row(&h3, &u3, j));
            }
            let _ = clear_btn
                .clone()
                .hidden(!jobs.iter().any(|j| j.status.finished()));
            let _ = b2.clone().hidden(jobs.is_empty());
        });
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn time_left_reads_like_0_3() {
        assert_eq!(super::eta_text(9.4), "9s left");
        assert_eq!(super::eta_text(185.0), "3m 5s left");
        assert_eq!(super::eta_text(3725.0), "1h 2m left");
    }

    #[test]
    fn transfers_under_way_always_show_and_finished_ones_fill_the_rest() {
        // (id, finished), oldest first: twelve running downloads, then three finished.
        let mut jobs: Vec<(u32, bool)> = (0..12).map(|i| (i, false)).collect();
        jobs.extend((12..15).map(|i| (i, true)));
        let ids = |v: Vec<&(u32, bool)>| v.into_iter().map(|j| j.0).collect::<Vec<_>>();
        let all = ids(super::shown(&jobs, |j| j.1));
        assert_eq!(
            all,
            (0..12).rev().collect::<Vec<_>>(),
            "no finished one pushes out a running one"
        );
        // Few running: the newest finished ones fill up to eight, newest first.
        let mut few: Vec<(u32, bool)> = (0..20).map(|i| (i, true)).collect();
        few.push((20, false));
        assert_eq!(
            ids(super::shown(&few, |j| j.1)),
            [20, 19, 18, 17, 16, 15, 14, 13]
        );
    }
}
