use leptos::{prelude::*, task::spawn_local};
use leptos_meta::Title;
use lucide_leptos::FingerprintPattern;

use super::common::{hydrated, notice_view};
use crate::{
    auth::{
        AccountView, PasskeyView, Problem, account, browser,
        ceremony::{Failure, register},
        messages::{
            Notice, Place, UNREACHABLE, WAITING, problem_notice, registered_notice, removed_notice,
        },
        remove_passkey, start_passkey,
    },
    oauth::{AiClientsView, GrantRowView, ai_clients, disconnect},
};

/// Texten när ett program inte gick att koppla från (krav W48).
const NOT_DISCONNECTED: &str = "Programmet gick inte att koppla från. Försök igen.";

/// `/konto` (krav W20–W22 och W47–W49).
#[component]
pub fn AccountPage() -> impl IntoView {
    let loaded = Resource::new(
        || (),
        |()| async {
            let account = account().await?;
            let clients = ai_clients().await?;
            Ok::<_, ServerFnError>((account, clients))
        },
    );

    view! {
        <Title text="Konto – Maya" />
        <h1 class="m-heading-page">"Konto"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <Suspense fallback=|| {
            view! { <p class="page-text">"Hämtar kontot …"</p> }
        }>
            {move || Suspend::new(async move {
                match loaded.await {
                    Ok((view, clients)) => view! { <Account initial=view clients /> }.into_any(),
                    Err(_) => {
                        view! {
                            <div class="m-notice m-notice--danger" role="alert">
                                <span>"Kontot gick inte att hämta. Ladda om sidan för att försöka igen."</span>
                            </div>
                        }
                            .into_any()
                    }
                }
            })}
        </Suspense>
    }
}

#[component]
fn Account(initial: AccountView, clients: AiClientsView) -> impl IntoView {
    let ready = hydrated();
    let data = RwSignal::new(initial);
    let clients = RwSignal::new(clients);
    let notice = RwSignal::new(None::<Notice>);
    let adding = RwSignal::new(false);
    let removing = RwSignal::new(false);
    // Passkeyn som dialogen frågar om.
    let confirm = RwSignal::new(None::<PasskeyView>);

    Effect::new(move |_| {
        if let Some(text) = browser::take_notice(browser::REGISTERED) {
            notice.set(Some(Notice::neutral(text)));
        }
    });

    let reload = move || async move {
        if let Ok(fresh) = account().await {
            data.set(fresh);
        }
        // En borttagen passkey kan ha kopplat från AI-klienter (krav W49).
        if let Ok(fresh) = ai_clients().await {
            clients.set(fresh);
        }
    };
    let add = move |_| {
        if adding.get_untracked() {
            return;
        }
        notice.set(None);
        adding.set(true);
        spawn_local(async move {
            let started = start_passkey().await;
            match register(Place::Account, started).await {
                Ok(registered) => {
                    reload().await;
                    notice.set(Some(registered_notice(
                        &registered.passkey_name,
                        false,
                        false,
                    )));
                }
                Err(Failure::Notice(failed)) => notice.set(Some(failed)),
                Err(Failure::Field(_, text)) => notice.set(Some(Notice::danger(text))),
            }
            adding.set(false);
        });
    };
    let close = move |focus_back: bool| {
        if let Some(passkey) = confirm.get_untracked() {
            confirm.set(None);
            if focus_back {
                let id = format!("remove-{}", passkey.id);
                request_animation_frame(move || browser::focus(&id));
            }
        }
    };
    let remove = move |_| {
        let Some(passkey) = confirm.get_untracked() else {
            return;
        };
        notice.set(None);
        removing.set(true);
        spawn_local(async move {
            match remove_passkey(passkey.id).await {
                Ok(removed) => {
                    reload().await;
                    notice.set(Some(removed_notice(&removed.name, removed.disconnected)));
                    confirm.set(None);
                    request_animation_frame(|| browser::focus("add-passkey"));
                }
                Err(failed) => {
                    notice.set(Some(problem_notice(Place::Account, Problem::of(&failed))));
                    close(true);
                }
            }
            removing.set(false);
        });
    };
    // Dialogen öppnas med fokus på "Avbryt" (krav W22).
    Effect::new(move |_| {
        if confirm.with(Option::is_some) {
            request_animation_frame(|| browser::focus("dialog-cancel"));
        }
    });

    let only_one = move || data.with(|data| data.passkeys.len() <= 1);

    view! {
        <section class="m-card app-account" aria-label="Uppgifter">
            <dl class="app-values">
                <div>
                    <dt>"Namn"</dt>
                    <dd>{move || data.with(|data| data.user.name.clone())}</dd>
                </div>
                <div>
                    <dt>"E-postadress"</dt>
                    <dd>{move || data.with(|data| data.user.email.clone())}</dd>
                </div>
                <div>
                    <dt>"Kontot skapades"</dt>
                    <dd class="m-num">{move || data.with(|data| data.created_at.clone())}</dd>
                </div>
            </dl>
        </section>
        {notice_view(notice)}
        <section class="m-card m-card--flush" aria-labelledby="passkeys-heading">
            <div class="app-card-head">
                <h2 class="m-heading-card" id="passkeys-heading">
                    "Passkeys"
                </h2>
                <button
                    class="m-button m-button--primary"
                    id="add-passkey"
                    type="button"
                    disabled=move || !ready.get() || adding.get()
                    on:click=add
                >
                    <FingerprintPattern size=16 attr:aria-hidden="true" />
                    {move || if adding.get() { WAITING } else { "Lägg till passkey" }}
                </button>
            </div>
            <div class="m-table-scroll">
                <table class="m-table m-table--stack">
                    <thead>
                        <tr>
                            <th scope="col" style="width: 40%">"Namn"</th>
                            <th scope="col" style="width: 22%">"Skapad"</th>
                            <th scope="col" style="width: 22%">"Senast använd"</th>
                            <th scope="col" style="width: 16%">
                                <span class="app-visually-hidden">"Åtgärd"</span>
                            </th>
                        </tr>
                    </thead>
                    <tbody>
                        <For
                            each=move || data.get().passkeys
                            key=|passkey| (passkey.id, passkey.last_used_at.clone(), passkey.current)
                            let:passkey
                        >
                            <Row passkey=passkey.clone() only_one confirm />
                        </For>
                    </tbody>
                </table>
            </div>
            <Show when=only_one>
                <p class="m-field__hint app-card-foot" id="last-passkey">
                    "Lägg till en passkey till innan du tar bort den här."
                </p>
            </Show>
        </section>
        <AiClients clients ready />
        {move || {
            confirm
                .get()
                .map(|passkey| {
                    view! {
                        <div class="m-overlay">
                            <div
                                class="m-card m-card--form app-dialog"
                                role="dialog"
                                aria-modal="true"
                                aria-labelledby="dialog-heading"
                                on:keydown=move |event| {
                                    if event.key() == "Escape" {
                                        close(true);
                                    }
                                }
                            >
                                <h2 class="m-heading-section" id="dialog-heading">
                                    {format!("Ta bort passkeyn {}?", passkey.name)}
                                </h2>
                                <p class="app-dialog__text">
                                    "Du kan inte längre logga in med den. Sessioner som loggade in med den avslutas, och AI-klienter som fick tillgång med den kopplas från. Passkeyn ligger kvar på enheten tills du tar bort den där."
                                </p>
                                <div class="app-dialog__buttons">
                                    <button
                                        class="m-button m-button--md m-button--secondary"
                                        id="dialog-cancel"
                                        type="button"
                                        on:click=move |_| close(true)
                                    >
                                        "Avbryt"
                                    </button>
                                    <button
                                        class="m-button m-button--md m-button--primary"
                                        type="button"
                                        disabled=move || removing.get()
                                        on:click=remove
                                    >
                                        "Ta bort passkey"
                                    </button>
                                </div>
                            </div>
                        </div>
                    }
                })
        }}
    }
}

#[component]
fn Row(
    passkey: PasskeyView,
    only_one: impl Fn() -> bool + Send + Sync + Copy + 'static,
    confirm: RwSignal<Option<PasskeyView>>,
) -> impl IntoView {
    let label = format!("Ta bort passkeyn {}", passkey.name);
    let id = format!("remove-{}", passkey.id);
    let opened = passkey.clone();
    view! {
        <tr>
            <th scope="row">
                <span class="app-passkey-name">
                    {passkey.name.clone()}
                    {passkey.current.then(|| view! { <span class="m-chip m-chip--success">"Används nu"</span> })}
                </span>
            </th>
            <td data-label="Skapad">
                <span class="m-num">{passkey.created_at.clone()}</span>
            </td>
            <td data-label="Senast använd">
                {match passkey.last_used_at.clone() {
                    Some(used) => view! { <span class="m-num">{used}</span> }.into_any(),
                    None => view! { <span>"Inte använd än"</span> }.into_any(),
                }}
            </td>
            <td class="app-row-action">
                <button
                    class="m-button m-button--secondary app-remove"
                    id=id
                    type="button"
                    aria-label=label
                    aria-describedby=move || only_one().then_some("last-passkey")
                    disabled=only_one
                    on:click=move |_| confirm.set(Some(opened.clone()))
                >
                    "Ta bort"
                </button>
            </td>
        </tr>
    }
}

/// Kortet "AI-klienter" med dialogen "Koppla från" (krav W47 och W48).
#[component]
fn AiClients(clients: RwSignal<AiClientsView>, ready: RwSignal<bool>) -> impl IntoView {
    let notice = RwSignal::new(None::<Notice>);
    let busy = RwSignal::new(false);
    // Godkännandet som dialogen frågar om.
    let confirm = RwSignal::new(None::<GrantRowView>);

    let close = move |focus_back: bool| {
        if let Some(grant) = confirm.get_untracked() {
            confirm.set(None);
            if focus_back {
                let id = format!("disconnect-{}", grant.id);
                request_animation_frame(move || browser::focus(&id));
            }
        }
    };
    let confirmed = move |_| {
        let Some(grant) = confirm.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        notice.set(None);
        busy.set(true);
        spawn_local(async move {
            match disconnect(grant.id).await {
                Ok(_) => {
                    clients.update(|view| view.grants.retain(|row| row.id != grant.id));
                    let text = match &grant.client_name {
                        Some(name) => format!("{name} är frånkopplat."),
                        None => "Programmet är frånkopplat.".to_owned(),
                    };
                    notice.set(Some(Notice::neutral(text)));
                    confirm.set(None);
                    request_animation_frame(|| browser::focus("ai-clients-heading"));
                }
                Err(failed) => {
                    let text = match Problem::of(&failed) {
                        Problem::Unreachable => UNREACHABLE,
                        _ => NOT_DISCONNECTED,
                    };
                    notice.set(Some(Notice::danger(text)));
                    close(true);
                }
            }
            busy.set(false);
        });
    };
    // Dialogen öppnas med fokus på "Avbryt" (krav W48).
    Effect::new(move |_| {
        if confirm.with(Option::is_some) {
            request_animation_frame(|| browser::focus("disconnect-cancel"));
        }
    });

    let empty = move || clients.with(|view| view.grants.is_empty());

    view! {
        {notice_view(notice)}
        <section class="m-card m-card--flush" aria-labelledby="ai-clients-heading">
            <div class="app-card-head">
                <h2 class="m-heading-card" id="ai-clients-heading" tabindex="-1">
                    "AI-klienter"
                </h2>
            </div>
            <Show
                when=move || !empty()
                fallback=|| {
                    view! { <p class="page-text app-card-body">"Inga AI-klienter har tillgång."</p> }
                }
            >
                <div class="m-table-scroll">
                    <table class="m-table m-table--stack" aria-labelledby="ai-clients-heading">
                        <thead>
                            <tr>
                                <th scope="col" style="width: 46%">"Program"</th>
                                <th scope="col" style="width: 19%">"Tillgång sedan"</th>
                                <th scope="col" style="width: 19%">"Senast använd"</th>
                                <th scope="col" style="width: 16%">
                                    <span class="app-visually-hidden">"Åtgärd"</span>
                                </th>
                            </tr>
                        </thead>
                        <tbody>
                            <For
                                each=move || clients.get().grants
                                key=|grant| grant.id
                                let:grant
                            >
                                <ClientRow grant ready confirm />
                            </For>
                        </tbody>
                    </table>
                </div>
            </Show>
            <p class="m-field__hint app-card-foot app-break">
                "Lägg till Maya i en AI-klient med adressen "
                <code>{move || clients.with(|view| view.mcp_url.clone())}</code>
                ". Programmet öppnar sedan sidan där du ger tillgång."
            </p>
        </section>
        {move || {
            confirm
                .get()
                .map(|grant| {
                    let heading = match &grant.client_name {
                        Some(name) => format!("Koppla från {name}?"),
                        None => "Koppla från programmet?".to_owned(),
                    };
                    view! {
                        <div class="m-overlay">
                            <div
                                class="m-card m-card--form app-dialog"
                                role="dialog"
                                aria-modal="true"
                                aria-labelledby="disconnect-heading"
                                on:keydown=move |event| {
                                    if event.key() == "Escape" {
                                        close(true);
                                    }
                                }
                            >
                                <h2 class="m-heading-section app-break" id="disconnect-heading">
                                    {heading}
                                </h2>
                                <p class="app-dialog__text">
                                    "Programmet kan inte längre läsa något i Maya. Vill du använda det igen loggar du in från programmet på nytt."
                                </p>
                                <div class="app-dialog__buttons">
                                    <button
                                        class="m-button m-button--md m-button--secondary"
                                        id="disconnect-cancel"
                                        type="button"
                                        on:click=move |_| close(true)
                                    >
                                        "Avbryt"
                                    </button>
                                    <button
                                        class="m-button m-button--md m-button--primary"
                                        type="button"
                                        disabled=move || busy.get()
                                        on:click=confirmed
                                    >
                                        {move || if busy.get() { "Kopplar från …" } else { "Koppla från" }}
                                    </button>
                                </div>
                            </div>
                        </div>
                    }
                })
        }}
    }
}

#[component]
fn ClientRow(
    grant: GrantRowView,
    ready: RwSignal<bool>,
    confirm: RwSignal<Option<GrantRowView>>,
) -> impl IntoView {
    let name = grant.name();
    let label = format!("Koppla från {name}");
    let id = format!("disconnect-{}", grant.id);
    let note = match &grant.passkey_name {
        Some(passkey) => format!("Kan läsa, inte ändra. Fick tillgång med passkeyn {passkey}."),
        None => "Kan läsa, inte ändra.".to_owned(),
    };
    let opened = grant.clone();
    view! {
        <tr>
            <th scope="row" class="m-table__wrap">
                <span class="m-table__title app-break">{name}</span>
                <span class="m-table__note app-break">{note}</span>
            </th>
            <td data-label="Tillgång sedan">
                <span class="m-num">{grant.created_at.clone()}</span>
            </td>
            <td data-label="Senast använd">
                {match grant.last_used_at.clone() {
                    Some(used) => view! { <span class="m-num">{used}</span> }.into_any(),
                    None => view! { <span>"Inte använd än"</span> }.into_any(),
                }}
            </td>
            <td class="app-row-action">
                <button
                    class="m-button m-button--secondary"
                    id=id
                    type="button"
                    aria-label=label
                    disabled=move || !ready.get()
                    on:click=move |_| confirm.set(Some(opened.clone()))
                >
                    "Koppla från"
                </button>
            </td>
        </tr>
    }
}
