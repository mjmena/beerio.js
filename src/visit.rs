//! A lobby on the web: its addresses, and the cookie that tells who is asking.
//!
//! A player is known by a cookie that is sent to one lobby's addresses only, so someone can be in
//! several lobbies at once. Cookie paths are case-sensitive, so a lobby has one true address, and
//! any other spelling of its code leads there before anything else happens.

use axum::{
    extract::{FromRequestParts, RawPathParams},
    http::{
        header::{COOKIE, SET_COOKIE},
        request::Parts,
        HeaderMap,
    },
    response::{IntoResponse, Redirect, Response},
};
use std::fmt;

use crate::lobby::{LobbyCode, LobbyError, PlayerId, LOBBY_LIFETIME};

const PLAYER_COOKIE: &str = "beerio_player";

/// A request to a lobby. Extracts from any route with a `{code}` in it. The lobby may not exist,
/// and the visitor may not be in it: that is for `Lobbies` to say.
pub struct Visit {
    pub lobby: LobbyAddress,
    /// Who the visitor says they are, if anyone.
    pub visitor: Option<PlayerId>,
}

impl<S: Send + Sync> FromRequestParts<S> for Visit {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        let not_found = || LobbyError::NoSuchLobby.into_response();
        // Fails when an address is not even text.
        let params = RawPathParams::from_request_parts(parts, state).await.map_err(|_| not_found())?;
        let (_, typed) = params.iter().find(|(name, _)| *name == "code").ok_or_else(not_found)?;
        let code: LobbyCode = typed.parse().map_err(LobbyError::into_response)?;
        let lobby = LobbyAddress { code };
        // As the browser sees it, encoding and all, because that decides which cookies it sends.
        let below = parts.uri.path().strip_prefix(&lobby.to_string());
        if !below.is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
            return Err(lobby.redirect().into_response());
        }
        Ok(Self { lobby, visitor: player_id(&parts.headers) })
    }
}

fn player_id(headers: &HeaderMap) -> Option<PlayerId> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(name, _)| *name == PLAYER_COOKIE)
        .map(|(_, id)| id.into())
}

/// Where a lobby is found. Displays as the address of its page, and gives those of everything
/// that can be done there. The routes in `traitor` answer them.
#[derive(Clone)]
pub struct LobbyAddress {
    pub code: LobbyCode,
}

impl LobbyAddress {
    pub fn join(&self) -> String {
        format!("{self}/join")
    }

    pub fn rename(&self) -> String {
        format!("{self}/name")
    }

    pub fn start(&self) -> String {
        format!("{self}/start")
    }

    pub fn kick(&self, seat: &u32) -> String {
        format!("{self}/kick/{seat}")
    }

    /// Moves everyone on from this `race` to the next.
    pub fn race_after(&self, race: &usize) -> String {
        format!("{self}/race/{}", race + 1)
    }

    /// The live updates of a page that was drawn for someone who had `joined`, or had not.
    pub fn live(&self, joined: &bool) -> String {
        format!("{self}/live?joined={joined}")
    }

    /// The live updates of a page that shows a role, drawn while everyone was on this `race`.
    pub fn live_at_race(&self, race: &usize) -> String {
        format!("{self}/live?race={race}")
    }

    pub fn redirect(&self) -> Redirect {
        Redirect::to(&self.to_string())
    }

    /// Sends a new player to the lobby, which will know them from now on.
    pub fn enter(&self, id: &PlayerId) -> Response {
        let cookie = format!(
            "{PLAYER_COOKIE}={}; Path={self}; Max-Age={}; HttpOnly; SameSite=Lax",
            id.as_str(),
            LOBBY_LIFETIME.as_secs()
        );
        ([(SET_COOKIE, cookie)], self.redirect()).into_response()
    }
}

impl fmt::Display for LobbyAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "/traitor/{}", self.code)
    }
}
