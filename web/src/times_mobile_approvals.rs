//! Approvals on phones (src/components/mobile/times/MobileApprovalsTab.tsx, MobileApprovalsClient.tsx): Figma Mobile
//! Screens → Times: Approvals (Owner) 2586:22398, Approvals (Manager · 2 waiting) 2586:22614, Approvals — Review
//! (pushed) 2586:22871, Approvals — All caught up 2586:23221, Sheet – Send back 2586:22996 and Sheet – Approve all
//! 2586:23100. One card per person per pay period from the desktop data (/api/times/approvals), plus the overtime days
//! from /api/times/mobile/approvals.
use super::*;

/// MobileApprovalsTab DAY_TARGET_SEC.
const DAY_TARGET_SEC: i64 = 8 * 3600;

#[derive(Clone, Deserialize, Default)]
struct OverDay {
    label: String,
    sec: i64,
}
#[derive(Clone, Deserialize, Default)]
struct Extra {
    over: std::collections::HashMap<String, Vec<OverDay>>,
}

/// "9 – 22 Dec 2026" (month on both ends when the period spans two).
fn period_label(start: &str) -> String {
    let end = add_iso(start, 13);
    let a = if start[5..7] == end[5..7] { fmt_day(start, "%-d") } else { fmt_day(start, "%-d %b") };
    format!("{a} – {}", fmt_day(&end, "%-d %b %Y"))
}
fn first(name: &str) -> String { name.split(' ').next().unwrap_or(name).to_string() }
fn status(s: &str) -> (&'static str, &'static str) {
    match s {
        "SUBMITTED" => ("tag-warning", "Waiting"),
        "APPROVED" => ("tag-done", "Approved"),
        "REJECTED" => ("tag-delayed", "Sent back"),
        _ => ("tag-new", "Not submitted"),
    }
}

#[component]
pub fn ApprovalsPhone(tabs: Tabs) -> impl IntoView {
    let q = use_query_map();
    let data = RwSignal::new(None::<Approvals>);
    let extra = RwSignal::new(Extra::default());
    let error = RwSignal::new(None::<String>);
    let url = Memo::new(move |_| {
        let p = q.with(|q| q.get("period"));
        match p { Some(p) => format!("/api/times/approvals?period={p}"), None => "/api/times/approvals".into() }
    });
    let review = Memo::new(move |_| q.with(|q| q.get("review")).filter(|r| !r.is_empty()));
    let load = move || {
        let mut u = url.get_untracked();
        if let Some(r) = review.get_untracked() { u = format!("{u}{}review={r}", if u.contains('?') { "&" } else { "?" }); }
        api::load::<Approvals>(&u, move |r| match r {
                Ok(a) => {
                    let p = a.period.start.clone();
                    error.try_set(None);
                    data.try_set(Some(a));
                    { let p = p.clone(); spawn_local(async move { if let Ok(x) = api::get::<Extra>(&format!("/api/times/mobile/approvals?period={p}")).await { extra.try_set(x); } }); }
                }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    Effect::new(move |_| {
        url.with(|_| ());
        review.with(|_| ());
        load();
    });
    let tabs_reload = use_context::<TabsReload>();
    let ui = Ui::new(Callback::new(move |_| {
        load();
        if let Some(t) = tabs_reload { t.0.run(()); }
    }));
    let tabs = StoredValue::new(tabs);
    let desc = Signal::derive(move || data.with(|d| d.as_ref().map(|d| d.subtitle.clone()).unwrap_or_default()));
    // Pushed review screen: only for a submission waiting for me.
    let reviewing = Memo::new(move |_| {
        let r = review.get()?;
        data.with(|d| {
            let d = d.as_ref()?;
            let ok = d.rows.iter().any(|x| x.user_id == r && x.can_review);
            d.review.as_ref().filter(|x| ok && x.user_id == r).map(|x| x.user_id.clone())
        })
    });
    view! {
        {move || match reviewing.get().and_then(|_| data.with_untracked(|d| d.as_ref().and_then(|d| d.review.clone().map(|r| (r, d.period.start.clone()))))) {
            Some((r, period)) => view! { <ReviewScreen r=r period=period ui=ui /> }.into_any(),
            None => view! {
                <SectionTabs tabs=tabs.get_value() active="approvals" description=desc />
                {move || match (data.get(), error.get()) {
                    (Some(d), _) => list_body(d, extra, ui).into_any(),
                    (None, Some(e)) => view! { <p class="md:hidden px-4 pt-4 text-sm text-delayed" role="alert">{e}</p> }.into_any(),
                    (None, None) => view! { <div class="md:hidden px-4 pt-4"><crate::ui::SkelRows rows=5 /></div> }.into_any(),
                }}
            }.into_any(),
        }}
    }
}

fn list_body(d: Approvals, extra: RwSignal<Extra>, ui: Ui) -> impl IntoView {
    let p = d.period.start.clone();
    let label = period_label(&p);
    let end = add_iso(&p, 13);
    let closed = end <= today_iso();
    let pay = fmt_day(&add_iso(&p, 18), "%-d %b");
    let waiting = d.rows.iter().filter(|r| r.can_review).count();
    let leave = d.leave_waiting;
    let any = !d.rows.is_empty();
    let approve_all = RwSignal::new(false);
    let send_back = RwSignal::new(None::<(String, String)>);
    let p_all = p.clone();
    let p_back = p.clone();
    view! {
        <div class=M_PAGE>
            {(waiting > 0).then(|| view! {
                <div class="w-full">
                    <h2 class="text-xl leading-[1.3] font-semibold">{format!("Pay period · {label}")}</h2>
                    <p class="text-[13px] leading-[1.5] text-muted">
                        {format!("{waiting} waiting{} · payroll runs {pay}", if closed { format!(" · closed {}", fmt_day(&end, "%-d %b")) } else { String::new() })}
                    </p>
                </div>
            })}
            {period_nav(ap_href(&d.prev), ap_href(&d.next), label.clone(), "w-full")}

            {(leave > 0).then(|| view! {
                <a href="/timesheet?tab=timeoff" class=format!("{M_CARD} p-4 flex items-center gap-3 active:bg-surface-2")>
                    <span class="flex-1 min-w-0 text-[15px] leading-[1.5] font-semibold">{format!("{leave} time off {} waiting", if leave == 1 { "request" } else { "requests" })}</span>
                    <span class="text-[13px] font-semibold text-brand-text">"Review"</span>
                </a>
            })}

            {(waiting == 0).then(|| view! {
                <section class=format!("{M_CARD} px-6 py-8 flex flex-col items-center text-center gap-3")>
                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center text-brand-text" inner_html=ui::fill(crate::fill::SQUARE_CHECK, "size-6")></span>
                    <p class="text-[17px] leading-[1.4] font-semibold">{if any { "You’re all caught up — nothing to approve." } else { "Nobody in your team logged time in this pay period." }}</p>
                    {any.then(|| view! { <p class="text-[13px] leading-[1.5] text-muted">{format!("Payroll runs {pay}.")}</p> })}
                </section>
            })}

            {d.rows.iter().map(|r| {
                let (cls, text) = status(&r.status);
                let can_act = r.can_review;
                let review_href = format!("/timesheet?tab=approvals&period={p}&review={}", r.user_id);
                let head = {
                    let (name, photo, title) = (r.name.clone(), r.photo.clone(), r.title.clone());
                    move || view! {
                        <crate::Avatar name=name.clone() size=32 photo=photo.clone() />
                        <span class="flex-1 min-w-0">
                            <span class="block text-[15px] leading-[1.5] font-semibold truncate">{name.clone()}</span>
                            {(!title.is_empty()).then(|| view! { <span class="block text-[13px] leading-[1.5] text-muted truncate">{title.clone()}</span> })}
                        </span>
                    }
                };
                let uid = r.user_id.clone();
                let over = move || if can_act { extra.with(|x| x.over.get(&uid).cloned().unwrap_or_default()) } else { vec![] };
                let submitted = match &r.submitted {
                    Some(s) => format!("Submitted {s}"),
                    None if r.total_sec > 0 => "Not submitted yet".into(),
                    None => "No time in this period".into(),
                };
                let (uid1, uid2, name1, name2) = (r.user_id.clone(), r.user_id.clone(), r.name.clone(), r.name.clone());
                let p1 = p.clone();
                let view_href = format!("/timesheet?tab=sheet&user={}&week={p}&view=period", r.user_id);
                view! {
                    <article class=format!("{M_CARD} p-4 flex flex-col gap-3")>
                        <div class="flex items-center gap-2.5">
                            {if can_act {
                                view! { <a href=review_href class="flex-1 min-w-0 flex items-center gap-2.5" aria-label=format!("Review {}", r.name)>{head()}</a> }.into_any()
                            } else {
                                view! { <span class="flex-1 min-w-0 flex items-center gap-2.5">{head()}</span> }.into_any()
                            }}
                            <span class=format!("{cls} font-medium shrink-0")>{text}</span>
                        </div>
                        <dl class="grid grid-cols-4 gap-2">
                            {[("Week 1", r.week1_sec), ("Week 2", r.week2_sec), ("Total", r.total_sec), ("Billable", r.billable_sec)].into_iter().map(|(k, v)| view! {
                                <div><dt class="text-[13px] leading-[1.5] text-muted">{k}</dt><dd class="text-[15px] leading-[1.5] font-semibold tabular-nums">{hm(v)}</dd></div>
                            }).collect_view()}
                        </dl>
                        <p class="text-[13px] leading-[1.5] text-muted">{submitted}</p>
                        {move || { let o = over(); (!o.is_empty()).then(|| view! {
                            <ul>{check_row(false, format!("Needs a look: overtime · {}", o.iter().take(2).map(|x| format!("{} {}", x.label, hm(x.sec))).collect::<Vec<_>>().join(", ")))}</ul>
                        }) }}
                        {if can_act {
                            view! {
                                <div class="grid grid-cols-2 gap-3">
                                    <button type="button" class=M_BTN_SECONDARY disabled=move || ui.pending.get() on:click=move |_| send_back.set(Some((uid1.clone(), name1.clone())))>"Send back"</button>
                                    <button type="button" class=M_BTN_PRIMARY disabled=move || ui.pending.get()
                                        on:click=move |_| ui.act("/api/time/review".into(), json!({ "period": p1.clone(), "userId": uid2.clone(), "action": "approve" }), Some(format!("{name2}'s timesheet approved")), || {})>"Approve"</button>
                                </div>
                            }.into_any()
                        } else {
                            view! { <a href=view_href class="self-start min-h-11 flex items-center text-[13px] font-semibold text-brand-text">"View"</a> }.into_any()
                        }}
                    </article>
                }
            }).collect_view()}

            {(waiting > 1).then(|| view! {
                <div class=format!("{M_STICKY} w-full")>
                    <button type="button" class=format!("{M_BTN_PRIMARY} w-full shadow-elev-2") on:click=move |_| approve_all.set(true)>{format!("Approve all · {waiting}")}</button>
                </div>
            })}
            {(waiting > 0).then(|| view! { <p class="text-[13px] leading-[1.5] text-faint">"Tap a name to review the hours per day before you decide."</p> })}

            {(!d.previous.is_empty()).then(|| view! {
                <section aria-labelledby="m-prev" class=format!("{M_CARD} px-4 pt-4 pb-1")>
                    <h2 id="m-prev" class="text-[17px] leading-[1.4] font-semibold pb-1">"Previous periods"</h2>
                    <ul class="divide-y divide-line">
                        {d.previous.iter().map(|r| {
                            let (cls, text) = match r.status.as_str() {
                                "closed" => ("tag-done", "Closed"),
                                "approved" => ("tag-done", "Approved"),
                                "partial" => ("tag-warning", "Partly approved"),
                                _ if r.people_total > 0 => ("tag-new", "Open"),
                                _ => ("tag-new", "No time"),
                            };
                            view! {
                                <li>
                                    <a href=ap_href(&r.start) class="flex items-start gap-3 py-3">
                                        <span class="flex-1 min-w-0">
                                            <span class="block text-[15px] leading-[1.5] font-semibold">{period_label(&r.start)}</span>
                                            <span class="block text-[13px] leading-[1.5] text-muted">
                                                {format!("{} of {} people · {}{}", r.people, r.people_total, hm(r.total_sec), r.approved_by.as_ref().map(|b| format!(" · approved by {b}")).unwrap_or_default())}
                                            </span>
                                        </span>
                                        <span class=format!("{cls} shrink-0")>{text}</span>
                                    </a>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                </section>
            })}
        </div>
        <Show when=move || approve_all.get()>
            {
                let p = p_all.clone();
                view! {
                    <ConfirmSheet title=format!("Approve {waiting} timesheet{}?", if waiting == 1 { "" } else { "s" }) body="Approved time is locked and counts towards this pay run."
                        confirm_label=if waiting == 1 { "Approve 1" } else { "Approve all" }
                        on_confirm=Callback::new(move |_| { approve_all.set(false); ui.act("/api/time/review".into(), json!({ "period": p.clone(), "action": "approve" }), Some("Timesheets approved".into()), || {}); })
                        on_cancel=Callback::new(move |_| approve_all.set(false)) />
                }
            }
        </Show>
        {move || send_back.get().map(|(uid, name)| {
            let p = p_back.clone();
            view! {
                <ConfirmSheet title=format!("Send back {}'s timesheet?", first(&name)) body="They see this note, fix their time and resubmit." confirm_label="Send back" danger=true
                    field=("Note".to_string(), String::new(), true)
                    on_confirm=Callback::new(move |note: String| { send_back.set(None); ui.act("/api/time/review".into(), json!({ "period": p.clone(), "userId": uid.clone(), "action": "reject", "note": note }), Some("Timesheet sent back".into()), || {}); })
                    on_cancel=Callback::new(move |_| send_back.set(None)) />
            }
        })}
    }
}

/// Approvals — Review (pushed): totals, the hours-per-day chart against the 8:00 target, a link to the timesheet, the
/// reason field and pinned Send back / Approve <hours>.
#[component]
fn ReviewScreen(r: ApReview, period: String, ui: Ui) -> impl IntoView {
    let back = ap_href(&period);
    let label = period_label(&period);
    use_pushed_bar(PushedBar {
        title: format!("Reviewing {}", r.name),
        caption: Some(label.rsplit_once(' ').map(|x| x.0.to_string()).unwrap_or(label)),
        back: back.clone(),
        action: None,
        hide_tab_bar: true,
    });
    let max = r.days.iter().map(|d| d.sec as f64).fold(DAY_TARGET_SEC as f64 * 1.25, f64::max);
    let over = r.overtime_sec > 0;
    let note = RwSignal::new(String::new());
    let err = RwSignal::new(false);
    let navigate = StoredValue::new_local(use_navigate());
    let back = StoredValue::new(back);
    let done = move || navigate.with_value(|n| n(&back.get_value(), Default::default()));
    let (uid1, uid2, p1, p2) = (r.user_id.clone(), r.user_id.clone(), period.clone(), period.clone());
    let name = r.name.clone();
    let hint = format!("Tell {} what to fix before sending it back.", r.first_name);
    view! {
        <div class=format!("{M_PAGE} pb-28")>
            <p class="text-[13px] leading-[1.5] text-muted">
                {format!("{} · {} billable · {} non-billable · {}", hm(r.total_sec), hm(r.billable_sec), hm(r.total_sec - r.billable_sec), if over { format!("{} overtime", hm(r.overtime_sec)) } else { "no overtime".into() })}
            </p>
            {if over {
                view! { <span class="tag-warning font-medium self-start">{format!("Needs a look: overtime · {}", r.over_days.join(", "))}</span> }.into_any()
            } else {
                view! { <span class="tag-done font-medium self-start">"Ready to approve"</span> }.into_any()
            }}
            <section aria-labelledby="m-perday" class=format!("{M_CARD} p-4 flex flex-col gap-3")>
                <div>
                    <h2 id="m-perday" class="text-[17px] leading-[1.4] font-semibold">"Hours per day"</h2>
                    <p class="text-[13px] leading-[1.5] text-muted">"Against the 8:00 daily target"</p>
                </div>
                <ol class="grid gap-1 items-end h-[120px]" style="grid-template-columns:repeat(14,minmax(0,1fr))">
                    {r.days.iter().enumerate().map(|(i, d)| {
                        let day = add_iso(&period, i as i64);
                        let bar = if d.sec > DAY_TARGET_SEC { "w-full rounded-[3px] bg-warning" } else if d.sec > 0 { "w-full rounded-[3px] bg-brand" } else { "w-full rounded-[3px] bg-line-strong" };
                        let h = if d.sec > 0 { format!("height:{}px", (d.sec as f64 / max * 90.0).max(6.0)) } else { "height:3px".into() };
                        view! {
                            <li class="h-full flex flex-col justify-end items-center gap-1.5" aria-label=format!("{}: {}", fmt_day(&day, "%a %-d %b"), hm(d.sec))>
                                <span class=bar style=h></span>
                                <span aria-hidden="true" class="text-[13px] leading-none text-muted">{fmt_day(&day, "%a").chars().next().map(String::from).unwrap_or_default()}</span>
                            </li>
                        }
                    }).collect_view()}
                </ol>
            </section>
            <a href=format!("/timesheet?tab=sheet&user={}&week={period}&view=period", r.user_id) class="min-h-11 flex items-center gap-1 text-[15px] font-semibold text-brand-text">
                {format!("Open {}’s timesheet →", r.first_name)}
            </a>
            <label class="flex flex-col gap-2 w-full">
                <span class=M_LABEL>"Reason if you send it back"</span>
                <input prop:value=move || note.get() on:input=move |e| { note.set(event_target_value(&e)); err.set(false); } placeholder="e.g. Thursday overtime needs a task note"
                    maxlength="500" aria-invalid=move || err.get().to_string() aria-describedby="m-review-hint" class=M_FIELD />
                <span id="m-review-hint" role=move || err.get().then_some("alert") class=move || if err.get() { "text-[13px] leading-[1.5] text-delayed" } else { "text-[13px] leading-[1.5] text-muted" }>{hint}</span>
            </label>
            <div class="md:hidden fixed inset-x-0 bottom-0 z-40 bg-ink border-t border-line px-4 pt-3 pb-[max(12px,env(safe-area-inset-bottom))] grid grid-cols-2 gap-3">
                <button type="button" class=sheet_btn("secondary") disabled=move || ui.pending.get() on:click=move |_| {
                    let n = note.get_untracked().trim().to_string();
                    if n.is_empty() { err.set(true); return; }
                    ui.act("/api/time/review".into(), json!({ "period": p1.clone(), "userId": uid1.clone(), "action": "reject", "note": n }), Some("Timesheet sent back".into()), done);
                }>"Send back"</button>
                <button type="button" class=sheet_btn("primary") disabled=move || ui.pending.get()
                    on:click=move |_| ui.act("/api/time/review".into(), json!({ "period": p2.clone(), "userId": uid2.clone(), "action": "approve" }), Some(format!("{name}'s timesheet approved")), done)>
                    {format!("Approve {}", hm(r.total_sec))}
                </button>
            </div>
        </div>
    }
}
