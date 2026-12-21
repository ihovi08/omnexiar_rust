//! Smooth board updates (FLIP): note where each card and scroll area is, let the screen change,
//! then keep the scroll positions and slide every card from its old spot to its new one.
//! Cards carry `data-flip="<id>"`; scroll areas carry `data-keep-scroll="<key>"`.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::HtmlElement;

thread_local! {
    // Where the pointer held the card when the drag started, and where the card was let go.
    static GRAB: Cell<(f64, f64)> = const { Cell::new((0.0, 0.0)) };
    static DROP: RefCell<Option<(String, f64, f64)>> = const { RefCell::new(None) };
}

/// A drag started: remember where on the card it was picked up.
pub fn grab(card: &web_sys::Element, client_x: i32, client_y: i32) {
    let r = card.get_bounding_client_rect();
    GRAB.with(|g| g.set((client_x as f64 - r.left(), client_y as f64 - r.top())));
}

/// The card was dropped here: it glides from the drop point, not from its old place.
pub fn dropped_at(id: &str, client_x: i32, client_y: i32) {
    let (dx, dy) = GRAB.with(|g| g.get());
    DROP.with(|d| *d.borrow_mut() = Some((id.to_string(), client_x as f64 - dx, client_y as f64 - dy)));
}

pub struct Snap {
    cards: HashMap<String, (f64, f64)>,
    scroll: HashMap<String, (i32, i32)>,
}

fn all(selector: &str) -> Vec<HtmlElement> {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return Vec::new() };
    let Ok(list) = doc.query_selector_all(selector) else { return Vec::new() };
    (0..list.length()).filter_map(|i| list.item(i)?.dyn_into::<HtmlElement>().ok()).collect()
}

fn reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-reduced-motion: reduce)").ok().flatten())
        .is_some_and(|m| m.matches())
}

/// Where everything is now.
pub fn capture() -> Snap {
    let cards = all("[data-flip]").into_iter().filter_map(|el| {
        let r = el.get_bounding_client_rect();
        Some((el.get_attribute("data-flip")?, (r.left(), r.top())))
    }).collect();
    let scroll = all("[data-keep-scroll]").into_iter().filter_map(|el| {
        Some((el.get_attribute("data-keep-scroll")?, (el.scroll_left(), el.scroll_top())))
    }).collect();
    let mut cards: HashMap<String, (f64, f64)> = cards;
    if let Some((id, x, y)) = DROP.with(|d| d.borrow_mut().take()) {
        cards.insert(id, (x, y));
    }
    Snap { cards, scroll }
}

/// After the screen has changed (next frame, before it is painted): put the scroll positions back,
/// then animate each card from where it was. Cards that weren't on screen before fade in.
pub fn play(snap: Snap) {
    let Some(w) = web_sys::window() else { return };
    let cb = Closure::once_into_js(move || {
        for el in all("[data-keep-scroll]") {
            if let Some((x, y)) = el.get_attribute("data-keep-scroll").and_then(|k| snap.scroll.get(&k).copied()) {
                el.set_scroll_left(x);
                el.set_scroll_top(y);
            }
        }
        if reduced_motion() {
            return;
        }
        let mut moving = Vec::new();
        for el in all("[data-flip]") {
            let Some(id) = el.get_attribute("data-flip") else { continue };
            let r = el.get_bounding_client_rect();
            let s = el.style();
            match snap.cards.get(&id) {
                Some(&(x, y)) => {
                    let (dx, dy) = (x - r.left(), y - r.top());
                    if dx.abs() < 0.5 && dy.abs() < 0.5 {
                        continue;
                    }
                    let _ = s.set_property("transition", "none");
                    let _ = s.set_property("transform", &format!("translate({dx}px, {dy}px)"));
                }
                None if !snap.cards.is_empty() => {
                    let _ = s.set_property("transition", "none");
                    let _ = s.set_property("opacity", "0");
                    let _ = s.set_property("transform", "scale(0.97)");
                }
                None => continue,
            }
            moving.push(el);
        }
        if moving.is_empty() {
            return;
        }
        // Make the browser take the starting positions, then let go so they glide into place.
        if let Some(first) = moving.first() {
            let _ = first.offset_width();
        }
        for el in &moving {
            let s = el.style();
            let _ = s.set_property("transition", "transform 340ms cubic-bezier(0.33, 1, 0.68, 1), opacity 240ms ease-out");
            let _ = s.remove_property("transform");
            let _ = s.remove_property("opacity");
        }
        let done = Closure::once_into_js(move || {
            for el in &moving {
                let _ = el.style().remove_property("transition");
            }
        });
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(done.unchecked_ref(), 380);
        }
    });
    let _ = w.request_animation_frame(cb.unchecked_ref());
}
