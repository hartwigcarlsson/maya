use leptos::{prelude::*, task::spawn_local};
use leptos_meta::Title;
use leptos_router::hooks::{use_navigate, use_params_map};
use lucide_leptos::ArrowLeft;

use super::{
    NotFoundPage,
    common::{FieldErrorText, NoticeView, hydrated, notice_view, redirect, title_text},
};
use crate::{
    auth::{
        Problem, browser,
        messages::{Notice, UNREACHABLE},
    },
    kontoplan::{
        AKTIV_FIELD, AVBRYT_FIELD, Borttagning, KontoPage, KontoView, NAMN_FIELD, PostedKonto,
        posted, read_konto_page, remove_konto,
    },
};

/// Kontot gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Kontot gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Kontot gick inte att spara av ett annat skäl än namnet.
const FAILED: &str = "Kontot gick inte att spara. Försök igen.";
/// Borttagningen gick inte av ett annat skäl än att kontot redan var borta (krav W80).
const REMOVE_FAILED: &str = "Kontot gick inte att ta bort. Försök igen.";

/// `/foretag/<id>/kontoplan/konto/<nummer>` (krav W76). Ett konto som inte finns ger sidan
/// för en okänd sökväg, och utan kontoplan leder sidan till "Skapa kontoplan" (krav S29).
#[component]
pub fn KontoSida() -> impl IntoView {
    let params = use_params_map();
    let key = move || {
        let params = params.read();
        (
            params.get("id").unwrap_or_default(),
            params.get("nummer").unwrap_or_default(),
        )
    };
    let loaded = Resource::new(key, |(id, nummer)| async move {
        // Ett nummer som inte är ett tal finns inte.
        match nummer.parse::<u16>() {
            Ok(nummer) => read_konto_page(id, nummer).await,
            Err(_) => Ok(KontoPage::NotFound),
        }
    });
    let posted = SharedValue::new(posted::<PostedKonto>).into_inner();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar kontot …"</p> }>
            {move || {
                let posted = posted.clone();
                Suspend::new(async move {
                    match loaded.await {
                        Ok(KontoPage::View(view)) => view! { <Konto view posted /> }.into_any(),
                        Ok(KontoPage::NoKontoplan { id }) => {
                            redirect(&format!("/foretag/{id}/kontoplan/ny"));
                            ().into_any()
                        }
                        Ok(KontoPage::NotFound) => view! { <NotFoundPage /> }.into_any(),
                        Err(_) => {
                            view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any()
                        }
                    }
                })
            }}
        </Suspense>
    }
}

#[component]
fn Konto(view: KontoView, posted: Option<PostedKonto>) -> impl IntoView {
    let base = format!("/foretag/{}/kontoplan", view.id);
    let title = format!("Konto {} {} – Maya", view.nummer, view.namn);
    let (namn, aktiv, error, failed) = match posted {
        Some(posted) => (posted.namn, posted.aktiv, posted.error, posted.failed),
        None => (view.namn.clone(), view.aktiv, None, false),
    };
    let ready = hydrated();
    let busy = RwSignal::new(false);
    let cancel = RwSignal::new(false);
    let removing = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let notice = RwSignal::new(None::<Notice>);
    let navigate = use_navigate();

    // Dialogen öppnas med fokus på "Avbryt" (krav W76).
    Effect::new(move |_| {
        if confirm.get() {
            request_animation_frame(|| browser::focus("konto-dialog-cancel"));
        }
    });
    let close_dialog = move || {
        if removing.get_untracked() {
            return;
        }
        confirm.set(false);
        request_animation_frame(|| browser::focus("remove-konto"));
    };
    let id = StoredValue::new(view.id.clone());
    let nummer = view.nummer;
    let remove = move || {
        if removing.get_untracked() {
            return;
        }
        removing.set(true);
        notice.set(None);
        let navigate = navigate.clone();
        spawn_local(async move {
            match remove_konto(id.get_value(), nummer).await {
                // Kontoplanen visar beskedet, också när kontot redan var borta (krav J9).
                Ok(Borttagning::Done { location } | Borttagning::Changed { location }) => {
                    navigate(&location, Default::default());
                    return;
                }
                Err(error) if Problem::of(&error) == Problem::Unreachable => {
                    notice.set(Some(Notice::danger(UNREACHABLE)));
                }
                Err(_) => notice.set(Some(Notice::danger(REMOVE_FAILED))),
            }
            removing.set(false);
            confirm.set(false);
            request_animation_frame(|| browser::focus("remove-konto"));
        });
    };

    let heading = format!("Ta bort konto {} {}?", view.nummer, view.namn);
    let second = if view.fran_urvalet {
        "Kontot kommer från BAS 2026. Lägger du till numret igen blir det ett eget konto. Vill du bara slippa se kontot räcker det att inaktivera det."
    } else {
        "Du kan lägga till numret igen."
    };
    let described = error.is_some().then_some("namn-error");

    view! {
        <Title text=title_text(title) />
        <a class="app-back" href=base.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            "Kontoplan"
        </a>
        <h1 class="m-heading-page">{format!("Konto {}", view.nummer)}</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        // Förslag som väntar och gäller kontot (krav W76).
        {view
            .forslag
            .iter()
            .map(|(forslag_id, text)| {
                view! {
                    <div class="m-notice app-break" role="status">
                        <span>
                            {text.clone()} " "
                            <a href=format!("{base}#forslag-{forslag_id}")>"Visa förslaget"</a>
                        </span>
                    </div>
                }
            })
            .collect_view()}
        <section class="m-card app-org-card" aria-label="Kontot">
            <form
                class="app-org-form"
                method="post"
                action=format!("{base}/konto/{}", view.nummer)
                novalidate
                on:submit=move |_| {
                    if !cancel.get_untracked() {
                        busy.set(true);
                    }
                }
            >
                <dl class="app-values">
                    <div>
                        <dt>"Kontogrupp"</dt>
                        <dd>{view.kontogrupp.clone()}</dd>
                    </div>
                    <div>
                        <dt>"Ursprung"</dt>
                        <dd>{view.ursprung.clone()}</dd>
                    </div>
                </dl>
                <div class="m-field">
                    <label class="m-label" for=NAMN_FIELD>
                        "Namn"
                    </label>
                    <input
                        class="m-input"
                        id=NAMN_FIELD
                        name=NAMN_FIELD
                        type="text"
                        autocomplete="off"
                        aria-required="true"
                        autofocus=error.is_some()
                        aria-invalid=error.is_some().to_string()
                        aria-describedby=described
                        value=namn
                    />
                    {error
                        .map(|error| {
                            view! { <FieldErrorText id="namn-error" text=error.text().to_owned() /> }
                        })}
                </div>
                <div class="m-field">
                    <label class="m-check">
                        <input
                            type="checkbox"
                            id=AKTIV_FIELD
                            name=AKTIV_FIELD
                            value="1"
                            checked=aktiv
                            aria-describedby="aktiv-hint"
                        />
                        "Kontot är aktivt"
                    </label>
                    <p class="m-field__hint app-check-hint" id="aktiv-hint">
                        "Ett inaktivt konto visas bara när du väljer Visa inaktiva. När bokföringen finns i Maya går det inte att bokföra på det."
                    </p>
                </div>
                {failed.then(|| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
                <div class="app-org-form__buttons">
                    <button
                        class="m-button m-button--md m-button--primary"
                        type="submit"
                        disabled=move || busy.get()
                    >
                        {move || if busy.get() { "Sparar …" } else { "Spara" }}
                    </button>
                    <button
                        class="m-button m-button--md m-button--ghost"
                        type="submit"
                        name=AVBRYT_FIELD
                        value="1"
                        on:click=move |_| cancel.set(true)
                    >
                        "Avbryt"
                    </button>
                </div>
            </form>
        </section>
        <section class="m-card m-card--flush app-history" aria-labelledby="historik-heading">
            <div class="app-card-head">
                <h2 class="m-heading-card" id="historik-heading">
                    "Historik"
                </h2>
            </div>
            <div class="m-table-scroll">
                <table class="m-table m-table--stack" aria-labelledby="historik-heading">
                    <thead>
                        <tr>
                            <th scope="col" style="width: 22%">"Tidpunkt"</th>
                            <th scope="col" style="width: 50%">"Händelse"</th>
                            <th scope="col" style="width: 28%">"Av"</th>
                        </tr>
                    </thead>
                    <tbody>
                        {view
                            .historik
                            .iter()
                            .map(|rad| {
                                view! {
                                    <tr>
                                        <th scope="row" class="m-num">{rad.tid.clone()}</th>
                                        <td class="m-table__wrap app-break" data-label="Händelse">
                                            {rad.text.clone()}
                                        </td>
                                        <td class="m-table__wrap app-break" data-label="Av">
                                            {rad.av.clone()}
                                            {rad
                                                .forslag
                                                .clone()
                                                .map(|text| {
                                                    view! { <span class="m-table__note">{text}</span> }
                                                })}
                                        </td>
                                    </tr>
                                }
                            })
                            .collect_view()}
                    </tbody>
                </table>
            </div>
        </section>
        <div class="app-konto-remove">
            {notice_view(notice)}
            <button
                class="m-button m-button--md m-button--secondary"
                id="remove-konto"
                type="button"
                disabled=move || !ready.get() || removing.get()
                on:click=move |_| confirm.set(true)
            >
                "Ta bort konto"
            </button>
            // Utan JavaScript går kontot inte att ta bort (krav W80).
            <Show when=move || !ready.get()>
                <p class="m-field__hint" id="remove-no-javascript">
                    "Att ta bort ett konto kräver JavaScript."
                </p>
            </Show>
        </div>
        {move || {
            let heading = heading.clone();
            let remove = remove.clone();
            confirm
                .get()
                .then(move || {
                    view! {
                        <div class="m-overlay">
                            <div
                                class="m-card m-card--form app-dialog"
                                role="dialog"
                                aria-modal="true"
                                aria-labelledby="konto-dialog-heading"
                                on:keydown=move |event| {
                                    if event.key() == "Escape" {
                                        close_dialog();
                                    }
                                }
                            >
                                <h2 class="m-heading-section app-break" id="konto-dialog-heading">
                                    {heading}
                                </h2>
                                <p class="app-dialog__text">
                                    "Kontot försvinner ur kontoplanen. Att det fanns och togs bort sparas i företagets historik."
                                </p>
                                <p class="app-dialog__text">{second}</p>
                                <div class="app-dialog__buttons">
                                    <button
                                        class="m-button m-button--md m-button--secondary"
                                        id="konto-dialog-cancel"
                                        type="button"
                                        on:click=move |_| close_dialog()
                                    >
                                        "Avbryt"
                                    </button>
                                    <button
                                        class="m-button m-button--md m-button--primary"
                                        id="konto-dialog-confirm"
                                        type="button"
                                        disabled=move || removing.get()
                                        on:click=move |_| remove()
                                    >
                                        {move || if removing.get() { "Tar bort …" } else { "Ta bort konto" }}
                                    </button>
                                </div>
                            </div>
                        </div>
                    }
                })
        }}
    }
}
