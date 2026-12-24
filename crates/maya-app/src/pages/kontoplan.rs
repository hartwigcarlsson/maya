use leptos::{
    html::{Form, H1},
    prelude::*,
    task::spawn_local,
};
use leptos_meta::Title;
use leptos_router::hooks::{use_location, use_navigate, use_params_map};
use lucide_leptos::{ArrowLeft, Check, CircleAlert, Plus};

use super::{
    NotFoundPage,
    common::{NoticeView, hydrated, redirect},
};
use crate::{
    auth::{
        Problem, browser,
        messages::{Notice, UNREACHABLE},
    },
    kontoplan::{
        AndringRad, BeslutStatus, BeslutatKort, Beslutssvar, ForslagKort, Handling, KontoRad,
        Konton, KontoplanPage, KontoplanView, Tal, Tomt, andringar_ord, approve_forslag,
        read_kontoplan_page, reject_forslag, tal, undo_forslag,
    },
};

/// Kontoplanen gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Kontoplanen gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Kortet visar de tio första ändringarna och resten i ett `<details>` (krav W77).
const ANDRINGAR_I_KORTET: usize = 10;
/// Beskedet efter ett beslut, och felet när kortet eller förslaget inte finns kvar.
const BESKED_ID: &str = "forslag-besked";
const FEL_ID: &str = "forslag-fel";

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

/// Beskedet efter "Godkänn", "Avvisa" eller "Ångra" (krav W79 och W80).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Besked {
    /// Står där kortet stod, med "Ångra" efter ett godkännande som går att ångra.
    Klart { text: String, angra: Option<i64> },
    /// Står i förslagets kort, eller där kortet stod när förslaget inte finns kvar på sidan.
    Fel { forslag_id: i64, text: String },
}

/// Det som förslagens knappar behöver: läget och vad ett klick gör.
#[derive(Clone, Copy)]
struct Beslut {
    ready: RwSignal<bool>,
    busy: RwSignal<Option<(i64, Handling)>>,
    besked: RwSignal<Option<Besked>>,
    run: Callback<(i64, Handling, String)>,
}

impl Beslut {
    /// Knappens text, som "Godkänner …" medan servern svarar.
    fn label(
        self,
        forslag_id: i64,
        handling: Handling,
        text: &'static str,
    ) -> impl Fn() -> &'static str {
        move || {
            if self.busy.get() == Some((forslag_id, handling)) {
                handling.busy()
            } else {
                text
            }
        }
    }

    /// Knapparna är inaktiva före hydreringen och medan servern svarar (krav W80).
    fn disabled(self) -> impl Fn() -> bool {
        move || !self.ready.get() || self.busy.get().is_some()
    }

    /// Felet i förslagets kort (krav W80).
    fn fel(self, forslag_id: i64) -> impl IntoView {
        move || match self.besked.get() {
            Some(Besked::Fel {
                forslag_id: fel,
                text,
            }) if fel == forslag_id => Some(view! { <FelView text /> }),
            _ => None,
        }
    }
}

/// `.m-notice--danger` som kan få fokus.
#[component]
fn FelView(text: String) -> impl IntoView {
    view! {
        <div class="m-notice m-notice--danger" role="alert" id=FEL_ID tabindex="-1">
            <CircleAlert size=18 attr:aria-hidden="true" />
            <span>{text}</span>
        </div>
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
    let id = StoredValue::new(view.id.clone());
    let name = view.name.clone();
    let skapad = view.skapad.clone();
    let cookie_besked = view.besked.clone();
    // Sidans data, som hämtas på nytt efter ett beslut (krav W80).
    let data = RwSignal::new(view);
    let location = use_location();
    let reload = move || async move {
        let query = location.search.get_untracked();
        if let Ok(KontoplanPage::View(fresh)) = read_kontoplan_page(id.get_value(), query).await {
            data.set(*fresh);
        }
    };

    let besked = RwSignal::new(None::<Besked>);
    let busy = RwSignal::new(None::<(i64, Handling)>);
    // Godkänner, avvisar eller ångrar och visar svaret. `back` är knappen som får fokus vid fel.
    let run = Callback::new(
        move |(forslag_id, handling, back): (i64, Handling, String)| {
            if busy.get_untracked().is_some() {
                return;
            }
            busy.set(Some((forslag_id, handling)));
            besked.set(None);
            spawn_local(async move {
                let id = id.get_value();
                let result = match handling {
                    Handling::Godkann => approve_forslag(id, forslag_id).await,
                    Handling::Avvisa => reject_forslag(id, forslag_id).await,
                    Handling::Angra => undo_forslag(id, forslag_id).await,
                };
                let focus = match result {
                    Ok(Beslutssvar::Done { text, angra }) => {
                        reload().await;
                        besked.set(Some(Besked::Klart { text, angra }));
                        BESKED_ID.to_owned()
                    }
                    Ok(Beslutssvar::Changed) => {
                        reload().await;
                        besked.set(Some(Besked::Fel {
                            forslag_id,
                            text: handling.changed(),
                        }));
                        back
                    }
                    Err(error) if Problem::of(&error) == Problem::Unreachable => {
                        besked.set(Some(Besked::Fel {
                            forslag_id,
                            text: UNREACHABLE.to_owned(),
                        }));
                        back
                    }
                    Err(_) => {
                        besked.set(Some(Besked::Fel {
                            forslag_id,
                            text: handling.failed(),
                        }));
                        back
                    }
                };
                busy.set(None);
                // Knappen kan vara borta eller inaktiv efter att sidan har uppdaterats. Då får felet
                // fokus i stället.
                request_animation_frame(move || browser::focus_first(&[&focus, FEL_ID]));
            });
        },
    );
    let beslut = Beslut {
        ready: hydrated(),
        busy,
        besked,
        run,
    };

    // Beskedet efter ett beslut, och ett fel för ett förslag som inte finns kvar på sidan.
    let overst = move || {
        let besked = besked.get()?;
        Some(match besked {
            Besked::Klart { text, angra } => view! {
                <div class="m-notice app-forslag-besked" role="status" id=BESKED_ID tabindex="-1">
                    <span>{text}</span>
                    {angra
                        .map(|forslag_id| {
                            view! {
                                " "
                                <button
                                    class="m-button m-button--ghost"
                                    id="forslag-besked-angra"
                                    type="button"
                                    disabled=beslut.disabled()
                                    on:click=move |_| {
                                        beslut
                                            .run
                                            .run((forslag_id, Handling::Angra, "forslag-besked-angra".to_owned()))
                                    }
                                >
                                    {beslut.label(forslag_id, Handling::Angra, "Ångra")}
                                </button>
                            }
                        })}
                </div>
            }
            .into_any(),
            Besked::Fel { forslag_id, text } => {
                let pa_sidan = data.with(|view| {
                    view.forslag.iter().any(|forslag| forslag.id == forslag_id)
                        || view.beslutade.iter().any(|forslag| forslag.id == forslag_id)
                });
                if pa_sidan {
                    return None;
                }
                view! { <FelView text /> }.into_any()
            }
        })
    };

    view! {
        <Title text=title />
        <a class="app-back app-break" href=format!("/foretag/{}", id.get_value())>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {name}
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
        <p class="page-text app-kontoplan-meta">{skapad}</p>
        <div class="m-rule-double" aria-hidden="true"></div>
        {cookie_besked.map(|text| view! { <NoticeView notice=Notice::neutral(text) /> })}
        {overst}
        {move || {
            let forslag = data.with(|view| view.forslag.clone());
            (!forslag.is_empty()).then(|| view! { <ForslagSektion forslag beslut /> })
        }}
        {move || view! { <KontoKort view=data.get() base=base.clone() /> }}
        {move || {
            let (beslutade, vantar) = data.with(|view| (view.beslutade.clone(), !view.forslag.is_empty()));
            // Utan förslag som väntar står texten om JavaScript här, när ett förslag kan ångras.
            let js_text = !vantar
                && beslutade.iter().any(|forslag| forslag.status == BeslutStatus::Godkant);
            (!beslutade.is_empty()).then(|| view! { <Beslutade beslutade beslut js_text /> })
        }}
    }
}

/// Förslagen som väntar (krav W77).
#[component]
fn ForslagSektion(forslag: Vec<ForslagKort>, beslut: Beslut) -> impl IntoView {
    let antal = forslag.len();
    view! {
        <section class="app-forslag" id="forslag" aria-labelledby="forslag-heading">
            <h2 class="m-heading-section" id="forslag-heading">
                <Tal n=antal />
                " förslag väntar på ditt godkännande"
            </h2>
            <p class="page-text">
                "Förslagen kommer från AI-klienter. Inget i kontoplanen ändras förrän du har godkänt."
            </p>
            {forslag
                .into_iter()
                .map(|forslag| view! { <ForslagCard forslag beslut /> })
                .collect_view()}
            // Utan JavaScript går förslagen inte att besluta om (krav W80).
            <Show when=move || !beslut.ready.get()>
                <p class="m-field__hint">
                    "Att godkänna, avvisa och ångra förslag kräver JavaScript."
                </p>
            </Show>
        </section>
    }
}

/// Ett förslag som väntar, med motiveringen, ändringarna och knapparna (krav W77 och G10).
#[component]
fn ForslagCard(forslag: ForslagKort, beslut: Beslut) -> impl IntoView {
    let id = forslag.id;
    let rubrik_id = format!("forslag-{id}-rubrik");
    let hinder_id = format!("forslag-{id}-hinder");
    let godkann_id = format!("forslag-{id}-godkann");
    let avvisa_id = format!("forslag-{id}-avvisa");
    let blockerat = forslag.hinder.is_some();
    let mut forsta = forslag.andringar;
    let resten = forsta.split_off(forsta.len().min(ANDRINGAR_I_KORTET));
    let disabled = beslut.disabled();
    view! {
        <article class="m-card app-forslag-card" id=format!("forslag-{id}") aria-labelledby=rubrik_id.clone()>
            <h3 class="m-heading-card app-break" id=rubrik_id.clone()>
                {format!("Förslag från {}", forslag.program)}
            </h3>
            <p class="app-forslag__meta">
                {forslag.tid} " · " <Tal n=forslag.antal /> " " {andringar_ord(forslag.antal)} " · "
                {forslag.genom}
            </p>
            <div class="app-forslag__motivering">
                <p class="app-forslag__label">"Programmets motivering"</p>
                <blockquote class="app-forslag__quote">{forslag.motivering}</blockquote>
            </div>
            <AndringTable rader=forsta labelledby=rubrik_id.clone() />
            {(!resten.is_empty())
                .then(|| {
                    view! {
                        <details class="app-forslag__more">
                            <summary>
                                "Visa alla " <Tal n=forslag.antal /> " ändringar"
                            </summary>
                            <AndringTable rader=resten labelledby=rubrik_id.clone() />
                        </details>
                    }
                })}
            {forslag
                .hinder
                .map(|text| {
                    view! {
                        <div class="m-notice" role="status" id=hinder_id.clone()>
                            <span>{text}</span>
                        </div>
                    }
                })}
            {beslut.fel(id)}
            <div class="app-forslag__buttons">
                <button
                    class="m-button m-button--md m-button--secondary"
                    id=avvisa_id.clone()
                    type="button"
                    disabled=beslut.disabled()
                    on:click=move |_| beslut.run.run((id, Handling::Avvisa, avvisa_id.clone()))
                >
                    {beslut.label(id, Handling::Avvisa, "Avvisa")}
                </button>
                <button
                    class="m-button m-button--md m-button--primary"
                    id=godkann_id.clone()
                    type="button"
                    disabled=move || blockerat || disabled()
                    aria-describedby=blockerat.then_some(hinder_id)
                    on:click=move |_| beslut.run.run((id, Handling::Godkann, godkann_id.clone()))
                >
                    {beslut.label(id, Handling::Godkann, "Godkänn")}
                </button>
            </div>
        </article>
    }
}

/// Ändringarna i ett förslag: Ändring, Konto och Namn (krav W77).
#[component]
fn AndringTable(rader: Vec<AndringRad>, labelledby: String) -> impl IntoView {
    view! {
        <div class="m-table-scroll">
            <table class="m-table m-table--stack app-andring-table" aria-labelledby=labelledby>
                <thead>
                    <tr>
                        <th scope="col" style="width: 22%">"Ändring"</th>
                        <th scope="col" style="width: 16%">"Konto"</th>
                        <th scope="col" style="width: 62%">"Namn"</th>
                    </tr>
                </thead>
                <tbody>
                    {rader
                        .into_iter()
                        .map(|rad| {
                            view! {
                                <tr>
                                    <th scope="row">{rad.typ}</th>
                                    <td class="m-num" data-label="Konto">{rad.nummer}</td>
                                    <td class="m-table__wrap app-break" data-label="Namn">
                                        {rad.namn}
                                        {rad.note.map(|note| view! { <span class="m-table__note">{note}</span> })}
                                        {rad
                                            .hinder
                                            .map(|text| {
                                                view! { <span class="m-table__note app-forslag__hinder">{text}</span> }
                                            })}
                                    </td>
                                </tr>
                            }
                        })
                        .collect_view()}
                </tbody>
            </table>
        </div>
    }
}

/// "Beslutade förslag", sist på sidan (krav W78 och W79).
#[component]
fn Beslutade(beslutade: Vec<BeslutatKort>, beslut: Beslut, js_text: bool) -> impl IntoView {
    view! {
        <section class="m-card m-card--flush app-beslutade" id="beslutade" aria-labelledby="beslutade-heading">
            <div class="app-card-head">
                <h2 class="m-heading-card" id="beslutade-heading">
                    "Beslutade förslag"
                </h2>
            </div>
            <ul class="app-beslutade__list">
                {beslutade
                    .into_iter()
                    .map(|forslag| view! { <BeslutatItem forslag beslut /> })
                    .collect_view()}
            </ul>
            <Show when=move || js_text && !beslut.ready.get()>
                <p class="m-field__hint app-card-foot">
                    "Att godkänna, avvisa och ångra förslag kräver JavaScript."
                </p>
            </Show>
        </section>
    }
}

#[component]
fn BeslutatItem(forslag: BeslutatKort, beslut: Beslut) -> impl IntoView {
    let id = forslag.id;
    let rubrik_id = format!("beslutat-{id}-rubrik");
    let angra_id = format!("beslutat-{id}-angra");
    let hint_id = format!("beslutat-{id}-angra-hint");
    let chip = match forslag.status {
        BeslutStatus::Godkant => view! {
            <span class="m-chip m-chip--success">
                <Check size=12 attr:aria-hidden="true" />
                "Godkänt"
            </span>
        }
        .into_any(),
        BeslutStatus::Avvisat => view! { <span class="m-chip">"Avvisat"</span> }.into_any(),
        BeslutStatus::Angrat => view! { <span class="m-chip">"Ångrat"</span> }.into_any(),
    };
    let angra = (forslag.status == BeslutStatus::Godkant).then(|| {
        let angrabart = forslag.angrabart;
        let disabled = beslut.disabled();
        view! {
            <div class="app-beslutat__angra">
                <button
                    class="m-button m-button--ghost"
                    id=angra_id.clone()
                    type="button"
                    disabled=move || !angrabart || disabled()
                    aria-describedby=(!angrabart).then(|| hint_id.clone())
                    on:click=move |_| beslut.run.run((id, Handling::Angra, angra_id.clone()))
                >
                    {beslut.label(id, Handling::Angra, "Ångra")}
                </button>
                {(!angrabart)
                    .then(|| {
                        view! {
                            <p class="m-field__hint" id=hint_id.clone()>
                                "Går inte att ångra, eftersom kontona har ändrats efter godkännandet."
                            </p>
                        }
                    })}
            </div>
        }
    });
    view! {
        <li class="app-beslutat" id=format!("beslutat-{id}")>
            <div class="app-beslutat__head">
                <h3 class="app-beslutat__program app-break" id=rubrik_id.clone()>
                    {forslag.program}
                </h3>
                {chip}
            </div>
            <p class="app-forslag__meta">{forslag.tid} " · " {forslag.av}</p>
            <details class="app-forslag__more">
                <summary>"Visa ändringarna"</summary>
                <AndringTable rader=forslag.andringar labelledby=rubrik_id />
            </details>
            {beslut.fel(id)}
            {angra}
        </li>
    }
}

/// Kortet "Konton" med filtret och tabellen (krav W73 och W74).
#[component]
fn KontoKort(view: KontoplanView, base: String) -> impl IntoView {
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
                {konto
                    .i_forslag
                    .then(|| view! { <span class="m-table__note">"I ett förslag som väntar"</span> })}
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
