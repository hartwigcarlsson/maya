//! Clienten för sidornas server functions. Svarar servern 401 har sessionen tagit slut, och
//! webbläsaren går till `/logga-in?next=<aktuell sökväg>` (krav W18).

use std::future::Future;

use leptos::server_fn::{
    client::{Client, browser::BrowserClient},
    error::FromServerFnError,
};

/// Nyckeln i `sessionStorage` för meddelandet "Du har loggats ut …" på `/logga-in`.
pub const SIGNED_OUT: &str = "maya-utloggad";

/// `BrowserClient` med hantering av 401.
pub struct AuthClient;

impl<Error, InputStreamError, OutputStreamError> Client<Error, InputStreamError, OutputStreamError>
    for AuthClient
where
    Error: FromServerFnError,
    InputStreamError: FromServerFnError,
    OutputStreamError: FromServerFnError,
{
    type Request = <BrowserClient as Client<Error, InputStreamError, OutputStreamError>>::Request;
    type Response = <BrowserClient as Client<Error, InputStreamError, OutputStreamError>>::Response;

    fn send(request: Self::Request) -> impl Future<Output = Result<Self::Response, Error>> + Send {
        let sent =
            <BrowserClient as Client<Error, InputStreamError, OutputStreamError>>::send(request);
        async move {
            let response = sent.await?;
            #[cfg(feature = "hydrate")]
            if leptos::server_fn::response::ClientRes::<Error>::status(&response) == 401 {
                signed_out();
            }
            Ok(response)
        }
    }

    fn open_websocket(
        path: &str,
    ) -> impl Future<
        Output = Result<
            (
                impl futures::Stream<Item = Result<bytes::Bytes, bytes::Bytes>> + Send + 'static,
                impl futures::Sink<bytes::Bytes> + Send + 'static,
            ),
            Error,
        >,
    > + Send {
        <BrowserClient as Client<Error, InputStreamError, OutputStreamError>>::open_websocket(path)
    }

    fn spawn(future: impl Future<Output = ()> + Send + 'static) {
        <BrowserClient as Client<Error, InputStreamError, OutputStreamError>>::spawn(future);
    }
}

#[cfg(feature = "hydrate")]
fn signed_out() {
    use super::browser;

    let next: String = js_sys::encode_uri_component(&browser::current_path()).into();
    browser::leave_notice(SIGNED_OUT, "1");
    browser::go_to(&format!("/logga-in?next={next}"));
}
