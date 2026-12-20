use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use leptos_meta::Title;
use lucide_leptos::FingerprintPattern;

use super::common::{AuthLayout, FieldError, hydrated, notice_view};
use crate::auth::{
    CodeView, Problem, browser,
    ceremony::{Failure, register},
    check_code, has_account,
    messages::{
        CHECKING, Field, NO_JAVASCRIPT, Notice, Place, UNSUPPORTED, WAITING, field_error,
        problem_notice, registered_notice,
    },
    start_code_passkey, start_new_account,
};

/// Vilket formulär kortet visar (krav W10).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Code,
    /// Koden gäller ett nytt konto.
    NewAccount(CodeView),
    /// Koden gäller en ny passkey för en befintlig användare.
    Passkey(CodeView),
}

impl Step {
    /// Fältet eller knappen som får fokus när steget visas.
    fn first(&self) -> &'static str {
        match self {
            Step::Code => "code",
            Step::NewAccount(_) => "name",
            Step::Passkey(_) => "register",
        }
    }
}

/// `/skapa-konto` (krav W10–W14 och W17).
#[component]
pub fn CreateAccountPage() -> impl IntoView {
    let has_account = Resource::new(|| (), |()| has_account());
    let ready = hydrated();
    let supported = RwSignal::new(true);
    let step = RwSignal::new(Step::Code);
    let code = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let error = RwSignal::new(None::<(Field, &'static str)>);
    let notice = RwSignal::new(None::<Notice>);
    let busy = RwSignal::new(false);

    let check = move |input: String| {
        error.set(None);
        notice.set(None);
        busy.set(true);
        spawn_local(async move {
            match check_code(input).await {
                Ok(view) => {
                    code.set(view.code.clone());
                    step.set(if view.user.is_some() {
                        Step::Passkey(view)
                    } else {
                        Step::NewAccount(view)
                    });
                }
                Err(failed) => show(Problem::of(&failed), step, error, notice),
            }
            busy.set(false);
        });
    };

    Effect::new(move |_| {
        supported.set(browser::supported());
        // Koden i länken från K4 och K5.
        if let Some(from_link) = browser::take_hash() {
            code.set(from_link.clone());
            check(from_link);
        }
    });
    // Fokus flyttas när steget byts, men inte när sidan laddas.
    Effect::new(move |previous: Option<&'static str>| {
        let first = step.with(Step::first);
        if previous.is_some_and(|previous| previous != first) {
            request_animation_frame(move || browser::focus(first));
        }
        first
    });

    let submit_code = move |event: SubmitEvent| {
        event.prevent_default();
        if !busy.get_untracked() {
            check(code.get_untracked());
        }
    };
    let submit_registration = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        notice.set(None);
        busy.set(true);
        let new_account = matches!(step.get_untracked(), Step::NewAccount(_));
        let (input, name, email) = (
            code.get_untracked(),
            name.get_untracked(),
            email.get_untracked(),
        );
        spawn_local(async move {
            let started = if new_account {
                start_new_account(input, name, email).await
            } else {
                start_code_passkey(input).await
            };
            match register(Place::CreateAccount, started).await {
                Ok(registered) => {
                    let text = registered_notice(
                        &registered.passkey_name,
                        registered.new_account,
                        registered.with_code,
                    )
                    .text;
                    browser::leave_notice(browser::REGISTERED, &text);
                    browser::go_to("/konto");
                    return;
                }
                Err(Failure::Field(Field::Code, text)) => {
                    // Koden har gått ut eller använts mellan stegen (krav W12).
                    step.set(Step::Code);
                    error.set(Some((Field::Code, text)));
                }
                Err(Failure::Field(field, text)) => error.set(Some((field, text))),
                Err(Failure::Notice(failed)) => notice.set(Some(failed)),
            }
            busy.set(false);
        });
    };
    let change_code = move |event: leptos::ev::MouseEvent| {
        event.prevent_default();
        error.set(None);
        notice.set(None);
        step.set(Step::Code);
    };

    let field_error_view = move |field: Field, id: &'static str| {
        move || {
            error
                .get()
                .filter(|(failed, _)| *failed == field)
                .map(|(_, text)| view! { <FieldError id text /> })
        }
    };
    let invalid =
        move |field: Field| move || error.get().is_some_and(|(failed, _)| failed == field);
    let described = move |field: Field, hint: &'static str, id: &'static str| {
        move || {
            if invalid(field)() {
                format!("{hint} {id}").trim().to_owned()
            } else {
                hint.to_owned()
            }
        }
    };
    let disabled = move || !ready.get() || !supported.get() || busy.get();
    let state_notices = move || {
        view! {
            <Show when=move || !ready.get()>
                <div class="m-notice" role="status">
                    <span>{NO_JAVASCRIPT}</span>
                </div>
            </Show>
            <Show when=move || ready.get() && !supported.get()>
                <div class="m-notice m-notice--danger" role="alert">
                    <span>{UNSUPPORTED}</span>
                </div>
            </Show>
            {notice_view(notice)}
        }
    };

    let code_step = move || {
        view! {
            <form class="app-auth__form" on:submit=submit_code>
                <Intro
                    heading="Skapa konto"
                    lead="Med en engångskod skapar du ett konto, eller lägger till en passkey till ett konto du redan har."
                />
                <Suspense>
                    {move || Suspend::new(async move {
                        (has_account.await == Ok(false))
                            .then(|| {
                                view! {
                                    <div class="m-notice" role="status">
                                        <span>
                                            "Maya har inget konto ännu. Engångskoden för det första kontot står i terminalen där servern startades."
                                        </span>
                                    </div>
                                }
                            })
                    })}
                </Suspense>
                <div class="m-field">
                    <label class="m-label" for="code">
                        "Engångskod"
                    </label>
                    <input
                        class="m-input"
                        id="code"
                        type="text"
                        autocomplete="off"
                        autocapitalize="characters"
                        spellcheck="false"
                        aria-invalid=move || invalid(Field::Code)().to_string()
                        aria-describedby=described(Field::Code, "code-hint", "code-error")
                        prop:value=move || code.get()
                        on:input=move |event| code.set(event_target_value(&event))
                    />
                    <p class="m-field__hint" id="code-hint">
                        "Tolv tecken. Koden står i terminalen där Maya startades, eller kommer från den som kör Maya."
                    </p>
                    {field_error_view(Field::Code, "code-error")}
                </div>
                {state_notices}
                <button
                    class="m-button m-button--lg m-button--primary m-button--block"
                    type="submit"
                    disabled=move || !ready.get() || busy.get()
                >
                    {move || if busy.get() { CHECKING } else { "Fortsätt" }}
                </button>
            </form>
        }
    };

    let registration_step = move |view: CodeView, new_account: bool| {
        let user = view.user.clone();
        view! {
            <form class="app-auth__form" on:submit=submit_registration>
                {if new_account {
                    view! {
                        <Intro
                            heading="Skapa konto"
                            lead="Kontot skapas med en passkey på den här enheten. Du blir inloggad direkt."
                        />
                    }
                        .into_any()
                } else {
                    view! {
                        <Intro
                            heading="Ny passkey"
                            lead="Passkeyn sparas på den här enheten, och du blir inloggad direkt."
                        />
                    }
                        .into_any()
                }}
                <p class="app-auth__code">
                    "Koden " <span class="m-num">{view.code.clone()}</span> " gäller till "
                    <span class="m-num">{view.expires_at.clone()}</span> ". "
                    <a href="/skapa-konto" on:click=change_code>
                        "Byt kod"
                    </a>
                </p>
                {match user {
                    Some(user) => {
                        view! {
                            <dl class="app-auth__user">
                                <div>
                                    <dt>"Namn"</dt>
                                    <dd>{user.name}</dd>
                                </div>
                                <div>
                                    <dt>"E-postadress"</dt>
                                    <dd>{user.email}</dd>
                                </div>
                            </dl>
                        }
                            .into_any()
                    }
                    None => {
                        view! {
                            <div class="m-field">
                                <label class="m-label" for="name">
                                    "Namn"
                                </label>
                                <input
                                    class="m-input"
                                    id="name"
                                    type="text"
                                    autocomplete="name"
                                    aria-invalid=move || invalid(Field::Name)().to_string()
                                    aria-describedby=described(Field::Name, "", "name-error")
                                    prop:value=move || name.get()
                                    on:input=move |event| name.set(event_target_value(&event))
                                />
                                {field_error_view(Field::Name, "name-error")}
                            </div>
                            <div class="m-field">
                                <label class="m-label" for="email">
                                    "E-postadress"
                                </label>
                                <input
                                    class="m-input"
                                    id="email"
                                    type="email"
                                    autocomplete="email"
                                    aria-invalid=move || invalid(Field::Email)().to_string()
                                    aria-describedby=described(Field::Email, "email-hint", "email-error")
                                    prop:value=move || email.get()
                                    on:input=move |event| email.set(event_target_value(&event))
                                />
                                <p class="m-field__hint" id="email-hint">
                                    "Visas när du väljer passkey. Maya skickar ingen e-post. Adressen går inte att ändra ännu."
                                </p>
                                {field_error_view(Field::Email, "email-error")}
                            </div>
                        }
                            .into_any()
                    }
                }}
                {state_notices}
                <button
                    class="m-button m-button--lg m-button--primary m-button--block"
                    id="register"
                    type="submit"
                    disabled=disabled
                >
                    <FingerprintPattern size=20 attr:aria-hidden="true" />
                    {move || {
                        if busy.get() {
                            WAITING
                        } else if new_account {
                            "Skapa konto med passkey"
                        } else {
                            "Lägg till passkey"
                        }
                    }}
                </button>
            </form>
        }
    };

    view! {
        <Title text="Skapa konto – Maya" />
        <AuthLayout>
            <section class="m-card m-card--form app-auth__card" aria-labelledby="auth-heading">
                {move || match step.get() {
                    Step::Code => code_step().into_any(),
                    Step::NewAccount(view) => registration_step(view, true).into_any(),
                    Step::Passkey(view) => registration_step(view, false).into_any(),
                }}
            </section>
            <p class="app-auth__below">
                "Har du redan en passkey? " <a href="/logga-in">"Logga in"</a>
            </p>
        </AuthLayout>
    }
}

/// Visar ett fel från "Fortsätt" under kodfältet eller i kortet.
fn show(
    problem: Problem,
    step: RwSignal<Step>,
    error: RwSignal<Option<(Field, &'static str)>>,
    notice: RwSignal<Option<Notice>>,
) {
    step.set(Step::Code);
    match field_error(problem) {
        Some(failed) => error.set(Some(failed)),
        None => notice.set(Some(problem_notice(Place::CreateAccount, problem))),
    }
}

/// Rubriken med dubbellinjen och en mening om vad som händer.
#[component]
fn Intro(heading: &'static str, lead: &'static str) -> impl IntoView {
    view! {
        <div class="app-auth__intro">
            <h1 class="m-heading-page" id="auth-heading">
                {heading}
            </h1>
            <div class="m-rule-double" aria-hidden="true"></div>
            <p class="app-auth__lead">{lead}</p>
        </div>
    }
}
