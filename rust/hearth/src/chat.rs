//! Chat with the house: the last 200 messages as bubbles (this PC's on the right), and a
//! composer. The view follows new messages while it is at the bottom, and stays put while
//! the user reads further up.

use std::cell::Cell;
use std::rc::Rc;

use remedy_ui::core::{Insets, Vec2};
use remedy_ui::i18n::{CalendarSymbols, Date, Time};
use remedy_ui::layout::Length;
use remedy_ui::reactive::{Effect, Memo, Signal, untrack};
use remedy_ui::view::{Align, Justify};
use remedy_ui::widgets as w;
use remedy_ui::{El, Ui};
use serde_json::Value;

use crate::i18n::{t, tf};
use crate::state::H;

/// How many messages show.
pub const SHOWN: usize = 200;
/// Within this many pixels of the bottom, new messages scroll into view.
const FOLLOW: f32 = 40.0;

/// One message as the view shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: String,
    pub from: String,
    pub mine: bool,
    pub private: bool,
    /// The PC a private message is for (its device id; "" for everyone).
    pub to: String,
    pub text: String,
    pub ts: f64,
}

/// Messages from the engine's stored chat, oldest first, the last [`SHOWN`].
pub fn messages(raw: &[Value], me: &str) -> Vec<Message> {
    let start = raw.len().saturating_sub(SHOWN);
    raw.iter()
        .skip(start)
        .filter_map(|m| {
            let s = |k: &str| {
                m.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let text = s("text");
            (!text.is_empty()).then(|| Message {
                id: s("id"),
                from: s("from_name"),
                mine: s("from_id") == me,
                private: !hearth_core::server::is_public(m),
                to: s("to"),
                text,
                ts: m.get("ts").and_then(Value::as_f64).unwrap_or(0.0),
            })
        })
        .collect()
}

/// A message's time on the local clock, as the locale writes it: the time alone on `today`
/// (days since 1970 on the local calendar), and with its date on any other day.
pub fn time_text(ts: f64, utc_offset: i32, today: i64, cal: &CalendarSymbols) -> String {
    let local = ts as i64 + i64::from(utc_offset);
    let (day, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let Some(t) = Time::new((secs / 3600) as u8, ((secs % 3600) / 60) as u8) else {
        return String::new();
    };
    if day == today {
        cal.format_time(t)
    } else {
        cal.date_time(Date::from_days_since_epoch(day), t)
    }
}

/// Who a message is from, as its bubble says it: a private one says so, and one this PC sent
/// privately names the PC it went to (`to_name`, when that PC is known).
pub fn who_text(ui: &Ui, m: &Message, to_name: Option<&str>) -> String {
    match (m.private, m.mine, to_name) {
        (false, _, _) => m.from.clone(),
        (true, true, Some(name)) => format!(
            "{} → {}",
            m.from,
            tf(ui, "{name} (private)", &[("name", name.to_owned())])
        ),
        (true, _, _) => format!("{}{}", m.from, t(ui, " → private")),
    }
}

fn bubble(ui: &Ui, m: &Message, cal: &CalendarSymbols, names: &[(String, String)]) -> El {
    let to_name = names
        .iter()
        .find(|(id, _)| *id == m.to)
        .map(|(_, n)| n.as_str());
    let who = who_text(ui, m, to_name);
    // The offset at that moment (across a daylight-saving change it differs from today's).
    let offset = ui.local_time_at(m.ts as i64).utc_offset;
    let when = time_text(m.ts, offset, ui.local_time().local_days(), cal);
    // `.bubble`: who, the words, when; at most 72% of the log and 560 wide.
    let b = ui
        .el("bubble")
        .column()
        .layout(|l| l.max_width = Length::Px(560.0))
        .child(
            w::text(ui, who)
                .variant(if m.mine {
                    "bubble_who_me"
                } else {
                    "bubble_who"
                })
                .nowrap()
                .padding(Insets {
                    top: 0.0,
                    end: 0.0,
                    bottom: 4.0,
                    start: 0.0,
                }),
        )
        .child(w::text(ui, m.text.clone()).data_text())
        .child(
            w::text(ui, when)
                .variant(if m.mine {
                    "bubble_when_me"
                } else {
                    "bubble_when"
                })
                .nowrap()
                .padding(Insets {
                    top: 6.0,
                    end: 0.0,
                    bottom: 0.0,
                    start: 0.0,
                }),
        );
    let b = if m.mine { b.variant("me") } else { b };
    let side = if m.mine { Justify::End } else { Justify::Start };
    w::row(ui).fill_width().justify(side).child(
        w::row(ui)
            .justify(side)
            .layout(|l| l.max_width = Length::Percent(0.72))
            .child(b),
    )
}

pub fn chat(h: &H, ui: &Ui) -> El {
    let list = ui.el("chat_log").column().gap(10.0).fill_width();
    let scroller = w::scroll(ui)
        .grow(1.0)
        .fill_width()
        .layout(|l| l.min_height = Length::Px(0.0))
        .child(list.clone());
    let first = Rc::new(Cell::new(true));
    // Rebuilt only when the messages change: each build owns what it makes.
    let (core, c) = (h.core.clone(), h.chat);
    let core_names = h.core.clone();
    let shown = Memo::new(move || {
        let _ = c.get();
        messages(&core.chat(), &core.device_id())
    });
    let (u2, sc) = (ui.clone(), scroller.clone());
    let _ = list.bind(move || {
        let msgs = shown.get();
        untrack(|| {
            // At the bottom (or the first time): follow; reading higher up: stay.
            let at_bottom = match (sc.bounds(), list_height(&sc)) {
                (Some(view), Some(content)) => {
                    let off = u2.scroll_offset(sc.id()).y;
                    off + view.height() >= content - FOLLOW
                }
                _ => true,
            };
            let cal = CalendarSymbols::for_locale(&u2.locale());
            // The PCs' names, for the private messages this PC sent.
            let names: Vec<(String, String)> = core_names
                .members()
                .into_iter()
                .map(|m| (m.device_id, m.name))
                .collect();
            let l = sc.child_elements().into_iter().next();
            if let Some(l) = l {
                l.clear();
                if msgs.is_empty() {
                    let _ = l.clone().child(w::empty_state(
                        &u2,
                        t(&u2, "No messages"),
                        t(&u2, "No one has spoken yet. Say hello to the other rooms."),
                    ));
                }
                for m in &msgs {
                    let _ = l.clone().child(bubble(&u2, m, &cal, &names));
                }
            }
            if first.replace(false) || at_bottom {
                sc.scroll_to(Vec2::new(0.0, f32::MAX / 4.0));
            }
        });
    });
    // The composer: to everyone, or privately to one PC that is online.
    let to: Signal<Option<String>> = Signal::new(None);
    let field =
        w::text_input(ui, t(ui, "Message the house…")).placeholder(t(ui, "Message the house…"));
    let send = {
        let (h3, f) = (h.clone(), field.clone());
        Rc::new(move || {
            let text = f.value();
            if text.trim().is_empty() {
                return;
            }
            let target = to.get_untracked().ok().flatten();
            match h3.core.send_chat(&text, target.as_deref()) {
                Ok(()) => f.set_value(""),
                Err(e) => h3.toast(e),
            }
        })
    };
    let s2 = send.clone();
    let field_el = field.on_submit(move || s2()).el().variant("chat").grow(1.0);
    let button = w::button(ui, t(ui, "Send"), move || send()).variant("primary");
    let picker = w::row(ui);
    let (p2, u4, peers, core) = (picker.clone(), ui.clone(), h.peers, h.core.clone());
    // Rebuilt only when who is online changes: the select's state belongs to its build.
    let online = Memo::new(move || {
        let _ = peers.get();
        core.members()
            .into_iter()
            .filter(|m| m.online && !m.is_self)
            .map(|m| (m.device_id, m.name))
            .collect::<Vec<(String, String)>>()
    });
    let picker = picker.bind(move || {
        let online = online.get();
        untrack(|| {
            // A PC that went offline can no longer be written to privately.
            let chosen = to.get_untracked().ok().flatten();
            let at = chosen
                .as_ref()
                .and_then(|c| online.iter().position(|(id, _)| id == c));
            if at.is_none() && chosen.is_some() {
                to.set(None);
            }
            let idx = Signal::new(at.map_or(0, |i| i + 1));
            let ids: Vec<String> = online.iter().map(|(id, _)| id.clone()).collect();
            let _ = Effect::new(move || {
                let i = idx.get();
                untrack(|| to.set_if_changed(i.checked_sub(1).and_then(|i| ids.get(i).cloned())));
            });
            let mut options = vec![t(&u4, "Everyone")];
            options.extend(
                online
                    .iter()
                    .map(|(_, n)| tf(&u4, "{name} (private)", &[("name", n.clone())])),
            );
            p2.clear();
            let _ = p2.clone().child(w::select(&u4, t(&u4, "To"), options, idx));
        });
    });
    w::column(ui)
        .grow(1.0)
        .fill_width()
        .layout(|l| l.min_height = Length::Px(0.0))
        .child(scroller)
        .child(
            ui.el("composer")
                .row()
                .fill_width()
                .gap(8.0)
                .align(Align::Center)
                .child(picker)
                .child(field_el)
                .child(button),
        )
}

fn list_height(scroller: &El) -> Option<f32> {
    scroller
        .child_elements()
        .first()
        .and_then(El::bounds)
        .map(|b| b.height())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn messages_keep_the_last_200_and_know_whose_they_are() {
        let raw: Vec<_> = (0..205)
            .map(|i| json!({"id": format!("m{i}"), "from_id": if i % 2 == 0 { "me" } else { "den" }, "from_name": "Den", "to": null, "text": format!("hi {i}"), "ts": 0.0}))
            .collect();
        let v = super::messages(&raw, "me");
        assert_eq!(v.len(), 200);
        assert_eq!(v.first().map(|m| m.id.as_str()), Some("m5"));
        assert!(v.iter().filter(|m| m.mine).all(|m| {
            m.id.trim_start_matches('m')
                .parse::<u32>()
                .is_ok_and(|n| n % 2 == 0)
        }));
        let p = super::messages(
            &[
                json!({"id": "x", "from_id": "a", "from_name": "A", "to": "b", "text": "psst", "ts": 0}),
            ],
            "me",
        );
        assert!(p.first().is_some_and(|m| m.private));
    }

    #[test]
    fn times_are_local_and_in_the_locale_s_style() {
        let us = remedy_ui::i18n::CalendarSymbols::for_locale("en-US");
        let gb = remedy_ui::i18n::CalendarSymbols::for_locale("en-GB");
        // 13:05 UTC on 1 January 1970 (day 0), two hours east.
        let ts = 13.0 * 3600.0 + 5.0 * 60.0;
        assert_eq!(super::time_text(ts, 7200, 0, &gb), "15:05");
        // CLDR puts a narrow no-break space before the day period.
        assert_eq!(super::time_text(ts, 7200, 0, &us), "3:05\u{202f}PM");
        assert_eq!(
            super::time_text(ts, -14 * 3600, -1, &gb),
            "23:05",
            "the day before, which is today there"
        );
        // A message from another day says which day.
        let older = super::time_text(ts, 7200, 3, &gb);
        assert!(older.contains("1970") && older.contains("15:05"), "{older}");
        let older = super::time_text(ts, -14 * 3600, 0, &us);
        assert!(
            older.contains("Dec 31, 1969") && older.contains("11:05"),
            "{older}"
        );
    }

    #[test]
    fn private_messages_this_pc_sent_name_the_pc_they_went_to() {
        let theme = crate::shell::theme_for("forest", None, false);
        let ui = remedy_ui::Ui::new(
            theme.clone(),
            crate::look::sheet(&theme),
            remedy_ui::text::FontCollection::new(),
        );
        ui.set_locale("en-US".to_owned());
        let raw = [
            json!({"id": "a", "from_id": "me", "from_name": "Kitchen", "to": "den", "text": "psst", "ts": 0}),
            json!({"id": "b", "from_id": "den", "from_name": "Den", "to": "me", "text": "ok", "ts": 0}),
            json!({"id": "c", "from_id": "den", "from_name": "Den", "to": "", "text": "all", "ts": 0}),
        ];
        let v = super::messages(&raw, "me");
        let who: Vec<String> = v
            .iter()
            .map(|m| super::who_text(&ui, m, (m.to == "den").then_some("Den")))
            .collect();
        assert_eq!(who, ["Kitchen → Den (private)", "Den → private", "Den"]);
        // An empty `to` is for everyone, as the engine reads it.
        assert!(v.last().is_some_and(|m| !m.private));
    }
}
