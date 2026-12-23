use leptos::{
    html::{Input, Select},
    prelude::*,
};
use leptos_meta::Title;
use leptos_router::hooks::{use_navigate, use_params_map};
use lucide_leptos::{ArrowLeft, CircleAlert};

use super::{
    NotFoundPage,
    common::{NoticeView, hydrated, notice_view},
};
use crate::{
    auth::{
        Problem, browser,
        messages::{Notice, UNREACHABLE},
    },
    rakenskapsar::{
        FORM_FIELD, FORM_MISSING, FORMS, FORSTA_FIELD, FirstYear, NewYearPage, NewYearView,
        PostedYear, QUESTION_HEADING, SLUT_FIELD, START_FIELD, SVAR_FIELD, SVAR_JA, SVAR_MISSING,
        YearErrors, YearInput, add_first_rakenskapsar, new_rakenskapsar, posted_year, question,
        twelve_months_from,
    },
};

/// Sidan gick inte att hämta vid sidbyte.
const NOT_LOADED: &str = "Sidan gick inte att hämta. Ladda om sidan för att försöka igen.";
/// Svarar servern med ett annat fel än fälten.
pub const FAILED: &str = "Räkenskapsåret gick inte att lägga till. Försök igen.";
/// Texten i "Lägg till räkenskapsår" medan servern svarar.
pub const ADDING: &str = "Lägger till …";

/// Formuläret som skickades utan JavaScript, om sidan är svaret på ett POST. Följer med i
/// datan för hydrering, så att sidan inte tappar felen och värdena (krav S25).
fn posted() -> Option<PostedYear> {
    SharedValue::new(posted_year).into_inner()
}

/// `/foretag/<id>/rakenskapsar/nytt` (krav W59–W61, W66 och W68). Ett företag som inte finns
/// eller inte är användarens ger sidan för en okänd sökväg, och ett företag som redan har ett
/// år leder till företagets sida (krav S24).
#[component]
pub fn NewRakenskapsarPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();
    let loaded = Resource::new(id, new_rakenskapsar);
    let posted = posted();

    view! {
        <Suspense fallback=|| view! { <p class="page-text">"Hämtar företaget …"</p> }>
            {move || {
                let posted = posted.clone();
                Suspend::new(async move {
                    match loaded.await {
                        Ok(NewYearPage::Form(view)) => {
                            view! { <NewYear view posted /> }.into_any()
                        }
                        Ok(NewYearPage::HasYear { id }) => {
                            redirect(&format!("/foretag/{id}"));
                            ().into_any()
                        }
                        Ok(NewYearPage::NotFound) => view! { <NotFoundPage /> }.into_any(),
                        Err(_) => {
                            view! { <NoticeView notice=Notice::danger(NOT_LOADED) /> }.into_any()
                        }
                    }
                })
            }}
        </Suspense>
    }
}

/// Till företagets sida: på servern med `303`, och i webbläsaren efter ett sidbyte (krav S24).
fn redirect(location: &str) {
    #[cfg(feature = "ssr")]
    if let Some(response) = use_context::<leptos_axum::ResponseOptions>() {
        response.set_status(http::StatusCode::SEE_OTHER);
        if let Ok(value) = http::HeaderValue::from_str(location) {
            response.insert_header(http::header::LOCATION, value);
        }
    }
    browser::go_to(location);
}

#[component]
fn NewYear(view: NewYearView, posted: Option<PostedYear>) -> impl IntoView {
    let action = format!("/foretag/{}/rakenskapsar/nytt", view.id);
    let back = format!("/foretag/{}", view.id);
    let posted = posted.unwrap_or_else(|| PostedYear {
        input: YearInput {
            foretagsform: view.saved_form.clone().unwrap_or_default(),
            svar: match view.saved_svar {
                Some(true) => "ja".to_owned(),
                Some(false) => "nej".to_owned(),
                None => String::new(),
            },
            ..YearInput::default()
        },
        ..PostedYear::default()
    });
    let ready = hydrated();
    let errors = RwSignal::new(posted.errors.clone());
    let notice = RwSignal::new(posted.failed.then(|| Notice::danger(FAILED)));
    let busy = RwSignal::new(false);
    let form = RwSignal::new(posted.input.foretagsform.clone());
    let svar = RwSignal::new(posted.input.svar.clone());
    let forsta = RwSignal::new(posted.input.forsta);
    // Användaren har själv skrivit i Slutdatum, och Maya fyller inte i det (krav W68).
    let slut_edited = RwSignal::new(!posted.input.slut.is_empty());
    let first = posted.errors.first_field().unwrap_or(FORM_FIELD);
    let form_select = NodeRef::<Select>::new();
    let start_input = NodeRef::<Input>::new();
    let slut_input = NodeRef::<Input>::new();
    let navigate = use_navigate();

    // Fokus i första fältet med fel, eller i Företagsform, när formuläret visas (krav W61).
    // `autofocus` gäller bara när sidan laddas. Effekter körs bara i webbläsaren.
    Effect::new(move |_| {
        if form_select.get().is_some() {
            request_animation_frame(move || browser::focus(first));
        }
    });

    let id = view.id.clone();
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let value = |input: NodeRef<Input>| {
            input
                .get_untracked()
                .map(|input| input.value())
                .unwrap_or_default()
        };
        let input = YearInput {
            foretagsform: form.get_untracked(),
            svar: svar.get_untracked(),
            forsta: forsta.get_untracked(),
            start: value(start_input),
            slut: value(slut_input),
        };
        errors.set(YearErrors::default());
        notice.set(None);
        busy.set(true);
        let navigate = navigate.clone();
        let id = id.clone();
        leptos::task::spawn_local(async move {
            match add_first_rakenskapsar(id, input).await {
                Ok(FirstYear::Added { id } | FirstYear::HasYear { id }) => {
                    navigate(&format!("/foretag/{id}"), Default::default());
                    return;
                }
                Ok(FirstYear::Invalid(invalid)) => {
                    let field = invalid.first_field().unwrap_or(FORM_FIELD);
                    errors.set(invalid);
                    browser::focus(field);
                }
                Err(error) if Problem::of(&error) == Problem::Unreachable => {
                    notice.set(Some(Notice::danger(UNREACHABLE)));
                }
                Err(_) => notice.set(Some(Notice::danger(FAILED))),
            }
            busy.set(false);
        });
    };

    // Med JavaScript fylls Slutdatum i när Startdatum är den första i en månad (krav W68).
    let on_start = move |_| {
        if forsta.get_untracked() || slut_edited.get_untracked() {
            return;
        }
        let (Some(start), Some(slut)) = (start_input.get_untracked(), slut_input.get_untracked())
        else {
            return;
        };
        if let Some(end) = twelve_months_from(&start.value()) {
            slut.set_value(&end);
        }
    };

    // Frågan för den valda formen. Före hydreringen och utan JavaScript visas den alltid
    // (krav W60).
    let shown_question = move || question(&form.get());
    let question_visible = move || !ready.get() || shown_question().is_some();
    let kalenderar = move || ready.get() && shown_question().is_some() && svar.get() == "ja";

    let form_error = move || errors.with(|errors| errors.form);
    let svar_error = move || errors.with(|errors| errors.svar);
    let start_error = move || errors.with(|errors| errors.start.clone());
    let slut_error = move || errors.with(|errors| errors.slut);
    let described = |hint: &'static str, error: &'static str, invalid: bool| {
        if invalid {
            format!("{hint} {error}")
        } else {
            hint.to_owned()
        }
    };
    let saved = posted.input.clone();

    view! {
        <Title text="Lägg till räkenskapsår – Maya" />
        <a class="app-back app-break" href=back.clone()>
            <ArrowLeft size=16 attr:aria-hidden="true" />
            {view.name.clone()}
        </a>
        <h1 class="m-heading-page">"Lägg till räkenskapsår"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <p class="page-text">
            "Välj det räkenskapsår som bokföringen i Maya ska börja med. Åren efter det lägger du till ett i taget."
        </p>
        <section class="m-card app-org-card" aria-label="Räkenskapsåret">
            <form class="app-org-form" method="post" action=action novalidate on:submit=submit>
                <dl class="app-values app-year-company">
                    <div>
                        <dt>"Företag"</dt>
                        <dd>{view.name.clone()}</dd>
                    </div>
                    <div>
                        <dt>"Organisationsnummer"</dt>
                        <dd class="m-num">{view.organisationsnummer.clone()}</dd>
                    </div>
                </dl>
                <p class="m-field__hint">
                    "Kontrollera att organisationsnumret stämmer. Det går inte att ändra."
                </p>
                <div class="m-field">
                    <label class="m-label" for=FORM_FIELD>
                        "Företagsform"
                    </label>
                    <select
                        node_ref=form_select
                        class="m-input"
                        id=FORM_FIELD
                        name=FORM_FIELD
                        aria-required="true"
                        autofocus=first == FORM_FIELD
                        aria-invalid=move || form_error().to_string()
                        aria-describedby=move || form_error().then_some("foretagsform-error")
                        on:change=move |event| form.set(event_target_value(&event))
                    >
                        <option value="" selected=saved.foretagsform.is_empty()>
                            "Välj företagsform"
                        </option>
                        {FORMS
                            .iter()
                            .map(|(value, label)| {
                                view! {
                                    <option value=*value selected=saved.foretagsform == *value>
                                        {*label}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                    {move || {
                        form_error()
                            .then(|| {
                                view! {
                                    <p class="m-field__error" id="foretagsform-error">
                                        <CircleAlert size=16 attr:aria-hidden="true" />
                                        {FORM_MISSING}
                                    </p>
                                }
                            })
                    }}
                </div>
                <fieldset
                    class="app-year-question"
                    hidden=move || !question_visible()
                    aria-describedby=move || {
                        if svar_error() { "svar-hint svar-error" } else { "svar-hint" }
                    }
                >
                    <legend class="m-label">
                        {move || match (ready.get(), shown_question()) {
                            (true, Some((text, _))) => text,
                            _ => QUESTION_HEADING,
                        }}
                    </legend>
                    {move || {
                        (!ready.get())
                            .then(|| {
                                view! {
                                    <ul class="app-year-questions m-field__hint">
                                        <li>
                                            "Handelsbolag och kommanditbolag: "
                                            {question("handelsbolag").map(|(text, _)| text)}
                                        </li>
                                        <li>
                                            "Samfällighetsföreningar: "
                                            {question("samfallighetsforening").map(|(text, _)| text)}
                                        </li>
                                        <li>
                                            "Andra juridiska personer: "
                                            {question("annan_juridisk_person").map(|(text, _)| text)}
                                        </li>
                                    </ul>
                                }
                            })
                    }}
                    <div class="app-year-radios">
                        <label class="m-check">
                            <input
                                type="radio"
                                id=SVAR_JA
                                name=SVAR_FIELD
                                value="ja"
                                checked=saved.svar == "ja"
                                autofocus=first == SVAR_JA
                                on:change=move |_| svar.set("ja".to_owned())
                            />
                            "Ja"
                        </label>
                        <label class="m-check">
                            <input
                                type="radio"
                                name=SVAR_FIELD
                                value="nej"
                                checked=saved.svar == "nej"
                                on:change=move |_| svar.set("nej".to_owned())
                            />
                            "Nej"
                        </label>
                    </div>
                    <p class="m-field__hint" id="svar-hint">
                        {move || match (ready.get(), shown_question()) {
                            (true, Some((_, hint))) => hint,
                            _ => "Svarar du ja måste räkenskapsåret vara kalenderår.",
                        }}
                    </p>
                    {move || {
                        svar_error()
                            .then(|| {
                                view! {
                                    <p class="m-field__error" id="svar-error">
                                        <CircleAlert size=16 attr:aria-hidden="true" />
                                        {SVAR_MISSING}
                                    </p>
                                }
                            })
                    }}
                </fieldset>
                <div class="m-field">
                    <label class="m-check">
                        <input
                            type="checkbox"
                            id=FORSTA_FIELD
                            name=FORSTA_FIELD
                            value="ja"
                            checked=saved.forsta
                            aria-describedby="forsta-hint"
                            on:change=move |event| forsta.set(event_target_checked(&event))
                        />
                        "Det här är företagets första räkenskapsår"
                    </label>
                    <p class="m-field__hint" id="forsta-hint">
                        "Kryssa i om företaget startade eller blev bokföringsskyldigt under året. Då får året vara kortare än tolv månader eller upp till arton."
                    </p>
                </div>
                <div class="m-field">
                    <label class="m-label" for=START_FIELD>
                        "Startdatum"
                    </label>
                    <input
                        node_ref=start_input
                        class="m-input m-num"
                        id=START_FIELD
                        name=START_FIELD
                        type="text"
                        inputmode="numeric"
                        autocomplete="off"
                        spellcheck="false"
                        aria-required="true"
                        autofocus=first == START_FIELD
                        aria-invalid=move || start_error().is_some().to_string()
                        aria-describedby=move || {
                            described("start-hint", "start-error", start_error().is_some())
                        }
                        value=saved.start.clone()
                        on:input=on_start
                    />
                    <p class="m-field__hint" id="start-hint">
                        {move || {
                            if forsta.get() {
                                "Dagen då företaget startade, till exempel 2025-07-15."
                            } else {
                                "Första dagen i en månad, till exempel 2026-01-01."
                            }
                        }}
                    </p>
                    {move || {
                        start_error()
                            .map(|error| {
                                view! {
                                    <p class="m-field__error" id="start-error">
                                        <CircleAlert size=16 attr:aria-hidden="true" />
                                        {error.text()}
                                    </p>
                                }
                            })
                    }}
                </div>
                <div class="m-field">
                    <label class="m-label" for=SLUT_FIELD>
                        "Slutdatum"
                    </label>
                    <input
                        node_ref=slut_input
                        class="m-input m-num"
                        id=SLUT_FIELD
                        name=SLUT_FIELD
                        type="text"
                        inputmode="numeric"
                        autocomplete="off"
                        spellcheck="false"
                        aria-required="true"
                        autofocus=first == SLUT_FIELD
                        aria-invalid=move || slut_error().is_some().to_string()
                        aria-describedby=move || {
                            described("slut-hint", "slut-error", slut_error().is_some())
                        }
                        value=saved.slut.clone()
                        on:input=move |_| slut_edited.set(true)
                    />
                    <p class="m-field__hint" id="slut-hint">
                        {move || {
                            if kalenderar() {
                                "Räkenskapsåret måste vara kalenderår och sluta den 31 december."
                            } else if forsta.get() {
                                "Sista dagen i en månad, högst arton månader efter startdatum."
                            } else {
                                "Sista dagen i månaden tolv månader senare."
                            }
                        }}
                    </p>
                    {move || {
                        slut_error()
                            .map(|error| {
                                view! {
                                    <p class="m-field__error" id="slut-error">
                                        <CircleAlert size=16 attr:aria-hidden="true" />
                                        {error.text()}
                                    </p>
                                }
                            })
                    }}
                </div>
                <p class="m-field__hint">
                    "Kontrollera uppgifterna. Datumen och företagsformen går inte att ändra efteråt. Blir något fel tar du bort året och lägger till det på nytt."
                </p>
                {notice_view(notice)}
                <div class="app-org-form__buttons">
                    <button
                        class="m-button m-button--md m-button--primary"
                        type="submit"
                        disabled=move || busy.get()
                    >
                        {move || if busy.get() { ADDING } else { "Lägg till räkenskapsår" }}
                    </button>
                    <a class="m-button m-button--md m-button--ghost" href=back>
                        "Avbryt"
                    </a>
                </div>
            </form>
        </section>
    }
}
