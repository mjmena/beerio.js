//! The page of a lobby that is still gathering, and the live updates that keep it current.
//!
//! The other half of this module runs in the browser: `followLobby` in `assets/app.js`. The two
//! agree on two events. `lobby` carries new HTML for the live part of the page. `reload` carries
//! the address to go to, because a different page applies now.

use askama::Template;
use axum::response::{
    sse::{Event, KeepAlive, Sse},
    IntoResponse, Response,
};
use futures::{stream, StreamExt};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::Deserialize;
use std::convert::Infallible;

use crate::lobby::{Connection, Gathering, LobbyError, LobbyView, PlayerView};
use crate::shell::{page, Shell, Tab};

/// A name the player typed that was not accepted, and why.
pub struct RejectedName {
    pub name: String,
    pub reason: LobbyError,
}

/// Whom a page was drawn for. The page sends it along when it asks for live updates, which
/// shows whether the parts that are not live are out of date.
#[derive(Clone, Copy, Deserialize)]
pub struct DrawnFor {
    /// Decides whether the form is for joining or for changing a name.
    joined: bool,
}

#[derive(Template)]
#[template(path = "traitor_lobby.html")]
struct LobbyTemplate {
    shell: Shell,
    /// What the name field holds: the player's name, or a rejected attempt.
    name: String,
    notice: Option<String>,
    live: LiveTemplate,
}

/// The part of the page that is replaced on every change.
#[derive(Template)]
#[template(path = "partials/lobby_live.html")]
struct LiveTemplate {
    code: String,
    has_joined: bool,
    is_owner: bool,
    players: Vec<PlayerView>,
    players_needed: usize,
}

impl LiveTemplate {
    fn new(code: String, lobby: Gathering) -> Self {
        Self {
            code,
            has_joined: lobby.your_name.is_some(),
            is_owner: lobby.you_are_owner,
            players: lobby.players,
            players_needed: lobby.players_needed,
        }
    }
}

/// The whole page. A `rejected` name is shown again in the form, with the reason.
pub fn show(code: String, lobby: Gathering, rejected: Option<RejectedName>) -> Response {
    let (name, notice) = match rejected {
        Some(rejected) => (rejected.name, Some(rejected.reason.to_string())),
        None => {
            let kicked = "The owner removed you. You can join again.";
            let notice = lobby.you_were_kicked.then(|| kicked.to_string());
            (lobby.your_name.clone().unwrap_or_default(), notice)
        }
    };
    page(LobbyTemplate {
        shell: Shell::new(Tab::Traitor),
        name,
        notice,
        live: LiveTemplate::new(code, lobby),
    })
}

/// The live updates of a page. Without a `connection` the lobby is gone, and the page is sent
/// to the lobby's address to say so.
pub fn follow(code: String, page: DrawnFor, connection: Option<Connection>) -> Response {
    let Some(connection) = connection else {
        // Not an error status: browsers give up on one without telling the page why.
        let events = stream::iter([Ok::<_, Infallible>(reload(&code))]);
        return Sse::new(events).into_response();
    };
    let views = stream::unfold(connection, |mut connection| async {
        Some((connection.next().await?, connection))
    });
    let events = views.map(move |view| Ok::<_, Infallible>(update(&code, page, view)));
    let sse = Sse::new(events).keep_alive(KeepAlive::default());
    // Tells nginx to pass each change on at once.
    ([("x-accel-buffering", "no")], sse).into_response()
}

fn update(code: &str, page: DrawnFor, view: LobbyView) -> Event {
    match view {
        LobbyView::Gathering(lobby) if lobby.your_name.is_some() == page.joined => {
            let live = LiveTemplate::new(code.to_string(), lobby);
            Event::default().event("lobby").data(live.render().unwrap())
        }
        _ => reload(code),
    }
}

/// Sends the page to the lobby's own address, which shows whatever now applies.
fn reload(code: &str) -> Event {
    // The code may be anything someone typed in the address bar.
    let code = utf8_percent_encode(code, NON_ALPHANUMERIC);
    Event::default().event("reload").data(format!("/traitor/{code}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lobby::{Lobbies, PlayerId};

    const JOINED: DrawnFor = DrawnFor { joined: true };
    const NOT_JOINED: DrawnFor = DrawnFor { joined: false };

    /// The first event sent to a page.
    async fn first_event(response: Response) -> String {
        let mut chunks = response.into_body().into_data_stream();
        String::from_utf8(chunks.next().await.unwrap().unwrap().to_vec()).unwrap()
    }

    async fn followed(lobbies: &Lobbies, code: &str, id: Option<&PlayerId>, page: DrawnFor) -> String {
        let connection = lobbies.connect(code, id).unwrap();
        first_event(follow(code.to_string(), page, Some(connection))).await
    }

    #[tokio::test]
    async fn updates_escape_names() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("<img src=x>").unwrap();
        let event = followed(&lobbies, &code, Some(&ann), JOINED).await;
        assert!(event.contains("event: lobby"));
        assert!(event.contains("img src=x"));
        assert!(!event.contains("<img"));
    }

    #[tokio::test]
    async fn a_page_drawn_for_someone_else_is_sent_to_the_lobby() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        let reload = format!("event: reload\ndata: /traitor/{code}\n\n");
        assert_eq!(followed(&lobbies, &code, Some(&ann), NOT_JOINED).await, reload);
        assert_eq!(followed(&lobbies, &code, None, JOINED).await, reload);
        assert!(followed(&lobbies, &code, None, NOT_JOINED).await.contains("event: lobby"));
    }

    #[tokio::test]
    async fn every_page_is_sent_to_the_lobby_once_the_game_has_started() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        for name in ["Bob", "Cat"] {
            lobbies.join(&code, None, name).unwrap();
        }
        lobbies.start(&code, &ann).unwrap();
        let reload = format!("event: reload\ndata: /traitor/{code}\n\n");
        assert_eq!(followed(&lobbies, &code, Some(&ann), JOINED).await, reload);
        assert_eq!(followed(&lobbies, &code, None, NOT_JOINED).await, reload);
    }

    #[tokio::test]
    async fn a_page_whose_lobby_is_gone_is_sent_to_its_address() {
        // An event cannot hold a line break, which the address must not bring in.
        for (code, address) in [("GONE", "/traitor/GONE"), ("A\r\nB", "/traitor/A%0D%0AB")] {
            let event = first_event(follow(code.to_string(), JOINED, None)).await;
            assert_eq!(event, format!("event: reload\ndata: {address}\n\n"));
        }
    }
}
