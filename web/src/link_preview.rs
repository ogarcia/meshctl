// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What a web address in a message shows of its page, under it: its image,
//! its site, its title and description, as the daemon tells them. One for
//! each message, of the first of its addresses whose page tells something.
//! Each address asked for once while the panel is open, by however many
//! messages have it.

use crate::daemon::{self, Failure};
use leptos::prelude::*;
use leptos::task::spawn_local;
use meshctl_api::LinkPreview;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// What is done with what a page tells, once it does.
type Then = Box<dyn FnOnce(Option<LinkPreview>)>;

/// An address, as asked for or as told.
enum Known {
    /// Asked for, and what waits for it.
    Asking(Vec<Then>),
    /// Told: what its page says, or that it says nothing.
    Told(Option<LinkPreview>),
}

thread_local! {
    static KNOWN: RefCell<HashMap<String, Known>> = RefCell::new(HashMap::new());
}

/// How close to the newest message the thread may be, in pixels, for it
/// to stay there as a preview comes and makes it longer.
const AT_NEWEST: i32 = 24;

/// The address a link opens: as written, `https://` before one written
/// from `www.`.
pub fn opened(link: &str) -> String {
    if link.contains("://") {
        link.to_owned()
    } else {
        format!("https://{link}")
    }
}

/// An address's site, as shown when its page does not name it.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// The open thread, if it is down at its newest message.
fn thread_at_newest() -> Option<web_sys::Element> {
    let list = document().query_selector(".messages").ok().flatten()?;
    let left = list.scroll_height() - list.scroll_top() - list.client_height();
    (left <= AT_NEWEST).then_some(list)
}

/// What a page says of itself, shown; the thread, if it was at its newest,
/// kept there. Not if it is shown as its message is drawn, with the thread
/// perhaps not placed yet: the list still empty would seem at its newest,
/// and be taken there, past the line where what was not read starts.
fn tell(preview: RwSignal<Option<LinkPreview>>, told: LinkPreview, drawing: bool) {
    let newest = if drawing { None } else { thread_at_newest() };
    preview.try_set(Some(told));
    if let Some(list) = newest {
        request_animation_frame(move || list.set_scroll_top(list.scroll_height()));
    }
}

/// What an address's page says of itself, to what waits for it: at once if
/// it was told, once it is if it is being asked for, and asked for if not.
fn look(url: &str, then: Then) {
    // Whether it was told, and what; or to be asked for.
    let told = KNOWN.with_borrow_mut(|known| match known.get_mut(url) {
        Some(Known::Told(told)) => Some(Ok(told.clone())),
        Some(Known::Asking(_)) => None,
        None => {
            known.insert(url.to_owned(), Known::Asking(Vec::new()));
            Some(Err(()))
        }
    });
    match told {
        Some(Ok(told)) => then(told),
        None => KNOWN.with_borrow_mut(|known| {
            if let Some(Known::Asking(waiting)) = known.get_mut(url) {
                waiting.push(then);
            }
        }),
        Some(Err(())) => {
            let url = url.to_owned();
            spawn_local(async move {
                let told = daemon::link_preview(&url).await;
                let waiting = KNOWN.with_borrow_mut(|known| {
                    let waiting = match known.remove(&url) {
                        Some(Known::Asking(waiting)) => waiting,
                        _ => Vec::new(),
                    };
                    // Not reached, it is asked again another time.
                    if !matches!(told, Err(Failure::Unreachable)) {
                        known.insert(url.clone(), Known::Told(told.clone().ok()));
                    }
                    waiting
                });
                let told = told.ok();
                for waiting in waiting {
                    waiting(told.clone());
                }
                then(told);
            });
        }
    }
}

/// Looks at the addresses from the one given on, in order, until a page
/// tells something of itself, and shows it.
fn first_told(
    urls: Rc<Vec<String>>,
    at: usize,
    preview: RwSignal<Option<LinkPreview>>,
    drawing: Rc<Cell<bool>>,
) {
    let Some(url) = urls.get(at).cloned() else {
        return;
    };
    look(
        &url,
        Box::new(move |told| match told {
            Some(told) => tell(preview, told, drawing.get()),
            // Gone from the page, no more is asked.
            None if !preview.is_disposed() => first_told(urls, at + 1, preview, drawing),
            None => {}
        }),
    );
}

/// The preview of the first of a message's web addresses whose page tells
/// something of itself, once it does; nothing until then, or if none does.
#[component]
pub fn LinkCard(urls: Vec<String>) -> impl IntoView {
    let preview = RwSignal::new(None::<LinkPreview>);
    // Told already, it is drawn with its message.
    let drawing = Rc::new(Cell::new(true));
    first_told(Rc::new(urls), 0, preview, Rc::clone(&drawing));
    drawing.set(false);
    // A square image, or nearly, small at the side; a wider one over all.
    let side = RwSignal::new(false);
    let loaded = move |ev: leptos::ev::Event| {
        let image = event_target::<web_sys::HtmlImageElement>(&ev);
        let (width, height) = (image.natural_width(), image.natural_height());
        side.set(height > 0 && f64::from(width) / f64::from(height) < 1.4);
    };
    move || {
        preview.get().map(|told| {
            let site = told
                .site_name
                .clone()
                .unwrap_or_else(|| host(&told.url).to_owned());
            view! {
                <a
                    class="link-card"
                    class:side=side
                    href=opened(&told.url)
                    target="_blank"
                    rel="noopener noreferrer"
                    // Opened, not the message's details or its menu.
                    on:click=|ev| ev.stop_propagation()
                >
                    {told.image.clone().map(|image| {
                        view! { <img src=image alt="" loading="lazy" on:load=loaded /> }
                    })}
                    <span class="text">
                        <span class="site">{site}</span>
                        {told.title.clone().map(|t| view! { <span class="title">{t}</span> })}
                        {told
                            .description
                            .clone()
                            .map(|d| view! { <span class="description">{d}</span> })}
                    </span>
                </a>
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{host, opened};

    #[test]
    fn a_link_opens_on_the_web_and_names_its_site() {
        assert_eq!(opened("www.ozulo.gal/a"), "https://www.ozulo.gal/a");
        assert_eq!(opened("http://x.org"), "http://x.org");
        assert_eq!(host("https://www.ozulo.gal/a?b"), "ozulo.gal");
        assert_eq!(host("http://x.org:8080#y"), "x.org:8080");
    }
}
