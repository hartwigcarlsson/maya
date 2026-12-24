use leptos::{
    html::{Form, H1},
    prelude::*,
};
use leptos_meta::Title;
use leptos_router::hooks::{use_location, use_navigate, use_params_map};
use lucide_leptos::{ArrowLeft, Plus};

use super::{
    NotFoundPage,
    common::{NoticeView, redirect},
};
use crate::{
    auth::{browser, messages::Notice},
    kontoplan::{
        KontoRad, Konton, KontoplanPage, KontoplanView, Tal, Tomt, read_kontoplan_page, tal,
    },
};

/// Kontoplanen gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Kontoplanen gick inte att hämta. Ladda om sidan för att försöka igen.";

/// `/foretag/<id>/kontoplan` (krav W72–W74). Filtret står i queryn och hämtas från servern
/// (krav S33). Utan kontoplan leder sidan till "Skapa kontoplan", och ett företag som inte
/// finns eller inte är användarens ger sidan för en okänd sökväg (krav S29).
#[component]
pub fn KontoplanSida() -> impl IntoView {
    let params = use_params_map();
    let location = use_location();
    let key = move || {
        (
            params.read().get("id").unwrap_or_default(),
            location.search.get(),
        )
    };
    let loaded = Resource::new(key, |(id, query)| read_kontoplan_page(id, query));

    view! {
        <Transition fallback=|| view! { <p class="page-text">"Hämtar kontoplanen …"</p> }>
            {move || Suspend::new(async move {
                match loaded.await {
                    Ok(KontoplanPage::View(view)) => view! { <Kontoplan view=*view /> }.into_any(),
                    Ok(KontoplanPage::NoKontoplan { id }) => {
                        redirect(&format!("/foretag/{id}/kontoplan/ny"));
                        ().into_any()
                    }
                    Ok(KontoplanPage::NotFound) => view! { <NotFoundPage /> }.into_any(),
                    Err(_) => view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any(),
                }
            })}
        </Transition>
    }
}

#[component]
fn Kontoplan(view: KontoplanView) -> impl IntoView {
    let base = format!("/foretag/{}/kontoplan", view.id);
    let title = format!("Kontoplan – {} – Maya", view.name);
    let heading = NodeRef::<H1>::new();
    // Efter att kontoplanen har skapats får rubriken fokus (krav W72). Effekter körs bara i
    // webbläsaren, och rubriken finns först en frame efter att sidan har satts in.
    if view.skapad_nu {
        Effect::new(move |_| {
            if heading.get().is_some() {
                request_animation_frame(|| browser::focus("page-heading"));
            }
        });
    }
    let form = NodeRef::<Form>::new();
    let navigate = use_navigate();
    let klass = view.klass.clone();
    // Med JavaScript går sökningen till adressen utan tomma värden, och kryssrutan skickar
    // formuläret själv (krav W73).
    let search = {
        let base = base.clone();
        move || {
            let Some(form) = form.get_untracked() else {
                return;
            };
            let value = |name: &str| {
                form.query_selector(&format!("[name={name}]"))
                    .ok()
                    .flatten()
                    .and_then(|element| {
                        use leptos::wasm_bindgen::JsCast;
                        element.dyn_into::<leptos::web_sys::HtmlInputElement>().ok()
                    })
            };
            let sok = value("sok").map(|input| input.value()).unwrap_or_default();
            let inaktiva = value("inaktiva").is_some_and(|input| input.checked());
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            if !klass.is_empty() {
                query.append_pair("klass", &klass);
            }
            if !sok.trim().is_empty() {
                query.append_pair("sok", sok.trim());
            }
            if inaktiva {
                query.append_pair("inaktiva", "1");
            }
            let query = query.finish();
            let target = if query.is_empty() {
                base.clone()
            } else {
                format!("{base}?{query}")
            };
            navigate(&target, Default::default());
        }
    };
    let on_change = {
        let search = search.clone();
        move |_| search()
    };
    let on_submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        search();
    };

    view! {
        <Title text=title />
        <a class="app-back app-break" href=format!("/foretag/{}", view.id)>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {view.name.clone()}
        </a>
        <div class="app-page-head">
            <h1 class="m-heading-page" id="page-heading" tabindex="-1" node_ref=heading>
                "Kontoplan"
            </h1>
            <a class="m-button m-button--md m-button--primary" href=format!("{base}/nytt-konto")>
                <Plus size=18 attr:aria-hidden="true" />
                "Lägg till konto"
            </a>
        </div>
        <p class="page-text app-kontoplan-meta">{view.skapad.clone()}</p>
        <div class="m-rule-double" aria-hidden="true"></div>
        {view.besked.clone().map(|text| view! { <NoticeView notice=Notice::neutral(text) /> })}
        <section class="m-card m-card--flush app-konton" aria-labelledby="konton-heading">
            <div class="app-card-head">
                <h2 class="m-heading-card" id="konton-heading">
                    "Konton"
                </h2>
            </div>
            <div class="app-card-body app-konto-filter">
                <nav aria-label="Kontoklass">
                    <div class="m-tabs app-konto-tabs">
                        {view
                            .flikar
                            .iter()
                            .map(|flik| {
                                view! {
                                    <a
                                        class="m-tab"
                                        href=flik.href.clone()
                                        aria-current=flik.selected.then_some("true")
                                    >
                                        {flik.label.clone()}
                                        <span class="m-tab__count m-num">{tal(flik.count)}</span>
                                    </a>
                                }
                            })
                            .collect_view()}
                    </div>
                </nav>
                <form
                    class="app-konto-search"
                    role="search"
                    method="get"
                    action=base.clone()
                    node_ref=form
                    on:submit=on_submit
                >
                    {(!view.klass.is_empty())
                        .then(|| view! { <input type="hidden" name="klass" value=view.klass.clone() /> })}
                    <div class="m-field app-konto-search__field">
                        <label class="m-label" for="sok">
                            "Sök konto"
                        </label>
                        <input
                            class="m-input m-input--compact"
                            id="sok"
                            name="sok"
                            type="search"
                            placeholder="Nummer eller namn"
                            autocomplete="off"
                            value=view.sok.clone()
                        />
                    </div>
                    <label class="m-check">
                        <input
                            type="checkbox"
                            id="inaktiva"
                            name="inaktiva"
                            value="1"
                            checked=view.inaktiva
                            on:change=on_change
                        />
                        "Visa inaktiva"
                    </label>
                    <button class="m-button m-button--secondary" type="submit">
                        "Sök"
                    </button>
                </form>
                <p class="app-konto-status" role="status" id="konton-status">
                    "Visar "
                    {if view.visas == view.totalt {
                        view! { <Konton n=view.totalt /> }.into_any()
                    } else {
                        view! {
                            <Tal n=view.visas />
                            " av "
                            <Konton n=view.totalt />
                        }
                            .into_any()
                    }}
                    {view
                        .rensa
                        .clone()
                        .map(|href| {
                            view! {
                                " "
                                <a href=href>"Rensa sökningen"</a>
                            }
                        })}
                </p>
            </div>
            {match view.tomt.clone() {
                Some(tomt) => view! { <Empty tomt /> }.into_any(),
                None => view! { <KontoTable view=view.clone() base=base.clone() /> }.into_any(),
            }}
        </section>
    }
}

/// Texten när filtret inte visar några konton (krav W74).
#[component]
fn Empty(tomt: Tomt) -> impl IntoView {
    let content = match tomt {
        Tomt::Flik { text } => view! { <p class="page-text">{text}</p> }.into_any(),
        Tomt::AndraKlasser { text, andra, href } => view! {
            <p class="page-text">{text}</p>
            <p class="page-text">{andra} " " <a href=href>"Visa alla träffar"</a></p>
        }
        .into_any(),
        Tomt::Ingen { href } => view! {
            <p class="page-text">
                "Inga konton matchar sökningen. " <a href=href>"Visa alla konton"</a>
            </p>
        }
        .into_any(),
    };
    view! { <div class="app-card-body app-konto-empty">{content}</div> }
}

/// Kontona per kontogrupp, med en `<tbody>` per grupp (krav W74).
#[component]
fn KontoTable(view: KontoplanView, base: String) -> impl IntoView {
    view! {
        <div class="m-table-scroll">
            <table
                class="m-table m-table--stack app-konto-table"
                aria-labelledby="konton-heading"
            >
                <thead>
                    <tr>
                        <th scope="col" style="width: 12%">"Konto"</th>
                        <th scope="col" style="width: 58%">"Namn"</th>
                        <th scope="col" style="width: 14%">"Status"</th>
                        <th scope="col" style="width: 16%">
                            <span class="app-visually-hidden">"Åtgärd"</span>
                        </th>
                    </tr>
                </thead>
                {view
                    .grupper
                    .into_iter()
                    .map(|grupp| {
                        let base = base.clone();
                        view! {
                            <tbody>
                                <tr class="app-konto-group">
                                    <th scope="rowgroup" colspan="4">{grupp.rubrik}</th>
                                </tr>
                                {grupp
                                    .konton
                                    .into_iter()
                                    .map(|konto| view! { <KontoRow konto base=base.clone() /> })
                                    .collect_view()}
                            </tbody>
                        }
                    })
                    .collect_view()}
            </table>
        </div>
    }
}

#[component]
fn KontoRow(konto: KontoRad, base: String) -> impl IntoView {
    let label = format!("Ändra konto {} {}", konto.nummer, konto.namn);
    view! {
        <tr id=format!("konto-{}", konto.nummer)>
            <th scope="row" class="m-num">{konto.nummer}</th>
            <td class="m-table__wrap app-break">
                <span class="app-konto-name">{konto.namn.clone()}</span>
                {konto.note.map(|note| view! { <span class="m-table__note">{note}</span> })}
            </td>
            <td class="app-konto-status-cell">
                {(!konto.aktiv).then(|| view! { <span class="m-chip">"Inaktivt"</span> })}
            </td>
            <td class="app-row-action">
                <a
                    class="m-button m-button--secondary"
                    href=format!("{base}/konto/{}", konto.nummer)
                    aria-label=label
                >
                    "Ändra"
                </a>
            </td>
        </tr>
    }
}
