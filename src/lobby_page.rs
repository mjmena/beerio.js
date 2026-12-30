//! The page of a lobby that is still gathering, and the live updates that keep it and the role
//! page current.
//!
//! The other half of this module runs in the browser: `followLobby` in `assets/app.js`. The two
//! agree on three events. `lobby` carries new HTML for the live part of the page. `reload` carries
//! the address to go to, because a different page applies now. `gone` tells a role page that there
//! is nothing left to follow, so players keep their role and mission on screen.

use askama::Template;
use axum::response::{
    sse::{Event, KeepAlive, Sse},
    IntoResponse, Response,
};
use futures::{future::ready, stream, StreamExt};
use serde::Deserialize;
use std::convert::Infallible;

use crate::lobby::{Connection, Gathering, LobbyError, LobbyView, PlayerView};
use crate::shell::{page, Shell, Tab};
use crate::visit::LobbyAddress;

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
    #[serde(default)]
    joined: bool,
    /// The race on a role page. Pages of a lobby that is still gathering have none.
    race: Option<usize>,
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
    address: LobbyAddress,
    has_joined: bool,
    is_owner: bool,
    players: Vec<PlayerView>,
    players_needed: usize,
}

impl LiveTemplate {
    fn new(address: LobbyAddress, lobby: Gathering) -> Self {
        Self {
            address,
            has_joined: lobby.your_name.is_some(),
            is_owner: lobby.you_are_owner,
            players: lobby.players,
            players_needed: lobby.players_needed,
        }
    }
}

/// The whole page. A `rejected` name is shown again in the form, with the reason.
pub fn show(address: LobbyAddress, lobby: Gathering, rejected: Option<RejectedName>) -> Response {
    let kicked = || lobby.you_were_kicked.then(|| "The owner removed you. You can join again.".to_string());
    let (name, notice) = match rejected {
        Some(RejectedName { name, reason }) => {
            // Says more than that they are not in the lobby.
            let kicked = if reason == LobbyError::NotAPlayer { kicked() } else { None };
            (name, kicked.or_else(|| Some(reason.to_string())))
        }
        None => (lobby.your_name.clone().unwrap_or_default(), kicked()),
    };
    page(LobbyTemplate {
        shell: Shell::new(Tab::Traitor),
        name,
        notice,
        live: LiveTemplate::new(address, lobby),
    })
}

/// The live updates of a page. Without a `connection` the lobby is gone, and the page is sent
/// to the lobby's address to say so, unless it shows a role.
pub fn follow(address: LobbyAddress, page: DrawnFor, connection: Option<Connection>) -> Response {
    let Some(connection) = connection else {
        // Not an error status: browsers give up on one without telling the page why.
        let event = match page.race {
            // Browsers ignore events without data.
            Some(_) => Event::default().event("gone").data("gone"),
            None => reload(&address),
        };
        let events = stream::iter([Ok::<_, Infallible>(event)]);
        return Sse::new(events).into_response();
    };
    let views = stream::unfold(connection, |mut connection| async {
        Some((connection.next().await?, connection))
    });
    let events = views.filter_map(move |view| ready(update(&address, page, view).map(Ok::<_, Infallible>)));
    let sse = Sse::new(events).keep_alive(KeepAlive::default());
    // Tells nginx to pass each change on at once.
    ([("x-accel-buffering", "no")], sse).into_response()
}

/// Nothing when the page is still right.
fn update(address: &LobbyAddress, page: DrawnFor, view: LobbyView) -> Option<Event> {
    match view {
        LobbyView::Playing { race, .. } if page.race == Some(race) => None,
        LobbyView::Gathering(lobby)
            if page.race.is_none() && lobby.your_name.is_some() == page.joined =>
        {
            let live = LiveTemplate::new(address.clone(), lobby);
            Some(Event::default().event("lobby").data(live.render().unwrap()))
        }
        _ => Some(reload(address)),
    }
}

/// Sends the page to the lobby's own address, which shows whatever now applies.
fn reload(address: &LobbyAddress) -> Event {
    Event::default().event("reload").data(address.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lobby::{Lobbies, LobbyCode, PlayerId};

    const JOINED: DrawnFor = DrawnFor { joined: true, race: None };
    const NOT_JOINED: DrawnFor = DrawnFor { joined: false, race: None };

    /// The first event sent to a page.
    async fn first_event(response: Response) -> String {
        let mut chunks = response.into_body().into_data_stream();
        String::from_utf8(chunks.next().await.unwrap().unwrap().to_vec()).unwrap()
    }

    async fn followed(
        lobbies: &Lobbies,
        code: &LobbyCode,
        id: Option<&PlayerId>,
        page: DrawnFor,
    ) -> String {
        let connection = lobbies.connect(code, id).unwrap();
        first_event(follow(LobbyAddress { code: code.clone() }, page, Some(connection))).await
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
        lobbies.start(&code, Some(&ann)).unwrap();
        let reload = format!("event: reload\ndata: /traitor/{code}\n\n");
        assert_eq!(followed(&lobbies, &code, Some(&ann), JOINED).await, reload);
        assert_eq!(followed(&lobbies, &code, None, NOT_JOINED).await, reload);
    }

    #[tokio::test]
    async fn a_role_page_is_reloaded_only_when_the_race_changes() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        for name in ["Bob", "Cat"] {
            lobbies.join(&code, None, name).unwrap();
        }
        lobbies.start(&code, Some(&ann)).unwrap();
        let on = |race| DrawnFor { joined: false, race: Some(race) };
        let reload = format!("event: reload\ndata: /traitor/{code}\n\n");

        let connection = lobbies.connect(&code, Some(&ann)).unwrap();
        let mut events = Box::pin(first_event(follow(LobbyAddress { code: code.clone() }, on(1), Some(connection))));
        assert!(futures::poll!(&mut events).is_pending());
        lobbies.go_to_race(&code, Some(&ann), 2).unwrap();
        assert_eq!(events.await, reload);
        // A phone that slept through the change catches up.
        assert_eq!(followed(&lobbies, &code, Some(&ann), on(1)).await, reload);
    }

    #[tokio::test]
    async fn a_role_page_stays_when_the_lobby_is_gone() {
        let address = LobbyAddress { code: "GONE".parse().unwrap() };
        let page = DrawnFor { joined: false, race: Some(2) };
        let event = first_event(follow(address, page, None)).await;
        assert_eq!(event, "event: gone\ndata: gone\n\n");
    }

    #[tokio::test]
    async fn a_page_whose_lobby_is_gone_is_sent_to_its_address() {
        let address = LobbyAddress { code: "GONE".parse().unwrap() };
        let event = first_event(follow(address, JOINED, None)).await;
        assert_eq!(event, "event: reload\ndata: /traitor/GONE\n\n");
    }
}
