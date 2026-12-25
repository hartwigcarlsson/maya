use leptos::{html::H1, prelude::*};
use leptos_meta::Title;
use lucide_leptos::{ArrowLeft, Plus};

use super::{
    NotFoundPage,
    common::{NoticeView, leverantor_key, title_text},
};
use crate::{
    auth::messages::Notice,
    kontoplan::posted,
    leverantor::{
        BETALKONTO_FIELD, BeskedView, BetalkontoRad, HANDLING_FIELD, Handling, HistorikRad,
        LeverantorView, PostedHandling, read_leverantor_page,
    },
};

/// Leverantören gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Leverantören gick inte att hämta. Ladda om sidan för att försöka igen.";
/// En knapp på sidan gick inte att använda.
const FAILED: &str = "Leverantören gick inte att ändra. Försök igen.";

/// `/foretag/<id>/leverantorer/<nummer>` (krav W92). En leverantör som inte finns ger sidan för en
/// okänd sökväg (krav S35).
#[component]
pub fn LeverantorSida() -> impl IntoView {
    let loaded = Resource::new(leverantor_key(), |(id, nummer)| async move {
        match nummer {
            Some(nummer) => read_leverantor_page(id, nummer).await,
            None => Ok(None),
        }
    });
    let posted = SharedValue::new(posted::<PostedHandling>).into_inner();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar leverantören …"</p> }>
            {move || {
                Suspend::new(async move {
                    match loaded.await {
                        Ok(Some(view)) => view! { <Leverantor view posted /> }.into_any(),
                        Ok(None) => view! { <NotFoundPage /> }.into_any(),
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
fn Leverantor(view: LeverantorView, posted: Option<PostedHandling>) -> impl IntoView {
    let lista = format!("/foretag/{}/leverantorer", view.id);
    let base = format!("{lista}/{}", view.nummer);
    let forslagen = lista.clone();
    let title = title_text(format!("Leverantör {} {} – Maya", view.nummer, view.namn));
    // Efter registreringen får rubriken fokus, så att en skärmläsare läser namnet och beskedet
    // (krav W90). Efter ett sidbyte väntar effekten tills rubriken står på sidan.
    let heading = NodeRef::<H1>::new();
    if matches!(view.besked, Some(BeskedView::Registrerad { .. })) {
        Effect::new(move |_| {
            if let Some(heading) = heading.get() {
                request_animation_frame(move || {
                    let _ = heading.focus();
                });
            }
        });
    }
    let besked = view
        .besked
        .clone()
        .map(|besked| view! { <Besked besked namn=view.namn.clone() nummer=view.nummer lista=lista.clone() /> });
    let (handling, text) = if view.aktiv {
        (Handling::Inaktivera, "Inaktivera leverantör")
    } else {
        (Handling::Aktivera, "Aktivera leverantör")
    };

    view! {
        <Title text=title />
        <a class="app-back" href=lista>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            "Leverantörer"
        </a>
        <div class="app-page-head">
            <div class="app-leverantor-title">
                <h1
                    class="m-heading-page app-break"
                    id="page-heading"
                    tabindex="-1"
                    node_ref=heading
                >
                    {view.namn.clone()}
                </h1>
                {(!view.aktiv).then(|| view! { <span class="m-chip">"Inaktiv"</span> })}
            </div>
            <a class="m-button m-button--md m-button--primary" href=format!("{base}/andra")>
                "Ändra uppgifter"
            </a>
        </div>
        <p class="page-text app-kontoplan-meta app-break">
            "Leverantör " <span class="m-num">{view.nummer}</span> " · registrerad "
            <span class="m-num">{view.registrerad.clone()}</span> " av "
            {view.registrerad_av.clone()}
        </p>
        <div class="m-rule-double" aria-hidden="true"></div>
        {posted.filter(|posted| posted.failed).map(|_| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
        {besked}
        {view
            .forslag
            .iter()
            .map(|(forslag, program)| {
                view! {
                    <div class="m-notice app-leverantor-besked app-break" role="status">
                        <span>
                            {format!("Ett förslag från {program} vill ändra leverantören. ")}
                            <a href=format!("{forslagen}#forslag-{forslag}")>"Visa förslaget"</a>
                        </span>
                    </div>
                }
            })
            .collect_view()}
        <div class="m-form-groups">
            <section class="m-card app-leverantor-card" aria-labelledby="leverantor-heading">
                <h2 class="m-heading-card" id="leverantor-heading">
                    "Leverantör"
                </h2>
                <dl class="app-values">
                    <Varde rubrik="Land" varde=Some(view.land.clone()) />
                    <Varde
                        rubrik="Organisationsnummer"
                        varde=view.organisationsnummer.clone()
                        num=true
                    />
                    <Varde
                        rubrik="Momsregistreringsnummer"
                        varde=view.momsregistreringsnummer.clone()
                        num=true
                    />
                </dl>
            </section>
            <Betalning
                betalningsvillkor=view.betalningsvillkor.clone()
                betalkonton=view.betalkonton.clone()
                base=base.clone()
            />
            <Kontakt epost=view.epost.clone() adress=view.adress.clone() />
        </div>
        <Historik historik=view.historik.clone() />
        <div class="app-konto-remove">
            <div class="app-leverantor-actions">
                <form method="post" action=base.clone()>
                    <button
                        class="m-button m-button--md m-button--secondary"
                        type="submit"
                        name=HANDLING_FIELD
                        value=handling.as_str()
                        aria-describedby="aktiv-hint"
                    >
                        {text}
                    </button>
                </form>
                {view
                    .forslag
                    .is_empty()
                    .then(|| {
                        view! {
                            <a
                                class="m-button m-button--md m-button--secondary"
                                href=format!("{base}/ta-bort")
                            >
                                "Ta bort leverantör"
                            </a>
                        }
                    })}
            </div>
            <p class="m-field__hint" id="aktiv-hint">
                "En inaktiv leverantör visas bara när du väljer Visa inaktiva. När leverantörsfakturor finns i Maya går den inte att välja på en ny faktura."
            </p>
            // En leverantör med ett förslag som väntar går inte att ta bort (krav V17).
            {(!view.forslag.is_empty())
                .then(|| {
                    view! {
                        <p class="page-text">
                            "Leverantören kan tas bort när förslaget är godkänt eller avvisat."
                        </p>
                    }
                })}
        </div>
    }
    .into_any()
}

/// Beskedet efter en ändring (krav W90, W92, W99 och W106).
#[component]
fn Besked(besked: BeskedView, namn: String, nummer: i64, lista: String) -> impl IntoView {
    let innehall = match besked {
        BeskedView::Text(text) => text.into_any(),
        BeskedView::Registrerad { samma_namn } => view! {
            {format!("{namn} är registrerad som leverantör {nummer}. ")}
            {samma_namn
                .map(|annan| {
                    view! {
                        <a href=format!("{lista}/{annan}")>{format!("Leverantör {annan}")}</a>
                        " har samma namn. "
                    }
                })}
            <a href=format!("{lista}/ny")>"Registrera en leverantör till"</a>
        }
        .into_any(),
    };
    view! {
        <div class="m-notice app-leverantor-besked app-break" role="status">
            <span>{innehall}</span>
        </div>
    }
    .into_any()
}

/// En uppgift som text, bara när den är ifylld (krav W92).
#[component]
fn Varde(
    rubrik: &'static str,
    varde: Option<String>,
    #[prop(optional)] num: bool,
) -> impl IntoView {
    varde
        .map(|varde| {
            view! {
                <div>
                    <dt>{rubrik}</dt>
                    " "
                    <dd class=num.then_some("m-num app-num")>{varde}</dd>
                    " "
                </div>
            }
        })
        .into_any()
}

/// Kortet "Betalning" med betalkontona (krav W92 och W106).
#[component]
fn Betalning(
    betalningsvillkor: Option<String>,
    betalkonton: Vec<BetalkontoRad>,
    base: String,
) -> impl IntoView {
    let fler = betalkonton.len() > 1;
    let add = format!("{base}/betalkonto");
    let tabell = if betalkonton.is_empty() {
        view! { <p class="page-text">"Inga betalkonton."</p> }.into_any()
    } else {
        view! {
            <table
                class="m-table m-table--stack m-table--card"
                aria-label="Betalkonton"
            >
                <thead>
                    <tr>
                        <th scope="col">"Betalkonto"</th>
                        <th scope="col">"Förvalt"</th>
                        <th scope="col">"Åtgärd"</th>
                    </tr>
                </thead>
                <tbody>
                    {betalkonton
                        .into_iter()
                        .map(|konto| view! { <KontoRad konto fler base=base.clone() /> })
                        .collect_view()}
                </tbody>
            </table>
        }
        .into_any()
    };
    view! {
        <section class="m-card app-leverantor-card" aria-labelledby="betalning-heading">
            <h2 class="m-heading-card" id="betalning-heading">
                "Betalning"
            </h2>
            {betalningsvillkor
                .map(|villkor| {
                    view! {
                        <dl class="app-values">
                            <Varde rubrik="Betalningsvillkor" varde=Some(villkor) />
                        </dl>
                    }
                })}
            {tabell}
            {fler
                .then(|| {
                    view! {
                        <p class="m-field__hint" id="forvalt-hint">
                            "Gör ett annat konto till förvalt för att kunna ta bort det här."
                        </p>
                    }
                })}
            <a class="m-button m-button--secondary app-betalkonto-add" href=add>
                <Plus size=16 attr:aria-hidden="true" />
                "Lägg till betalkonto"
            </a>
            <p class="m-field__hint">
                "Numren är kontrollerade som rätt skrivna, inte mot banken. Jämför med fakturan före en betalning."
            </p>
        </section>
    }
    .into_any()
}

/// Ett betalkonto. Det förvalda går bara att ta bort när det är det enda (krav V24).
#[component]
fn KontoRad(konto: BetalkontoRad, fler: bool, base: String) -> impl IntoView {
    let beskrivning = konto.beskrivning;
    view! {
        <tr>
            <th scope="row" class="m-table__wrap app-break">
                {konto.sort} " " <span class="m-num app-num">{konto.nummer}</span>
                {konto
                    .bic
                    .map(|bic| {
                        view! { " " <span class="m-table__note">"BIC " {bic}</span> }
                    })}
            </th>
            <td>{konto.forvalt.then(|| view! { <span class="m-chip">"Förvalt"</span> })}</td>
            <td>
                {(!konto.forvalt || !fler)
                    .then(|| {
                        view! {
                            <form class="app-betalkonto-actions" method="post" action=base>
                                <input type="hidden" name=BETALKONTO_FIELD value=konto.id />
                                {(!konto.forvalt)
                                    .then(|| {
                                        view! {
                                            <button
                                                class="m-button m-button--secondary"
                                                type="submit"
                                                name=HANDLING_FIELD
                                                value=Handling::GorForvalt.as_str()
                                                aria-label=format!("Gör till förvalt: {beskrivning}")
                                            >
                                                "Gör till förvalt"
                                            </button>
                                        }
                                    })}
                                " "
                                <button
                                    class="m-button m-button--secondary"
                                    type="submit"
                                    name=HANDLING_FIELD
                                    value=Handling::TaBort.as_str()
                                    aria-label=format!("Ta bort {beskrivning}")
                                >
                                    "Ta bort"
                                </button>
                            </form>
                        }
                    })}
            </td>
        </tr>
    }
    .into_any()
}

/// Kortet "Kontakt" (krav W92).
#[component]
fn Kontakt(epost: Option<String>, adress: Vec<String>) -> impl IntoView {
    let innehall = if epost.is_none() && adress.is_empty() {
        view! { <p class="page-text">"Inga kontaktuppgifter."</p> }.into_any()
    } else {
        view! {
            <dl class="app-values">
                <Varde rubrik="E-postadress" varde=epost />
                <Varde
                    rubrik="Adress"
                    varde=(!adress.is_empty()).then(|| adress.join("\n"))
                />
            </dl>
        }
        .into_any()
    };
    view! {
        <section class="m-card app-leverantor-card" aria-labelledby="kontakt-heading">
            <h2 class="m-heading-card" id="kontakt-heading">
                "Kontakt"
            </h2>
            {innehall}
        </section>
    }
    .into_any()
}

/// Historiken, den senaste händelsen först (krav W94).
#[component]
fn Historik(historik: Vec<HistorikRad>) -> impl IntoView {
    view! {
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
                        {historik
                            .into_iter()
                            .map(|rad| {
                                view! {
                                    <tr>
                                        <th scope="row" class="m-num">{rad.tid}</th>
                                        <td class="m-table__wrap app-break">
                                            {rad
                                                .texter
                                                .into_iter()
                                                .map(|text| view! { <div>{text}</div> })
                                                .collect_view()}
                                        </td>
                                        <td class="m-table__wrap app-break" data-label="Av">
                                            {rad.av}
                                            {rad
                                                .forslag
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
    }
    .into_any()
}
