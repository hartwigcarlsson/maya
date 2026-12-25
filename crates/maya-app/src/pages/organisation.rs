use leptos::{
    html::{H1, H2},
    prelude::*,
    task::spawn_local,
};
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;
use lucide_leptos::{ArrowLeft, Lock, Plus};

use super::{
    NotFoundPage,
    common::{NoticeView, hydrated, notice_view, title_text},
};
use crate::{
    auth::{
        Problem, browser,
        messages::{Notice, UNREACHABLE},
    },
    kontoplan::{Konton, tal},
    leverantor::{AntalLeverantorer, LeverantorerKort, inaktiva_ord},
    organisation::{KontoplanKort, OrganisationView, organisation},
    rakenskapsar::{
        ArView, Change, CloseButton, NastaAr, RakenskapsarView, add_next_rakenskapsar,
        close_rakenskapsar, rakenskapsar, remove_rakenskapsar,
    },
};

/// Företaget gick inte att hämta vid sidbyte (krav W40).
const NOT_LOADED: &str = "Företaget gick inte att hämta. Ladda om sidan för att försöka igen.";

/// `/foretag/<id>` (krav W35, W36 och W56–W58). Ett företag som inte finns eller inte är
/// användarens ger sidan för en okänd sökväg (krav S17).
#[component]
pub fn OrganisationPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();
    let loaded = Resource::new(id, |id| async move {
        let Some(view) = organisation(id.clone()).await? else {
            return Ok(None);
        };
        // Samma kontroll av kopplingen som för företaget, så att båda ger samma svar (krav Y11).
        Ok::<_, ServerFnError>(rakenskapsar(id).await?.map(|years| (view, years)))
    });

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar företaget …"</p> }>
            {move || Suspend::new(async move {
                match loaded.await {
                    Ok(Some((view, years))) => view! { <Details view years /> }.into_any(),
                    Ok(None) => view! { <NotFoundPage /> }.into_any(),
                    Err(_) => view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any(),
                }
            })}
        </Suspense>
    }
}

#[component]
fn Details(view: OrganisationView, years: RakenskapsarView) -> impl IntoView {
    let title = format!("{} – Maya", view.name);
    let notice = view
        .just_registered
        .then(|| format!("{} är registrerat i Maya.", view.name));
    // Efter registreringen får rubriken fokus, så att en skärmläsare läser namnet och beskedet
    // (krav W35). Efter ett sidbyte skapas rubriken inuti Suspense innan den sätts in i sidan,
    // och fokus på ett element utanför sidan gör ingenting. Därför väntar effekten en frame.
    // Effekter körs bara i webbläsaren.
    let heading = NodeRef::<H1>::new();
    if view.just_registered {
        Effect::new(move |_| {
            if let Some(heading) = heading.get() {
                request_animation_frame(move || {
                    let _ = heading.focus();
                });
            }
        });
    }
    let years = RwSignal::new(years);
    view! {
        <Title text=title_text(title) />
        <a class="app-back" href="/foretag">
            <ArrowLeft size=16 attr:aria-hidden="true" />
            "Alla företag"
        </a>
        <h1 class="m-heading-page app-break" id="page-heading" tabindex="-1" node_ref=heading>
            {view.name.clone()}
        </h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        {notice
            .map(|text| {
                view! {
                    <div class="m-notice app-break" role="status">
                        <span>{text}</span>
                    </div>
                }
            })}
        <section class="m-card app-org-details" aria-labelledby="details-heading">
            <h2 class="m-heading-card" id="details-heading">
                "Företagsuppgifter"
            </h2>
            <dl class="app-values">
                <div>
                    <dt>"Organisationsnummer"</dt>
                    <dd class="m-num">{view.organisationsnummer}</dd>
                </div>
                <div>
                    <dt>"Namn"</dt>
                    <dd>{view.name}</dd>
                </div>
                // Följer med kortet utan omladdning (krav W56 och W65).
                <div>
                    <dt>"Företagsform"</dt>
                    <dd>{move || years.with(|years| years.foretagsform.clone())}</dd>
                </div>
                <div>
                    <dt>"Räkenskapsår"</dt>
                    <dd>{move || years.with(|years| years.rakenskapsar.clone())}</dd>
                </div>
                <div>
                    <dt>"Registrerat i Maya"</dt>
                    <dd class="m-num">{view.registered_at}</dd>
                </div>
                <div>
                    <dt>"Registrerat av"</dt>
                    <dd>{view.registered_by}</dd>
                </div>
            </dl>
        </section>
        <Years id=view.id.clone() years />
        <KontoplanCard id=view.id.clone() kontoplan=view.kontoplan />
        <LeverantorerCard id=view.id leverantorer=view.leverantorer />
        <p class="page-text">"Bokföring kommer i en senare version av Maya."</p>
    }
}

/// Kortet "Kontoplan" under "Räkenskapsår" (krav W70).
#[component]
fn KontoplanCard(id: String, kontoplan: Option<KontoplanKort>) -> impl IntoView {
    let body = match kontoplan {
        None => view! {
            <p class="page-text">"Företaget har ingen kontoplan i Maya än."</p>
            <a
                class="m-button m-button--md m-button--primary"
                href=format!("/foretag/{id}/kontoplan/ny")
            >
                <Plus size=18 attr:aria-hidden="true" />
                "Skapa kontoplan"
            </a>
        }
        .into_any(),
        Some(kontoplan) => view! {
            <p class="page-text">
                "BAS 2026, urval för aktiebolag · "
                <Konton n=kontoplan.konton />
                {(kontoplan.inaktiva > 0)
                    .then(|| {
                        view! {
                            ", varav "
                            <span class="m-num">{tal(kontoplan.inaktiva)}</span>
                            " inaktiva"
                        }
                    })}
            </p>
            <a
                class="m-button m-button--md m-button--secondary"
                href=format!("/foretag/{id}/kontoplan")
            >
                "Visa kontoplan"
            </a>
            // Förslag som väntar (krav W70).
            {(kontoplan.forslag > 0)
                .then(|| {
                    view! {
                        <p class="page-text">
                            <a href=format!("/foretag/{id}/kontoplan#forslag")>
                                <span class="m-num">{tal(kontoplan.forslag)}</span>
                                " förslag väntar på ditt godkännande."
                            </a>
                        </p>
                    }
                })}
        }
        .into_any(),
    };
    view! {
        <section class="m-card app-kontoplan-card" aria-labelledby="kontoplan-heading">
            <h2 class="m-heading-card" id="kontoplan-heading">
                "Kontoplan"
            </h2>
            {body}
        </section>
    }
}

/// Kortet "Leverantörer" under "Kontoplan" (krav W86).
#[component]
fn LeverantorerCard(id: String, leverantorer: LeverantorerKort) -> impl IntoView {
    let LeverantorerKort {
        antal,
        inaktiva,
        forslag,
    } = leverantorer;
    let lista = format!("/foretag/{id}/leverantorer");
    let body = if antal == 0 {
        view! {
            <p class="page-text">"Företaget har inga leverantörer i Maya än."</p>
            <a
                class="m-button m-button--md m-button--primary"
                href=format!("/foretag/{id}/leverantorer/ny")
            >
                <Plus size=18 attr:aria-hidden="true" />
                "Registrera leverantör"
            </a>
        }
        .into_any()
    } else {
        view! {
            <p class="page-text">
                <AntalLeverantorer n=antal />
                {(inaktiva > 0)
                    .then(|| {
                        view! {
                            ", varav "
                            <span class="m-num">{tal(inaktiva)}</span>
                            " "
                            {inaktiva_ord(inaktiva)}
                        }
                    })}
            </p>
            <a
                class="m-button m-button--md m-button--secondary"
                href=format!("/foretag/{id}/leverantorer")
            >
                "Visa leverantörer"
            </a>
        }
        .into_any()
    };
    view! {
        <section class="m-card app-leverantorer-card" aria-labelledby="leverantorer-heading">
            <h2 class="m-heading-card" id="leverantorer-heading">
                "Leverantörer"
            </h2>
            {body}
            // Förslag som väntar, även utan leverantörer.
            {(forslag > 0)
                .then(|| {
                    view! {
                        <p class="page-text">
                            <a href=format!("{lista}#forslag")>
                                <span class="m-num">{tal(forslag)}</span>
                                " förslag väntar på ditt godkännande."
                            </a>
                        </p>
                    }
                })}
        </section>
    }
    .into_any()
}

/// Det som dialogen frågar om.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Close,
    Remove,
}

/// Vad som pågår medan servern svarar (krav W65).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    Next,
    Close,
    Remove,
}

/// Texterna för en ändring: beskedet, avvisningen och felet (krav W62–W65).
struct Texts {
    done: &'static str,
    verb: &'static str,
}

impl Texts {
    const NEXT: Self = Self {
        done: "tillagt",
        verb: "lägga till",
    };
    const CLOSE: Self = Self {
        done: "stängt",
        verb: "stänga",
    };
    const REMOVE: Self = Self {
        done: "borttaget",
        verb: "ta bort",
    };

    fn done(&self, period: &str) -> String {
        format!("Räkenskapsåret {period} är {}.", self.done)
    }

    fn changed(&self) -> String {
        format!(
            "Räkenskapsåret gick inte att {}, eftersom något har ändrats sedan sidan öppnades. Sidan är uppdaterad.",
            self.verb
        )
    }

    fn failed(&self) -> String {
        format!("Räkenskapsåret gick inte att {}. Försök igen.", self.verb)
    }
}

/// Perioden med datumen hela, så att den bara bryts vid tankstrecket (krav W63).
fn period_view(period: &str) -> impl IntoView + use<> {
    let (start, slut) = period.split_once(" – ").unwrap_or((period, ""));
    view! {
        <span class="app-nowrap">{start.to_owned()}</span>
        " – "
        <span class="app-nowrap">{slut.to_owned()}</span>
    }
}

/// Kortet "Räkenskapsår" (krav W57, W58 och W62–W65, W69).
#[component]
fn Years(id: String, years: RwSignal<RakenskapsarView>) -> impl IntoView {
    let ready = hydrated();
    let notice = RwSignal::new(
        years
            .get_untracked()
            .just_added
            .map(|period| Notice::neutral(Texts::NEXT.done(&period))),
    );
    let busy = RwSignal::new(None::<Busy>);
    let confirm = RwSignal::new(None::<(Action, ArView)>);
    let card_heading = NodeRef::<H2>::new();
    let id = StoredValue::new(id);

    // Efter det första året får kortets rubrik fokus (krav W69). Effekter körs bara i
    // webbläsaren, och rubriken finns först en frame efter att Suspense har satt in sidan.
    if years.get_untracked().just_added.is_some() {
        Effect::new(move |_| {
            if card_heading.get().is_some() {
                request_animation_frame(|| browser::focus("rakenskapsar-heading"));
            }
        });
    }
    // Dialogen öppnas med fokus på "Avbryt" (krav W63 och W64).
    Effect::new(move |_| {
        if confirm.with(Option::is_some) {
            request_animation_frame(|| browser::focus("year-dialog-cancel"));
        }
    });

    let reload = move || async move {
        if let Ok(Some(fresh)) = rakenskapsar(id.get_value()).await {
            years.set(fresh);
        }
    };
    // Kör en ändring och visar svaret. `back` är knappen som får fokus vid fel.
    let run = move |kind: Busy, start: String, back: String| {
        if busy.get_untracked().is_some() {
            return;
        }
        notice.set(None);
        busy.set(Some(kind));
        let texts = match kind {
            Busy::Next => Texts::NEXT,
            Busy::Close => Texts::CLOSE,
            Busy::Remove => Texts::REMOVE,
        };
        spawn_local(async move {
            let id = id.get_value();
            let result = match kind {
                Busy::Next => add_next_rakenskapsar(id, start).await,
                Busy::Close => close_rakenskapsar(id, start).await,
                Busy::Remove => remove_rakenskapsar(id, start).await,
            };
            let focus_heading = match result {
                Ok(Change::Done { period }) => {
                    reload().await;
                    notice.set(Some(Notice::neutral(texts.done(&period))));
                    true
                }
                Ok(Change::AlreadyExists) => {
                    reload().await;
                    notice.set(Some(Notice::neutral(
                        "Räkenskapsåret fanns redan. Sidan är uppdaterad.",
                    )));
                    true
                }
                Ok(Change::Changed) => {
                    reload().await;
                    notice.set(Some(Notice::danger(texts.changed())));
                    false
                }
                Err(error) if Problem::of(&error) == Problem::Unreachable => {
                    notice.set(Some(Notice::danger(UNREACHABLE)));
                    false
                }
                Err(_) => {
                    notice.set(Some(Notice::danger(texts.failed())));
                    false
                }
            };
            confirm.set(None);
            busy.set(None);
            // Knappen på raden kan vara borta efter att sidan har uppdaterats. Då får rubriken
            // fokus i stället.
            request_animation_frame(move || {
                if focus_heading || !browser::exists(&back) {
                    browser::focus("rakenskapsar-heading");
                } else {
                    browser::focus(&back);
                }
            });
        });
    };
    let close_dialog = move || {
        if let Some((action, year)) = confirm.get_untracked() {
            if busy.get_untracked().is_some() {
                return;
            }
            confirm.set(None);
            let back = button_id(action, &year.start);
            request_animation_frame(move || browser::focus(&back));
        }
    };

    let empty = move || years.with(|years| years.ar.is_empty());
    let has_inactive = move || {
        years.with(|years| {
            years
                .ar
                .iter()
                .any(|year| year.close == CloseButton::Inactive)
        })
    };
    let new_path = move || format!("/foretag/{}/rakenskapsar/nytt", id.get_value());

    view! {
        {notice_view(notice)}
        <section class="m-card m-card--flush app-years" aria-labelledby="rakenskapsar-heading">
            <div class="app-card-head">
                <h2
                    class="m-heading-card"
                    id="rakenskapsar-heading"
                    tabindex="-1"
                    node_ref=card_heading
                >
                    "Räkenskapsår"
                </h2>
            </div>
            <Show
                when=move || !empty()
                fallback=move || {
                    view! {
                        <div class="app-card-body app-years-empty">
                            <p class="page-text">
                                "Företaget har inget räkenskapsår i Maya än. Lägg till det år som bokföringen ska börja med."
                            </p>
                            <a class="m-button m-button--md m-button--primary" href=new_path>
                                <Plus size=18 attr:aria-hidden="true" />
                                "Lägg till räkenskapsår"
                            </a>
                        </div>
                    }
                }
            >
                <div class="m-table-scroll">
                    <table
                        class="m-table m-table--stack m-table--actions-below"
                        aria-labelledby="rakenskapsar-heading"
                    >
                        <thead>
                            <tr>
                                <th scope="col" style="width: 48%">"Räkenskapsår"</th>
                                <th scope="col" style="width: 22%">"Status"</th>
                                <th scope="col" style="width: 30%">
                                    <span class="app-visually-hidden">"Åtgärd"</span>
                                </th>
                            </tr>
                        </thead>
                        <tbody>
                            <For
                                each=move || years.get().ar
                                key=|year| year.clone()
                                let:year
                            >
                                <ArRow year ready busy confirm />
                            </For>
                        </tbody>
                    </table>
                </div>
                <Show when=has_inactive>
                    <p class="m-field__hint app-years-order" id="close-order">
                        "Räkenskapsår stängs i tur och ordning, det äldsta först."
                    </p>
                </Show>
                <div class="app-card-foot">
                    {move || {
                        years
                            .with(|years| years.next.clone())
                            .map(|next| match next {
                                NastaAr::Possible { period } => {
                                    let label = format!("Lägg till räkenskapsåret {period}");
                                    let hint = format!("Nästa år blir {period}.");
                                    view! {
                                        <p class="app-year-next">
                                            <button
                                                class="m-button m-button--secondary"
                                                id="next-year"
                                                type="button"
                                                aria-label=label
                                                disabled=move || !ready.get() || busy.get().is_some()
                                                on:click=move |_| {
                                                    let start = years
                                                        .with_untracked(|years| {
                                                            years.ar.first().map(|year| year.start.clone())
                                                        })
                                                        .unwrap_or_default();
                                                    run(Busy::Next, start, "next-year".to_owned());
                                                }
                                            >
                                                <Plus size=16 attr:aria-hidden="true" />
                                                {move || {
                                                    if busy.get() == Some(Busy::Next) {
                                                        "Lägger till …"
                                                    } else {
                                                        "Lägg till nästa år"
                                                    }
                                                }}
                                            </button>
                                            <span class="m-field__hint" id="next-year-hint">
                                                {hint}
                                            </span>
                                        </p>
                                    }
                                        .into_any()
                                }
                                NastaAr::NotYet { start } => {
                                    view! {
                                        <p class="m-field__hint" id="next-year-hint">
                                            {format!(
                                                "Nästa räkenskapsår går att lägga till från {start}, när det senaste året har börjat.",
                                            )}
                                        </p>
                                    }
                                        .into_any()
                                }
                            })
                    }}
                    // Utan JavaScript går inget i kortet att göra (krav W65).
                    <Show when=move || !ready.get()>
                        <p class="m-field__hint" id="years-no-javascript">
                            "Att lägga till nästa år, stänga och ta bort kräver JavaScript."
                        </p>
                    </Show>
                </div>
            </Show>
        </section>
        {move || {
            confirm
                .get()
                .map(|(action, year)| {
                    let only = years.with_untracked(|years| years.ar.len() == 1);
                    let (heading, text, button, working) = match action {
                        Action::Close => (
                            "Stäng räkenskapsåret ",
                            "Stängningen går inte att ångra. Året går inte att öppna igen och inte att ta bort, och när bokföringen finns i Maya går det inte att bokföra något mer i det. Stäng året först när bokslutet är klart.",
                            "Stäng räkenskapsår",
                            "Stänger …",
                        ),
                        Action::Remove => (
                            "Ta bort räkenskapsåret ",
                            "Året försvinner ur listan. Att det fanns och togs bort sparas i företagets historik.",
                            "Ta bort räkenskapsår",
                            "Tar bort …",
                        ),
                    };
                    let kind = match action {
                        Action::Close => Busy::Close,
                        Action::Remove => Busy::Remove,
                    };
                    let start = year.start.clone();
                    let back = button_id(action, &year.start);
                    view! {
                        <div class="m-overlay">
                            <div
                                class="m-card m-card--form app-dialog"
                                role="dialog"
                                aria-modal="true"
                                aria-labelledby="year-dialog-heading"
                                on:keydown=move |event| {
                                    if event.key() == "Escape" {
                                        close_dialog();
                                    }
                                }
                            >
                                <h2 class="m-heading-section" id="year-dialog-heading">
                                    {heading}
                                    {period_view(&year.period)}
                                    "?"
                                </h2>
                                <p class="app-dialog__text">{text}</p>
                                {(action == Action::Remove && only)
                                    .then(|| {
                                        view! {
                                            <p class="app-dialog__text">
                                                "Företagsformen är förvald när du lägger till ett år igen."
                                            </p>
                                        }
                                    })}
                                <div class="app-dialog__buttons">
                                    <button
                                        class="m-button m-button--md m-button--secondary"
                                        id="year-dialog-cancel"
                                        type="button"
                                        on:click=move |_| close_dialog()
                                    >
                                        "Avbryt"
                                    </button>
                                    <button
                                        class="m-button m-button--md m-button--primary"
                                        id="year-dialog-confirm"
                                        type="button"
                                        disabled=move || busy.get().is_some()
                                        on:click=move |_| run(kind, start.clone(), back.clone())
                                    >
                                        {move || if busy.get().is_some() { working } else { button }}
                                    </button>
                                </div>
                            </div>
                        </div>
                    }
                })
        }}
    }
}

/// Id för knappen på raden, som får fokus när dialogen stängs.
fn button_id(action: Action, start: &str) -> String {
    match action {
        Action::Close => format!("close-{start}"),
        Action::Remove => format!("remove-{start}"),
    }
}

#[component]
fn ArRow(
    year: ArView,
    ready: RwSignal<bool>,
    busy: RwSignal<Option<Busy>>,
    confirm: RwSignal<Option<(Action, ArView)>>,
) -> impl IntoView {
    let close = (year.close != CloseButton::None).then(|| {
        let inactive = year.close == CloseButton::Inactive;
        let opened = year.clone();
        view! {
            <button
                class="m-button m-button--secondary"
                id=button_id(Action::Close, &year.start)
                type="button"
                aria-label=format!("Stäng räkenskapsåret {}", year.period)
                aria-describedby=inactive.then_some("close-order")
                disabled=move || inactive || !ready.get() || busy.get().is_some()
                on:click=move |_| confirm.set(Some((Action::Close, opened.clone())))
            >
                "Stäng året"
            </button>
        }
    });
    let remove = year.can_remove.then(|| {
        let opened = year.clone();
        view! {
            <button
                class="m-button m-button--secondary"
                id=button_id(Action::Remove, &year.start)
                type="button"
                aria-label=format!("Ta bort räkenskapsåret {}", year.period)
                disabled=move || !ready.get() || busy.get().is_some()
                on:click=move |_| confirm.set(Some((Action::Remove, opened.clone())))
            >
                "Ta bort"
            </button>
        }
    });
    let status = match &year.stangt {
        None => view! { <span class="m-chip m-chip--success">"Öppet"</span> }.into_any(),
        Some(stangt) => view! {
            <span class="m-chip">
                <Lock size=12 attr:aria-hidden="true" />
                "Stängt"
            </span>
            <span class="m-table__note app-break">{stangt.clone()}</span>
        }
        .into_any(),
    };
    view! {
        <tr>
            <th scope="row">
                <span class="m-num">{year.period.clone()}</span>
                {year
                    .comments
                    .iter()
                    .map(|comment| view! { <span class="m-table__note">{comment.clone()}</span> })
                    .collect_view()}
            </th>
            <td data-label="Status">{status}</td>
            // En tom cell tar ingen plats när raderna står under varandra.
            <td class="app-row-action">
                {(close.is_some() || remove.is_some())
                    .then(|| view! { <span class="app-year-actions">{close}{remove}</span> })}
            </td>
        </tr>
    }
}
