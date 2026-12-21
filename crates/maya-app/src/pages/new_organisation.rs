use leptos::{html::Input, prelude::*};
use leptos_meta::Title;
use leptos_router::hooks::use_navigate;
use lucide_leptos::CircleAlert;

use super::common::notice_view;
use crate::{
    auth::{
        Problem, browser,
        messages::{Notice, UNREACHABLE},
    },
    organisation::{
        FormErrors, NAME_FIELD, NUMBER_FIELD, NumberError, PostedForm, Registration, posted_form,
        register_organisation,
    },
};

/// Svarar servern med ett annat fel än fälten (krav W33).
pub const FAILED: &str = "Företaget gick inte att registrera. Försök igen.";
/// Texten i "Registrera företag" medan servern svarar (krav W33).
pub const REGISTERING: &str = "Registrerar …";

/// Formuläret som skickades utan JavaScript, om sidan är svaret på ett POST. Följer med i
/// datan för hydrering, så att sidan inte tappar felen och värdena när den tas över i
/// webbläsaren (krav W34).
pub fn posted() -> Option<PostedForm> {
    SharedValue::new(posted_form).into_inner()
}

/// `/foretag/nytt` (krav W29).
#[component]
pub fn NewOrganisationPage() -> impl IntoView {
    let posted = posted();
    view! {
        <Title text="Registrera företag – Maya" />
        <h1 class="m-heading-page">"Registrera företag"</h1>
        <div class="m-rule-double" aria-hidden="true"></div>
        <section class="m-card app-org-card" aria-label="Företagets uppgifter">
            <RegistrationForm action="/foretag/nytt" welcome=false posted />
        </section>
    }
}

/// Formuläret för ett nytt företag, på `/foretag/nytt` och i välkomstläget på `/foretag`
/// (krav W28–W34 och W39). Utan JavaScript skickas det som ett vanligt POST till `action`.
#[component]
pub fn RegistrationForm(
    action: &'static str,
    welcome: bool,
    posted: Option<PostedForm>,
) -> impl IntoView {
    let posted = posted.unwrap_or_default();
    let errors = RwSignal::new(posted.errors.clone());
    let notice = RwSignal::new(posted.failed.then(|| Notice::danger(FAILED)));
    let busy = RwSignal::new(false);
    let first = posted.errors.first_field().unwrap_or(NUMBER_FIELD);
    let number_input = NodeRef::<Input>::new();
    let name_input = NodeRef::<Input>::new();
    let navigate = use_navigate();

    // Fokus i första fältet när formuläret visas (krav W28 och W29). `autofocus` gäller bara
    // när sidan laddas, inte när formuläret visas efter ett sidbyte i webbläsaren. Effekter
    // körs bara i webbläsaren, och fokus väntar en frame tills fältet finns i sidan.
    Effect::new(move |_| {
        let input = if first == NAME_FIELD {
            name_input.get()
        } else {
            number_input.get()
        };
        if let Some(input) = input {
            request_animation_frame(move || {
                let _ = input.focus();
            });
        }
    });

    // Med JavaScript skickas formuläret till server function, och felen visas utan att sidan
    // laddas om (krav W31–W33). Före hydreringen finns ingen handler, och formuläret skickas
    // som ett vanligt POST (krav W34).
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let value = |input: NodeRef<Input>| input.get_untracked().map(|input| input.value());
        let (Some(number), Some(name)) = (value(number_input), value(name_input)) else {
            return;
        };
        errors.set(FormErrors::default());
        notice.set(None);
        busy.set(true);
        let navigate = navigate.clone();
        leptos::task::spawn_local(async move {
            match register_organisation(number, name).await {
                Ok(Registration::Registered { id }) => {
                    navigate(&format!("/foretag/{id}"), Default::default());
                    return;
                }
                Ok(Registration::Invalid(invalid)) => {
                    let field = invalid.first_field().unwrap_or(NUMBER_FIELD);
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

    let number_error = move || errors.with(|errors| errors.number.clone());
    let name_error = move || errors.with(|errors| errors.name);
    let described = move |hint: &'static str, error: &'static str, invalid: bool| {
        if invalid {
            format!("{hint} {error}")
        } else {
            hint.to_owned()
        }
    };

    view! {
        <form class="app-org-form" method="post" action=action novalidate on:submit=submit>
            <div class="m-field">
                <label class="m-label" for=NUMBER_FIELD>
                    "Organisationsnummer"
                </label>
                <input
                    node_ref=number_input
                    class="m-input"
                    id=NUMBER_FIELD
                    name=NUMBER_FIELD
                    type="text"
                    inputmode="numeric"
                    autocomplete="off"
                    spellcheck="false"
                    aria-required="true"
                    autofocus=first == NUMBER_FIELD
                    aria-invalid=move || number_error().is_some().to_string()
                    aria-describedby=move || {
                        described(
                            "organisationsnummer-hint",
                            "organisationsnummer-error",
                            number_error().is_some(),
                        )
                    }
                    value=posted.organisationsnummer.clone()
                />
                <p class="m-field__hint" id="organisationsnummer-hint">
                    "Tio siffror, till exempel 556677-8899."
                </p>
                {move || number_error().map(|error| view! { <NumberErrorView error /> })}
            </div>
            <div class="m-field">
                <label class="m-label" for=NAME_FIELD>
                    "Namn"
                </label>
                <input
                    node_ref=name_input
                    class="m-input"
                    id=NAME_FIELD
                    name=NAME_FIELD
                    type="text"
                    autocomplete="organization"
                    spellcheck="false"
                    aria-required="true"
                    autofocus=first == NAME_FIELD
                    aria-invalid=move || name_error().is_some().to_string()
                    aria-describedby=move || {
                        described("namn-hint", "namn-error", name_error().is_some())
                    }
                    value=posted.namn.clone()
                />
                <p class="m-field__hint" id="namn-hint">
                    "Som det står i registreringsbeviset eller stadgarna."
                </p>
                {move || {
                    name_error()
                        .map(|error| {
                            view! {
                                <p class="m-field__error" id="namn-error">
                                    <CircleAlert size=16 attr:aria-hidden="true" />
                                    {error.text()}
                                </p>
                            }
                        })
                }}
            </div>
            <p class="m-field__hint">
                "Kontrollera uppgifterna. Ett registrerat företag går inte att ta bort, och organisationsnumret går inte att ändra. Namnet går inte att ändra än."
            </p>
            {notice_view(notice)}
            <div class=if welcome { "app-org-form__buttons app-org-form__buttons--block" } else { "app-org-form__buttons" }>
                <button
                    class=if welcome {
                        "m-button m-button--lg m-button--primary m-button--block"
                    } else {
                        "m-button m-button--md m-button--primary"
                    }
                    type="submit"
                    disabled=move || busy.get()
                >
                    {move || if busy.get() { REGISTERING } else { "Registrera företag" }}
                </button>
                {(!welcome)
                    .then(|| {
                        view! {
                            <a class="m-button m-button--md m-button--ghost" href="/foretag">
                                "Avbryt"
                            </a>
                        }
                    })}
            </div>
        </form>
    }
}

/// Felet under Organisationsnummer. Ett upptaget nummer har en länk till företaget (krav W32).
#[component]
fn NumberErrorView(error: NumberError) -> impl IntoView {
    let link = match &error {
        NumberError::Taken { id, name } => Some(view! {
            " "
            <a href=format!("/foretag/{id}")>{format!("Öppna {name}")}</a>
        }),
        _ => None,
    };
    view! {
        <p class="m-field__error app-org-form__error" id="organisationsnummer-error">
            <CircleAlert size=16 attr:aria-hidden="true" />
            <span>{error.text()} {link}</span>
        </p>
    }
}
