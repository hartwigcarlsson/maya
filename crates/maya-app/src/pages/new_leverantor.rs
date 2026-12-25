//! "Registrera leverantör", och fälten som "Ändra leverantör" också använder.

use leptos::{html::Select, prelude::*};
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;
use lucide_leptos::{ArrowLeft, CircleAlert};

use super::{
    NotFoundPage,
    common::{FieldErrorText, NoticeView, hydrated, textarea_html},
};
use crate::{
    auth::{browser, messages::Notice},
    kontoplan::posted,
    leverantor::{Falt, FaltFel, NewLeverantorView, PostedLeverantor, new_leverantor, raknord},
};

/// Sidan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Sidan gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Leverantören gick inte att registrera av ett annat skäl än fälten.
const FAILED: &str = "Leverantören gick inte att registrera. Försök igen.";

/// `/foretag/<id>/leverantorer/ny` (krav W89). Ett företag som inte finns eller inte är
/// användarens ger sidan för en okänd sökväg (krav S35).
#[component]
pub fn NewLeverantorSida() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();
    let loaded = Resource::new(id, new_leverantor);
    let posted = SharedValue::new(posted::<PostedLeverantor>).into_inner();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar formuläret …"</p> }>
            {move || {
                let posted = posted.clone();
                Suspend::new(async move {
                    match loaded.await {
                        Ok(Some(view)) => view! { <NewLeverantor view posted /> }.into_any(),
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
fn NewLeverantor(view: NewLeverantorView, posted: Option<PostedLeverantor>) -> impl IntoView {
    let base = format!("/foretag/{}/leverantorer", view.id);
    // Sverige är förvalt (krav V5).
    let posted = posted.unwrap_or_else(|| PostedLeverantor {
        falt: Falt {
            land: "SE".to_owned(),
            ..Falt::default()
        },
        ..PostedLeverantor::default()
    });
    let falt = posted.falt;
    let fel = Fel::new(posted.fel);
    let busy = RwSignal::new(false);

    view! {
        <Title text="Registrera leverantör – Maya" />
        <a class="app-back" href=base.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            "Leverantörer"
        </a>
        <h1 class="m-heading-page">"Registrera leverantör"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <p class="page-text">
            "Bara namn och land krävs. Resten kan du lägga till senare."
        </p>
        // Formuläret skickas som ett vanligt POST också med JavaScript (krav S36).
        <form
            class="app-leverantor-form"
            method="post"
            action=format!("{base}/ny")
            novalidate
            on:submit=move |_| busy.set(true)
        >
            <Felsammanfattning fel />
            <div class="m-form-groups">
                <LeverantorGrupp falt=falt.clone() lander=view.lander fel />
                <fieldset class="m-card m-fieldset">
                    <legend class="m-heading-card">"Betalning"</legend>
                    <p class="m-field__hint">
                        "Fyll i det som står på leverantörens fakturor. Maya kontrollerar att numren är rätt skrivna, inte att de tillhör leverantören."
                    </p>
                    <BetalningsvillkorFalt value=falt.betalningsvillkor.clone() fel />
                    <BetalkontoFalt falt=falt.clone() fel />
                    <p class="m-field__hint">
                        "Fler betalkonton kan du lägga till på leverantörens sida."
                    </p>
                </fieldset>
                <KontaktGrupp falt fel />
            </div>
            {posted.failed.then(|| view! { <NoticeView notice=Notice::danger(FAILED) /> })}
            <div class="app-org-form__buttons">
                <button
                    class="m-button m-button--md m-button--primary"
                    type="submit"
                    disabled=move || busy.get()
                >
                    {move || if busy.get() { "Registrerar …" } else { "Registrera leverantör" }}
                </button>
                <a class="m-button m-button--md m-button--ghost" href=base.clone()>
                    "Avbryt"
                </a>
            </div>
        </form>
    }
    .into_any()
}

/// Felen i ett formulär, som varje fält slår upp sitt i.
#[derive(Clone, Copy)]
pub struct Fel {
    fel: StoredValue<Vec<FaltFel>>,
}

impl Fel {
    pub fn new(fel: Vec<FaltFel>) -> Self {
        Self {
            fel: StoredValue::new(fel),
        }
    }

    fn get(self, id: &str) -> Option<FaltFel> {
        self.fel
            .with_value(|fel| fel.iter().find(|fel| fel.falt == id).cloned())
    }

    fn has(self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// Om fältet får fokus när sidan öppnas: det första med fel, annars Namn (krav W98).
    fn autofocus(self, id: &str) -> bool {
        self.fel.with_value(|fel| match fel.first() {
            Some(forsta) => forsta.falt == id,
            None => id == "namn",
        })
    }

    /// Id:n för `aria-describedby`: hjälptexten och felet.
    fn described(self, id: &str, hint: bool) -> Option<String> {
        let hint = hint.then(|| format!("{id}-hint"));
        let error = self.has(id).then(|| format!("{id}-error"));
        let ids: Vec<_> = hint.into_iter().chain(error).collect();
        (!ids.is_empty()).then(|| ids.join(" "))
    }
}

/// Fel i fler än ett fält, med en länk till varje (krav W98).
#[component]
pub fn Felsammanfattning(fel: Fel) -> impl IntoView {
    let fel = fel.fel.get_value();
    let antal = fel.len();
    (antal > 1).then(|| {
        view! {
            <div class="m-notice m-notice--danger" role="alert">
                <CircleAlert size=18 attr:aria-hidden="true" />
                <span>
                    {raknord(antal)} " uppgifter behöver rättas: "
                    {fel
                        .into_iter()
                        .enumerate()
                        .map(|(i, fel)| {
                            let mellan = match i {
                                0 => None,
                                i if i + 1 == antal => Some(" och "),
                                _ => Some(", "),
                            };
                            let id = fel.falt.clone();
                            // Utan JavaScript flyttar webbläsaren fokus till fältet. Med
                            // `external` låter routern bli länken.
                            view! {
                                {mellan}
                                <a
                                    href=format!("#{}", fel.falt)
                                    rel="external"
                                    on:click=move |event| {
                                        event.prevent_default();
                                        browser::focus(&id);
                                    }
                                >
                                    {fel.namn}
                                </a>
                            }
                        })
                        .collect_view()} "."
                </span>
            </div>
        }
    })
}

// Komponenterna för fälten ger `into_any()`. Utan det blir varje fälts typ en del av hela
// formulärets, och WASM-filen i debug växer med en femtedel.

/// Etiketten över ett fält, med "(valfritt)" för det som inte krävs (krav W89).
#[component]
fn Etikett(id: &'static str, text: &'static str, valfritt: bool) -> impl IntoView {
    view! {
        <label class="m-label" for=id>
            {text}
            {valfritt.then(|| view! { " " <span class="m-label__optional">"(valfritt)"</span> })}
        </label>
    }
    .into_any()
}

/// Hjälptexten och felet under ett fält.
#[component]
fn UnderFalt(id: &'static str, hint: Option<&'static str>, fel: Fel) -> impl IntoView {
    view! {
        {hint
            .map(|text| view! { <p class="m-field__hint" id=format!("{id}-hint")>{text}</p> })}
        {fel
            .get(id)
            .map(|problem| {
                view! {
                    <FieldErrorText id=format!("{id}-error") text=problem.text>
                        {problem.oppna.map(|href| view! { " " <a href=href>"Öppna leverantören"</a> })}
                    </FieldErrorText>
                }
            })}
    }
    .into_any()
}

/// Vad som skiljer ett textfält från ett annat (krav W101).
#[derive(Clone, Copy, Default)]
struct Typ {
    /// `type`, om det inte är `text`.
    input: Option<&'static str>,
    inputmode: Option<&'static str>,
    /// Siffrorna i fältet är lika breda.
    num: bool,
    /// Numret skrivs med versaler och är inte ett ord som kan stavas fel.
    versaler: bool,
}

const TEXT: Typ = Typ {
    input: None,
    inputmode: None,
    num: false,
    versaler: false,
};
const NUM: Typ = Typ { num: true, ..TEXT };
const VERSALER: Typ = Typ {
    versaler: true,
    ..NUM
};
const SIFFROR: Typ = Typ {
    inputmode: Some("numeric"),
    ..NUM
};

/// Ett textfält med etikett, hjälptext och fel. `dolt` är satt för ett fält som med JavaScript
/// bara visas ibland. Det är då inaktivt, så att det inte skickas.
#[component]
fn TextFalt(
    id: &'static str,
    etikett: &'static str,
    value: String,
    fel: Fel,
    #[prop(default = TEXT)] typ: Typ,
    #[prop(default = true)] valfritt: bool,
    #[prop(optional)] hint: Option<&'static str>,
    #[prop(optional, into)] dolt: Signal<bool>,
) -> impl IntoView {
    view! {
        <div class="m-field" hidden=move || dolt.get()>
            <Etikett id text=etikett valfritt />
            <input
                class=if typ.num { "m-input m-num" } else { "m-input" }
                id=id
                name=id
                type=typ.input.unwrap_or("text")
                inputmode=typ.inputmode
                autocomplete="off"
                autocapitalize=typ.versaler.then_some("characters")
                spellcheck=typ.versaler.then_some("false")
                aria-required=(!valfritt).then_some("true")
                autofocus=fel.autofocus(id)
                aria-invalid=fel.has(id).to_string()
                aria-describedby=fel.described(id, hint.is_some())
                disabled=move || dolt.get()
                value=value
            />
            <UnderFalt id hint fel />
        </div>
    }
    .into_any()
}

/// Gruppen "Leverantör" (krav W89 och W100).
#[component]
pub fn LeverantorGrupp(falt: Falt, lander: Vec<(String, String)>, fel: Fel) -> impl IntoView {
    let okant = !lander.iter().any(|(kod, _)| *kod == falt.land);
    view! {
        <fieldset class="m-card m-fieldset">
            <legend class="m-heading-card">"Leverantör"</legend>
            <TextFalt id="namn" etikett="Namn" value=falt.namn fel valfritt=false />
            <div class="m-field">
                <Etikett id="land" text="Land" valfritt=false />
                <select
                    class="m-input"
                    id="land"
                    name="land"
                    autocomplete="off"
                    aria-required="true"
                    autofocus=fel.autofocus("land")
                    aria-invalid=fel.has("land").to_string()
                    aria-describedby=fel.described("land", false)
                >
                    // Ett land som inte finns i listan ska inte bli det första i den.
                    {okant
                        .then(|| {
                            view! {
                                <option value="" selected=true>
                                    "Välj land"
                                </option>
                            }
                        })}
                    {lander
                        .into_iter()
                        .map(|(kod, namn)| {
                            let selected = kod == falt.land;
                            view! {
                                <option value=kod selected=selected>
                                    {namn}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
                <UnderFalt id="land" hint=None fel />
            </div>
            <TextFalt
                id="organisationsnummer"
                etikett="Organisationsnummer"
                value=falt.organisationsnummer
                fel
                typ=NUM
                hint="Svensk leverantör: tio siffror. En enskild firma har ägarens personnummer. Utländsk leverantör: numret som det står på fakturan."
            />
            <TextFalt
                id="momsregistreringsnummer"
                etikett="Momsregistreringsnummer"
                value=falt.momsregistreringsnummer
                fel
                typ=VERSALER
                hint="Börjar med landskoden, till exempel SE556677889901."
            />
        </fieldset>
    }
    .into_any()
}

/// Fältet "Betalningsvillkor, dagar" (krav W89 och W100).
#[component]
pub fn BetalningsvillkorFalt(value: String, fel: Fel) -> impl IntoView {
    view! {
        <TextFalt
            id="betalningsvillkor"
            etikett="Betalningsvillkor, dagar"
            value
            fel
            typ=SIFFROR
            hint="Antal dagar från fakturadatum. Blir förslaget till förfallodag när leverantörsfakturor finns i Maya."
        />
    }
    .into_any()
}

/// Fälten för ett betalkonto (krav W105). Med JavaScript visas Clearingnummer och BIC bara för
/// sin sort, eller så länge de har ett fel som användaren behöver se.
#[component]
pub fn BetalkontoFalt(falt: Falt, fel: Fel) -> impl IntoView {
    let ready = hydrated();
    let skickad = StoredValue::new(falt.sort.clone());
    let sort = RwSignal::new(falt.sort.clone());
    let select = NodeRef::<Select>::new();
    // Sorten kan ha valts innan sidan var hydrerad.
    Effect::new(move |_| {
        if let Some(select) = select.get() {
            sort.set(select.value());
        }
    });
    let dolt = move |id: &'static str, for_sort: &'static str| {
        let har_fel = fel.has(id);
        Signal::derive(move || {
            let vald = sort.get();
            ready.get()
                && vald != for_sort
                && !(har_fel && skickad.with_value(|skickad| *skickad == vald))
        })
    };
    view! {
        <div class="m-field">
            <Etikett id="sort" text="Sort" valfritt=true />
            <select
                class="m-input"
                id="sort"
                name="sort"
                autocomplete="off"
                node_ref=select
                autofocus=fel.autofocus("sort")
                aria-invalid=fel.has("sort").to_string()
                aria-describedby=fel.described("sort", false)
                on:change=move |event| sort.set(event_target_value(&event))
            >
                {[
                    ("", "Välj sort"),
                    ("bankgiro", "Bankgiro"),
                    ("plusgiro", "Plusgiro"),
                    ("bankkonto", "Bankkonto"),
                    ("iban", "IBAN"),
                ]
                    .into_iter()
                    .map(|(value, text)| {
                        let selected = value == falt.sort;
                        view! {
                            <option value=value selected=selected>
                                {text}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
            <UnderFalt id="sort" hint=None fel />
        </div>
        <TextFalt
            id="clearingnummer"
            etikett="Clearingnummer"
            value=falt.clearingnummer
            fel
            typ=SIFFROR
            hint="Bara för bankkonto."
            dolt=dolt("clearingnummer", "bankkonto")
        />
        <TextFalt id="nummer" etikett="Nummer" value=falt.nummer fel typ=VERSALER />
        <TextFalt
            id="bic"
            etikett="BIC"
            value=falt.bic
            fel
            typ=VERSALER
            hint="Bara för IBAN."
            dolt=dolt("bic", "iban")
        />
    }
    .into_any()
}

/// Gruppen "Kontakt" (krav W89 och W101).
#[component]
pub fn KontaktGrupp(falt: Falt, fel: Fel) -> impl IntoView {
    view! {
        <fieldset class="m-card m-fieldset">
            <legend class="m-heading-card">"Kontakt"</legend>
            <TextFalt
                id="epost"
                etikett="E-postadress"
                value=falt.epost
                fel
                typ=Typ {
                    input: Some("email"),
                    ..TEXT
                }
            />
            <div class="m-field">
                <Etikett id="adress" text="Adress" valfritt=true />
                <textarea
                    class="m-input"
                    id="adress"
                    name="adress"
                    rows="3"
                    autocomplete="off"
                    autofocus=fel.autofocus("adress")
                    aria-invalid=fel.has("adress").to_string()
                    aria-describedby=fel.described("adress", false)
                    inner_html=textarea_html(&falt.adress)
                ></textarea>
                <UnderFalt id="adress" hint=None fel />
            </div>
            <div class="m-field-pair">
                <TextFalt id="postnummer" etikett="Postnummer" value=falt.postnummer fel typ=NUM />
                <TextFalt id="ort" etikett="Ort" value=falt.ort fel />
            </div>
        </fieldset>
    }
    .into_any()
}
