//! Board menu (components/boards/BoardMenu.tsx SubBoardMenu): the board's Trash dialog and CSV export.
//! Members, custom fields, details, archive and delete live in Project settings in the Rust build.
use super::settings::TrashModal;
use crate::{api, fill, icons, ui::{self, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

const ITEM: &str = "w-full flex items-center gap-2.5 px-2.5 min-h-11 py-2 rounded text-left text-xs leading-[1.5] text-fg hover:bg-surface-2 focus-visible:bg-surface-2";

/// Which board's Trash dialog is open. It lives above the board view so a refresh after a restore keeps it open.
#[derive(Clone, Copy)]
pub(super) struct TrashOpen(pub RwSignal<Option<String>>);

#[component]
pub(super) fn TrashHost(refresh: Callback<()>) -> impl IntoView {
    let trash = expect_context::<TrashOpen>().0;
    move || trash.get().map(|id| view! { <TrashModal board_id=id refresh=refresh back=Callback::new(move |_| trash.set(None)) board_only=true /> })
}

#[component]
pub(super) fn BoardMenu(board_id: String, finances: String, settings: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    let trash = expect_context::<TrashOpen>().0;
    let count = RwSignal::new(0usize);
    let id = StoredValue::new(board_id);
    let toggle = move |_| {
        let now = !open.get_untracked();
        open.set(now);
        if now {
            let id = id.get_value();
            spawn_local(async move {
                if let Ok(Value::Array(l)) = api::get::<Value>(&format!("/api/boards/{id}/trash")).await { count.try_set(l.len()); }
            });
        }
    };
    view! {
        <div class="relative">
            <button aria-label="Board menu" aria-haspopup="menu" aria-expanded=move || open.get().to_string() on:click=toggle
                class=move || if open.get() { "size-control grid place-items-center rounded-full border transition-colors border-brand bg-brand text-white hover:bg-brand-600" }
                    else { "size-control grid place-items-center rounded-full border transition-colors border-transparent bg-surface-2 hover:bg-hover" }>
                <span class="contents [&>svg]:size-[18px]" inner_html=icons::DOTS></span>
            </button>
            <Show when=move || open.get()>
                <div class="fixed inset-0 z-40" on:click=move |_| open.set(false)></div>
                <div role="menu" aria-label="Board" class="absolute right-0 top-full mt-2 z-50 w-[280px] rounded-xl bg-surface-2 p-1.5 flex flex-col gap-0.5 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]"
                    on:keydown=move |e| if e.key() == "Escape" { open.set(false) }>
                    <a role="menuitem" autofocus class=ITEM href=finances.clone() on:click=move |_| open.set(false)>
                        <Svg html=ui::lucide(ui::lucide::DOLLAR_SIGN, "size-4 text-subtle") /><span class="flex-1">"Finances"</span>
                    </a>
                    <button role="menuitem" class=ITEM on:click=move |_| { open.set(false); settings.run(()); }>
                        <Svg html=ui::lucide(ui::lucide::SETTINGS, "size-4 text-subtle") /><span class="flex-1">"Project settings"</span>
                    </button>
                    <div class="h-2" aria-hidden="true"></div>
                    <p class="pl-2.5 pt-1.5 pb-1 eyebrow text-xs">"Board"</p>
                    <button role="menuitem" class=ITEM on:click=move |_| { open.set(false); trash.set(Some(id.get_value())); }>
                        <Svg html=ui::fill(fill::TRASH, "size-4 text-subtle") /><span class="flex-1">"Trash"</span>
                        <span class="text-muted">{move || if count.get() > 0 { count.get().to_string() } else { String::new() }}</span>
                    </button>
                    <a role="menuitem" class=ITEM href=move || format!("/api/boards/{}/export", id.get_value()) download="" on:click=move |_| open.set(false)>
                        <Svg html=ui::lucide(ui::lucide::DOWNLOAD, "size-4 text-subtle") /><span class="flex-1">"Export CSV"</span>
                    </a>
                </div>
            </Show>
        </div>
    }
}
