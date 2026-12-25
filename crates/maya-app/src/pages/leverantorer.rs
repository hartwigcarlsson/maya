use leptos::{html::Form, prelude::*};
use leptos_meta::Title;
use leptos_router::hooks::{use_location, use_navigate, use_params_map};
use lucide_leptos::{ArrowLeft, Plus};

use super::{
    NotFoundPage,
    common::{NoticeView, StatusChip, input_in, title_text},
};
use crate::{
    auth::messages::Notice,
    kontoplan::{Tal, posted, tal},
    leverantor::{
        AntalLeverantorer, Beslut, BeslutatForslag, FORSLAG_FIELD, ForslagBesked, ForslagInnehall,
        HANDLING_FIELD, LeverantorForslag, LeverantorRad, LeverantorerView, PostedHandling, Tomt,
        filter_query, read_leverantorer_page,
    },
};

/// Listan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Leverantörerna gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Ett beslut om ett förslag gick inte att spara.
const FAILED: &str = "Beslutet gick inte att spara. Försök igen.";
/// Beskedet efter ett beslut, som får fokus (krav W104).
const BESKED_ID: &str = "forslag-besked";

/// `/foretag/<id>/leverantorer` (krav W87, W88 och W102–W104). Filtret står i queryn och hämtas från servern
/// (krav S37). Ett företag som inte finns eller inte är användarens ger sidan för en okänd sökväg
/// (krav S35).
#[component]
pub fn LeverantorerSida() -> impl IntoView {
    let params = use_params_map();
    let location = use_location();
    let key = move || {
        (
            params.read().get("id").unwrap_or_default(),
            location.search.get(),
        )
    };
    let loaded = Resource::new(key, |(id, query)| read_leverantorer_page(id, query));
    let posted = SharedValue::new(posted::<PostedHandling>).into_inner();

    view! {
        <Transition fallback=|| view! { <p class="page-text">"Hämtar leverantörerna …"</p> }>
            {move || Suspend::new(async move {
                match loaded.await {
                    Ok(Some(view)) => view! { <Leverantorer view posted /> }.into_any(),
                    Ok(None) => view! { <NotFoundPage /> }.into_any(),
                    Err(_) => view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any(),
                }
            })}
        </Transition>
    }
}

#[component]
fn Leverantorer(view: LeverantorerView, posted: Option<PostedHandling>) -> impl IntoView {
    let base = format!("/foretag/{}/leverantorer", view.id);
    let title = title_text(format!("Leverantörer – {} – Maya", view.name));
    let besked = view.forslag_besked.clone();
    let forslag = view.forslag.clone();
    let beslutade = view.beslutade.clone();
    view! {
        <Title text=title />
        <a class="app-back app-break" href=format!("/foretag/{}", view.id)>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {view.name.clone()}
        </a>
        <div class="app-page-head">
            <h1 class="m-heading-page">"Leverantörer"</h1>
            <a class="m-button m-button--md m-button--primary" href=format!("{base}/ny")>
                <Plus size=18 attr:aria-hidden="true" />
                "Registrera leverantör"
            </a>
        </div>
        <div class="m-rule-double" aria-hidden="true"></div>
        {posted
            .filter(|posted| posted.failed)
            .map(|_| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
        {besked.map(|besked| view! { <BeslutBesked besked base=base.clone() /> })}
        {view
            .besked
            .clone()
            .map(|text| {
                view! {
                    <div class="m-notice app-break" role="status">
                        <span>{text}</span>
                    </div>
                }
            })}
        {(!forslag.is_empty()).then(|| view! { <Forslagen forslag base=base.clone() /> })}
        {if view.totalt == 0 {
            view! {
                <div class="m-card">
                    <p class="page-text">
                        "Företaget har inga leverantörer i Maya än. Registrera den första för att ha den på plats när leverantörsfakturor kommer i en senare version av Maya."
                    </p>
                </div>
            }
                .into_any()
        } else {
            view! { <Lista view base=base.clone() /> }.into_any()
        }}
        {(!beslutade.is_empty()).then(|| view! { <Beslutade beslutade base /> })}
    }
    .into_any()
}

/// Beskedet efter "Godkänn", "Avvisa" och "Ångra" (krav S38 och W104). `autofocus` ger det fokus
/// också utan JavaScript, eftersom varje beslut laddar om sidan.
#[component]
fn BeslutBesked(besked: ForslagBesked, base: String) -> impl IntoView {
    view! {
        <div
            class="m-notice app-forslag-besked app-break"
            role="status"
            id=BESKED_ID
            tabindex="-1"
            autofocus=true
        >
            <span>{besked.text}</span>
            " "
            {besked
                .angra
                .map(|id| {
                    view! {
                        <form method="post" action=base>
                            <input type="hidden" name=FORSLAG_FIELD value=id />
                            <button
                                class="m-button m-button--ghost"
                                id="forslag-besked-angra"
                                type="submit"
                                name=HANDLING_FIELD
                                value=Beslut::Angra.as_str()
                            >
                                "Ångra"
                            </button>
                        </form>
                    }
                })}
        </div>
    }
    .into_any()
}

/// Förslagen som väntar (krav W102).
#[component]
fn Forslagen(forslag: Vec<LeverantorForslag>, base: String) -> impl IntoView {
    let antal = forslag.len();
    view! {
        <section class="app-forslag" id="forslag" aria-labelledby="forslag-heading">
            <h2 class="m-heading-section" id="forslag-heading">
                <Tal n=antal />
                " förslag väntar på ditt godkännande"
            </h2>
            <p class="page-text">
                "Förslagen kommer från AI-klienter. Inget i leverantörsregistret ändras förrän du har godkänt."
            </p>
            {forslag
                .into_iter()
                .map(|forslag| view! { <ForslagKort forslag base=base.clone() /> })
                .collect_view()}
        </section>
    }
    .into_any()
}

/// Ett förslag som väntar (krav W102 och W103). Knapparna är ett vanligt POST med förslagets id
/// (krav S38).
#[component]
fn ForslagKort(forslag: LeverantorForslag, base: String) -> impl IntoView {
    let id = forslag.id;
    let rubrik_id = format!("forslag-{id}-rubrik");
    let hinder_id = format!("forslag-{id}-hinder");
    let blockerat = forslag.hinder.is_some();
    view! {
        <article
            class="m-card app-forslag-card"
            id=format!("forslag-{id}")
            aria-labelledby=rubrik_id.clone()
        >
            <h3 class="m-heading-card app-break" id=rubrik_id.clone()>
                {format!("Förslag från {}", forslag.program)}
            </h3>
            <p class="app-forslag__meta">{forslag.tid} " · " {forslag.genom}</p>
            <div class="app-forslag__motivering">
                <p class="app-forslag__label">"Programmets motivering"</p>
                <blockquote class="app-forslag__quote">{forslag.motivering}</blockquote>
            </div>
            <Innehall
                innehall=forslag.innehall
                fore="I dag"
                labelledby=rubrik_id.clone()
                base=base.clone()
            />
            {forslag
                .andrar_betalning
                .then(|| {
                    view! {
                        <div class="m-notice" role="note">
                            <span>
                                "Förslaget ändrar vart pengar kan betalas. Jämför numret med fakturan, och kontakta leverantören på ett sätt du redan känner till om det är nytt."
                            </span>
                        </div>
                    }
                })}
            {forslag
                .hinder
                .map(|text| {
                    view! {
                        <div class="m-notice app-break" role="status" id=hinder_id.clone()>
                            <span>{text}</span>
                        </div>
                    }
                })}
            <form class="app-forslag__buttons" method="post" action=base>
                <input type="hidden" name=FORSLAG_FIELD value=id />
                <button
                    class="m-button m-button--md m-button--secondary"
                    id=format!("forslag-{id}-avvisa")
                    type="submit"
                    name=HANDLING_FIELD
                    value=Beslut::Avvisa.as_str()
                >
                    "Avvisa"
                </button>
                <button
                    class="m-button m-button--md m-button--primary"
                    id=format!("forslag-{id}-godkann")
                    type="submit"
                    name=HANDLING_FIELD
                    value=Beslut::Godkann.as_str()
                    disabled=blockerat
                    aria-describedby=blockerat.then_some(hinder_id)
                >
                    "Godkänn"
                </button>
            </form>
        </article>
    }
    .into_any()
}

/// Vad förslaget gäller och tabellen med uppgifterna (krav W102). `fore` är rubriken på kolumnen
/// med värdet i dag eller före förslaget, som en ny leverantör inte har.
#[component]
fn Innehall(
    innehall: ForslagInnehall,
    fore: &'static str,
    labelledby: String,
    base: String,
) -> impl IntoView {
    let ForslagInnehall {
        ny,
        nummer,
        namn,
        rader,
    } = innehall;
    // Leverantören är en länk så länge den finns.
    let leverantor = |ord: &str| {
        nummer.map(|nummer| match &namn {
            Some(namn) => view! {
                <a href=format!("{base}/{nummer}")>{format!("{ord} {nummer} {namn}")}</a>
            }
            .into_any(),
            None => format!("{ord} {nummer}").into_any(),
        })
    };
    let galler = if ny {
        let registrerad = leverantor("Leverantör").map(|namn| view! { " · " {namn} });
        view! { "Registrera ny leverantör" {registrerad} }.into_any()
    } else {
        view! { "Ändra " {leverantor("leverantör")} }.into_any()
    };
    let tabell = (!rader.is_empty()).then(|| {
        let (forsta, andra) = if ny {
            ("width: 30%", "width: 70%")
        } else {
            ("width: 24%", "width: 38%")
        };
        view! {
            <div class="m-table-scroll">
                <table
                    class="m-table m-table--stack m-table--top"
                    aria-labelledby=labelledby
                >
                    <thead>
                        <tr>
                            <th scope="col" style=forsta>"Uppgift"</th>
                            {(!ny).then(|| view! { <th scope="col" style=andra>{fore}</th> })}
                            <th scope="col" style=andra>"Förslag"</th>
                        </tr>
                    </thead>
                    <tbody>
                        {rader
                            .into_iter()
                            .map(|rad| {
                                let varde = if rad.num { "m-num app-num" } else { "m-table__lines" };
                                view! {
                                    <tr>
                                        <th scope="row" class="m-table__wrap">{rad.uppgift}</th>
                                        {(!ny)
                                            .then(|| {
                                                view! {
                                                    <td class="m-table__wrap app-break" data-label=fore>
                                                        <span class=varde>
                                                            {rad.fore.unwrap_or_else(|| "–".to_owned())}
                                                        </span>
                                                    </td>
                                                }
                                            })}
                                        <td class="m-table__wrap app-break" data-label="Förslag">
                                            <span class=varde>{rad.efter}</span>
                                            {rad
                                                .note
                                                .map(|note| {
                                                    view! { <span class="m-table__note">{note}</span> }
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
    });
    view! {
        <p class="app-forslag__galler">{galler}</p>
        {tabell}
    }
    .into_any()
}

/// "Beslutade förslag", sist på sidan (krav W104).
#[component]
fn Beslutade(beslutade: Vec<BeslutatForslag>, base: String) -> impl IntoView {
    view! {
        <section
            class="m-card m-card--flush app-beslutade"
            id="beslutade"
            aria-labelledby="beslutade-heading"
        >
            <div class="app-card-head">
                <h2 class="m-heading-card" id="beslutade-heading">
                    "Beslutade förslag"
                </h2>
            </div>
            <ul class="app-beslutade__list">
                {beslutade
                    .into_iter()
                    .map(|forslag| view! { <Beslutat forslag base=base.clone() /> })
                    .collect_view()}
            </ul>
        </section>
    }
    .into_any()
}

#[component]
fn Beslutat(forslag: BeslutatForslag, base: String) -> impl IntoView {
    let id = forslag.id;
    let rubrik_id = format!("beslutat-{id}-rubrik");
    let hint_id = format!("beslutat-{id}-angra-hint");
    let innehall = if forslag.raderat {
        view! { <p class="page-text">"Uppgifterna är raderade."</p> }.into_any()
    } else {
        view! {
            <details class="app-forslag__more">
                <summary>"Visa uppgifterna"</summary>
                <Innehall
                    innehall=forslag.innehall
                    fore="Före"
                    labelledby=rubrik_id.clone()
                    base=base.clone()
                />
            </details>
        }
        .into_any()
    };
    let angra = forslag.angra.map(|angra| {
        view! {
            <form class="app-beslutat__angra" method="post" action=base>
                <input type="hidden" name=FORSLAG_FIELD value=id />
                <button
                    class="m-button m-button--ghost"
                    id=format!("beslutat-{id}-angra")
                    type="submit"
                    name=HANDLING_FIELD
                    value=Beslut::Angra.as_str()
                    disabled=!angra.gar
                    aria-describedby=angra.hint.is_some().then(|| hint_id.clone())
                >
                    "Ångra"
                </button>
                {angra
                    .hint
                    .map(|text| {
                        view! {
                            <p class="m-field__hint app-break" id=hint_id>
                                {text}
                            </p>
                        }
                    })}
            </form>
        }
    });
    view! {
        <li class="app-beslutat" id=format!("beslutat-{id}")>
            <div class="app-beslutat__head">
                <h3 class="app-beslutat__program app-break" id=rubrik_id>
                    {forslag.program}
                </h3>
                <StatusChip status=forslag.status />
            </div>
            <p class="app-forslag__meta">{forslag.tid} " · " {forslag.av}</p>
            {innehall}
            {angra}
        </li>
    }
    .into_any()
}

/// Kortet med sökningen och tabellen (krav W87 och W88).
#[component]
fn Lista(view: LeverantorerView, base: String) -> impl IntoView {
    let form = NodeRef::<Form>::new();
    let navigate = use_navigate();
    // Med JavaScript går sökningen till adressen utan tomma värden, och "Visa inaktiva" skickar
    // formuläret själv (krav W87).
    let search = {
        let base = base.clone();
        move || {
            let Some(form) = form.get_untracked() else {
                return;
            };
            let sok = input_in(&form, "sok")
                .map(|input| input.value())
                .unwrap_or_default();
            let inaktiva = input_in(&form, "inaktiva").is_some_and(|input| input.checked());
            let target = format!("{base}{}", filter_query(sok.trim(), inaktiva));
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
    // `prop:` byter också det som användaren har ändrat i fältet, när filtret byts med en länk.
    let totalt = view.totalt;
    let visas = view.leverantorer.len();

    view! {
        <div class="m-card m-card--flush">
            <div class="app-leverantor-filter">
                <form
                    class="app-konto-search"
                    role="search"
                    method="get"
                    action=base.clone()
                    node_ref=form
                    on:submit=on_submit
                >
                    <div class="m-field app-konto-search__field">
                        <label class="m-label" for="sok">
                            "Sök leverantör"
                        </label>
                        <input
                            class="m-input m-input--compact"
                            id="sok"
                            name="sok"
                            type="search"
                            placeholder="Namn eller nummer"
                            autocomplete="off"
                            value=view.sok.clone()
                            prop:value=view.sok
                        />
                    </div>
                    <label class="m-check">
                        <input
                            type="checkbox"
                            id="inaktiva"
                            name="inaktiva"
                            value="1"
                            checked=view.inaktiva
                            prop:checked=view.inaktiva
                            on:change=on_change
                        />
                        "Visa inaktiva"
                    </label>
                    <button class="m-button m-button--secondary" type="submit">
                        "Sök"
                    </button>
                </form>
                <p class="app-konto-status" role="status" id="leverantorer-status">
                    "Visar "
                    {(visas != totalt)
                        .then(|| view! { <span class="m-num">{tal(visas)}</span> " av " })}
                    <AntalLeverantorer n=totalt />
                    {view
                        .rensa
                        .map(|href| {
                            view! {
                                " "
                                <a href=href>"Rensa sökningen"</a>
                            }
                        })}
                </p>
            </div>
            {match view.tomt {
                Some(tomt) => view! { <Ingen tomt totalt /> }.into_any(),
                None => view! { <Tabell leverantorer=view.leverantorer base /> }.into_any(),
            }}
        </div>
    }
    .into_any()
}

/// Texten när filtret inte visar några leverantörer (krav W88).
#[component]
fn Ingen(tomt: Tomt, totalt: usize) -> impl IntoView {
    let (text, href, link) = match tomt {
        Tomt::AllaInaktiva { href } if totalt == 1 => (
            "Den enda leverantören är inaktiv.".to_owned(),
            href,
            "Visa inaktiva",
        ),
        Tomt::AllaInaktiva { href } => (
            format!("Alla {} leverantörer är inaktiva.", tal(totalt)),
            href,
            "Visa inaktiva",
        ),
        Tomt::IngenTraff { href } => (
            "Inga leverantörer matchar sökningen.".to_owned(),
            href,
            "Visa alla leverantörer",
        ),
    };
    view! {
        <div class="app-card-body app-konto-empty">
            <p class="page-text">{text} " " <a href=href>{link}</a></p>
        </div>
    }
    .into_any()
}

/// Leverantörerna i svensk ordning (krav W87).
#[component]
fn Tabell(leverantorer: Vec<LeverantorRad>, base: String) -> impl IntoView {
    view! {
        <div class="m-table-scroll">
            <table class="m-table m-table--stack app-leverantor-table" aria-label="Leverantörer">
                <thead>
                    <tr>
                        <th scope="col" style="width: 40%">"Leverantör"</th>
                        <th scope="col" style="width: 20%">"Organisationsnummer"</th>
                        <th scope="col" style="width: 28%">"Betalas till"</th>
                        <th scope="col" style="width: 12%">"Status"</th>
                    </tr>
                </thead>
                <tbody>
                    {leverantorer
                        .into_iter()
                        .map(|leverantor| view! { <Rad leverantor base=base.clone() /> })
                        .collect_view()}
                </tbody>
            </table>
        </div>
    }
    .into_any()
}

#[component]
fn Rad(leverantor: LeverantorRad, base: String) -> impl IntoView {
    let land = leverantor.land.map(|land| format!(" · {land}"));
    view! {
        <tr>
            <th scope="row" class="m-table__wrap">
                <a class="app-leverantor-link" href=format!("{base}/{}", leverantor.nummer)>
                    {leverantor.namn}
                </a>
                " "
                <span class="m-table__note">
                    "Leverantör " <span class="m-num">{leverantor.nummer}</span> {land}
                </span>
                {leverantor
                    .i_forslag
                    .then(|| view! { <span class="m-table__note">"I ett förslag som väntar"</span> })}
            </th>
            <td class="m-table__wrap app-break m-num" data-label="Organisationsnummer">
                {leverantor.organisationsnummer.unwrap_or_else(|| "–".to_owned())}
            </td>
            <td class="m-table__wrap app-break" data-label="Betalas till">
                {match leverantor.betalas_till {
                    None => "–".into_any(),
                    Some(konto) => view! {
                        <span>{konto.sort} " " <span class="m-num">{konto.nummer}</span></span>
                        " "
                        {(konto.fler > 0)
                            .then(|| {
                                let ord = if konto.fler == 1 { "konto" } else { "konton" };
                                view! {
                                    <span class="m-table__note">
                                        <span class="m-num">{konto.fler}</span>
                                        {format!(" {ord} till")}
                                    </span>
                                }
                            })}
                    }
                    .into_any(),
                }}
            </td>
            <td class="app-leverantor-status">
                {(!leverantor.aktiv).then(|| view! { <span class="m-chip">"Inaktiv"</span> })}
            </td>
        </tr>
    }
    .into_any()
}
