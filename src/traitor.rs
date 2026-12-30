//! Routes and pages for Traitor Mode. The rules themselves live in `lobby`, and the page of a
//! lobby that is still gathering in `lobby_page`.

use askama::Template;
use axum::{
    extract::{Form, Path, Query, State},
    http::{
        header::{COOKIE, SET_COOKIE},
        HeaderMap, StatusCode,
    },
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Router,
};
use serde::Deserialize;

use crate::app::encode;
use crate::draw::{Card, Coop, Race};
use crate::lobby::{LobbyError, LobbyView, PlayerId, LOBBY_LIFETIME};
use crate::lobby_page::{self, DrawnFor, RejectedName};
use crate::shell::{notice, page, Shell, Tab};
use crate::state::AppState;

const PLAYER_COOKIE: &str = "beerio_player";

pub fn routes() -> Router<AppState> {
    Router::new()
        // Otherwise the mission routes would take it for a seed.
        .route("/traitor", get(find))
        .route("/traitor/create", get(setup).post(create))
        .route("/traitor/{code}", get(current_page))
        .route("/traitor/{code}/join", get(join_link).post(join))
        .route("/traitor/{code}/name", post(rename))
        .route("/traitor/{code}/start", post(start))
        .route("/traitor/{code}/kick/{seat}", post(kick))
        .route("/traitor/{code}/race/{number}", post(go_to_race))
        .route("/traitor/{code}/live", get(live))
}

#[derive(Template)]
#[template(path = "traitor_setup.html")]
struct SetupTemplate {
    shell: Shell,
    name: String,
    notice: Option<String>,
}

#[derive(Template)]
#[template(path = "traitor_role.html")]
struct RoleTemplate {
    shell: Shell,
    is_traitor: bool,
    player_name: String,
    code: String,
    is_owner: bool,
    missions: Vec<Card>,
    /// Only when the Grand Prix mission brings race missions.
    race: Option<Race>,
    /// The race as the lobby counts it, which is what the live updates are compared with.
    lobby_race: usize,
}

#[derive(Template)]
#[template(path = "traitor_closed.html")]
struct ClosedTemplate {
    shell: Shell,
}

#[derive(Deserialize)]
struct NameForm {
    name: String,
}

impl IntoResponse for LobbyError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::NoSuchLobby => StatusCode::NOT_FOUND,
            Self::NotAPlayer | Self::NotOwner => StatusCode::FORBIDDEN,
            Self::AlreadyStarted
            | Self::NotStarted
            | Self::NotEnoughPlayers
            | Self::NameTaken
            | Self::CannotKickYourself => StatusCode::CONFLICT,
            Self::NameEmpty | Self::NameTooLong => StatusCode::UNPROCESSABLE_ENTITY,
        };
        notice(status, Tab::Traitor, self, "Go back, or open a new lobby under Traitor.")
    }
}

#[derive(Deserialize)]
struct CodeForm {
    #[serde(default)]
    code: String,
}

/// Where the lobby code on the home page is sent.
async fn find(Query(form): Query<CodeForm>) -> Redirect {
    match form.code.trim() {
        "" => Redirect::to("/traitor/create"),
        code => to_lobby(&encode(&code.to_uppercase())),
    }
}

async fn setup() -> Response {
    setup_page(String::new(), None)
}

fn setup_page(name: String, notice: Option<String>) -> Response {
    page(SetupTemplate { shell: Shell::new(Tab::Traitor), name, notice })
}

async fn create(
    State(state): State<AppState>,
    Form(form): Form<NameForm>,
) -> Response {
    match state.lobbies.create(&form.name) {
        Ok((code, id)) => enter_lobby(&code, &id),
        Err(error) => setup_page(form.name, Some(error.to_string())),
    }
}

async fn join_link(Path(code): Path<String>) -> Redirect {
    to_lobby(&code)
}

async fn join(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
    Form(form): Form<NameForm>,
) -> Response {
    let current = player_id(&headers);
    match state.lobbies.join(&code, current.as_ref(), &form.name) {
        Ok(id) => enter_lobby(&code, &id),
        Err(reason) => name_rejected(&state, code, headers, form.name, reason),
    }
}

async fn rename(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
    Form(form): Form<NameForm>,
) -> Response {
    let Some(id) = player_id(&headers) else {
        return LobbyError::NotAPlayer.into_response();
    };
    match state.lobbies.rename(&code, &id, &form.name) {
        Ok(()) => to_lobby(&code).into_response(),
        Err(reason) => name_rejected(&state, code, headers, form.name, reason),
    }
}

async fn start(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(id) = player_id(&headers) else {
        return LobbyError::NotAPlayer.into_response();
    };
    no_content(state.lobbies.start(&code, &id))
}

async fn kick(
    State(state): State<AppState>,
    Path((code, seat)): Path<(String, u32)>,
    headers: HeaderMap,
) -> Response {
    let Some(id) = player_id(&headers) else {
        return LobbyError::NotAPlayer.into_response();
    };
    no_content(state.lobbies.kick(&code, &id, seat))
}

async fn go_to_race(
    State(state): State<AppState>,
    Path((code, number)): Path<(String, usize)>,
    headers: HeaderMap,
) -> Response {
    let Some(id) = player_id(&headers) else {
        return LobbyError::NotAPlayer.into_response();
    };
    no_content(state.lobbies.go_to_race(&code, &id, number))
}

/// The outcome shows up through the live connection, so success says nothing.
fn no_content(result: Result<(), LobbyError>) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error.into_response(),
    }
}

async fn current_page(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    render_current(&state, code, headers, None)
}

async fn live(
    State(state): State<AppState>,
    Path(code): Path<String>,
    Query(page): Query<DrawnFor>,
    headers: HeaderMap,
) -> Response {
    match state.lobbies.connect(&code, player_id(&headers).as_ref()) {
        Ok(connection) => lobby_page::follow(code, page, Some(connection)),
        Err(LobbyError::NoSuchLobby) => lobby_page::follow(code, page, None),
        Err(error) => error.into_response(),
    }
}

/// The right page for this person at this moment: lobby, role or closed.
fn render_current(
    state: &AppState,
    code: String,
    headers: HeaderMap,
    rejected: Option<RejectedName>,
) -> Response {
    let view = match state.lobbies.view(&code, player_id(&headers).as_ref()) {
        Ok(view) => view,
        Err(error) => return error.into_response(),
    };
    match view {
        LobbyView::Gathering(lobby) => lobby_page::show(code, lobby, rejected),
        LobbyView::Playing {
            name,
            is_traitor,
            is_owner,
            seed,
            race: number,
        } => {
            // The same draw as in co-op.
            let Coop { grand_prix, race } = state.missions.coop(&seed, number);
            page(RoleTemplate {
                shell: Shell::seeded(Tab::Traitor, seed).at_race(race.as_ref().map(|r| r.number)),
                is_traitor,
                player_name: name,
                code,
                is_owner,
                missions: grand_prix,
                race,
                lobby_race: number,
            })
        }
        LobbyView::AlreadyStarted => page(ClosedTemplate { shell: Shell::new(Tab::Traitor) }),
    }
}

/// Shows the form again when the name was at fault, else whatever page now applies.
fn name_rejected(
    state: &AppState,
    code: String,
    headers: HeaderMap,
    name: String,
    reason: LobbyError,
) -> Response {
    let rejected = matches!(
        reason,
        LobbyError::NameEmpty | LobbyError::NameTooLong | LobbyError::NameTaken
    )
    .then_some(RejectedName { name, reason });
    render_current(state, code, headers, rejected)
}

fn to_lobby(code: &str) -> Redirect {
    Redirect::to(&format!("/traitor/{code}"))
}

/// Sends a player to the lobby with their identity in a cookie for it alone.
fn enter_lobby(code: &str, id: &PlayerId) -> Response {
    let cookie = format!(
        "{PLAYER_COOKIE}={}; Path=/traitor/{code}; Max-Age={}; HttpOnly; SameSite=Lax",
        id.as_str(),
        LOBBY_LIFETIME.as_secs()
    );
    ([(SET_COOKIE, cookie)], to_lobby(code)).into_response()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lobby::SHORTEST_RACE;
    use crate::app::tests::{app, check_frame, drawn_on, page_at};
    use axum::{
        body::{to_bytes, Body},
        http::{header::LOCATION, Request},
    };
    use tower::ServiceExt;

    struct Browser {
        app: Router,
        cookie: Option<String>,
    }

    struct Page {
        status: StatusCode,
        location: Option<String>,
        body: String,
    }

    impl Browser {
        fn new(app: &Router) -> Self {
            Self {
                app: app.clone(),
                cookie: None,
            }
        }

        async fn send(&mut self, method: &str, path: &str, form: &str) -> Response {
            let mut request = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded");
            if let Some(cookie) = &self.cookie {
                request = request.header(COOKIE, format!("other=1; {cookie}"));
            }
            let request = request.body(Body::from(form.to_string())).unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            if let Some(cookie) = response.headers().get(SET_COOKIE) {
                let cookie = cookie.to_str().unwrap();
                assert!(cookie.contains("HttpOnly"));
                self.cookie = Some(cookie.split(';').next().unwrap().to_string());
            }
            response
        }

        async fn page(&mut self, method: &str, path: &str, form: &str) -> Page {
            let response = self.send(method, path, form).await;
            let location = response.headers().get(LOCATION);
            Page {
                status: response.status(),
                location: location.map(|l| l.to_str().unwrap().to_string()),
                body: String::from_utf8(
                    to_bytes(response.into_body(), usize::MAX).await.unwrap().to_vec(),
                )
                .unwrap(),
            }
        }

        async fn create(&mut self, form: &str) -> String {
            let page = self.page("POST", "/traitor/create", form).await;
            page.location.expect("a redirect to the lobby")
        }
    }

    #[tokio::test]
    async fn a_whole_game() {
        let app = app();
        let [mut ann, mut bob, mut cat, mut dan] = [(); 4].map(|_| Browser::new(&app));
        let lobby = ann.create("name=Ann").await;
        for (browser, name) in [(&mut bob, "Bob"), (&mut cat, "Cat")] {
            let join = format!("{lobby}/join");
            let page = browser.page("POST", &join, &format!("name={name}")).await;
            assert_eq!(page.location.as_deref(), Some(lobby.as_str()));
        }
        let gathering = ann.page("GET", &lobby, "").await;
        check_frame("lobby", &gathering.body, "Traitor", "traitor").await;
        let start = format!("{lobby}/start");
        assert_eq!(dan.page("POST", &start, "").await.status, StatusCode::FORBIDDEN);
        assert_eq!(ann.page("POST", &start, "").await.status, StatusCode::NO_CONTENT);

        let mut traitors = 0;
        for browser in [&mut ann, &mut bob, &mut cat] {
            let page = browser.page("GET", &lobby, "").await;
            assert!(page.body.contains(r#"id="role""#));
            traitors += page.body.matches("<strong>Traitor</strong>").count();
            check_frame("role", &page.body, "Traitor", "traitor").await;
        }
        assert_eq!(traitors, 1);
        let late = dan.page("GET", &lobby, "").await;
        assert!(late.body.contains("already started"));
        assert!(!late.body.contains(r#"id="role""#));
        check_frame("already started", &late.body, "Traitor", "traitor").await;
    }

    /// Every player's Co-op link shows the mission they are playing.
    #[tokio::test]
    async fn role_pages_link_to_the_seed_of_their_mission() {
        let app = app();
        // There are few made-up missions, so a wrong seed could pass one game by luck.
        for _ in 0..10 {
            let mut players = [(); 3].map(|_| Browser::new(&app));
            let lobby = players[0].create("name=Ann").await;
            for (player, name) in players[1..].iter_mut().zip(["Bob", "Cat"]) {
                player.page("POST", &format!("{lobby}/join"), &format!("name={name}")).await;
            }
            players[0].page("POST", &format!("{lobby}/start"), "").await;

            let mut seeds = vec![];
            for player in &mut players {
                let role = player.page("GET", &lobby, "").await.body;
                let seed = check_frame("role", &role, "Traitor", "traitor").await;
                assert!(role.contains("<summary><b>Relay</b>"));
                let coop = page_at(&format!("/{seed}/coop")).await;
                assert_eq!(drawn_on(&role), drawn_on(&coop)[1..]);
                seeds.push(seed);
            }
            assert!(seeds.iter().all(|seed| *seed == seeds[0]), "{seeds:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_owner_leads_everyone_to_the_next_race() {
        let app = app();
        let [mut ann, mut bob, mut cat] = [(); 3].map(|_| Browser::new(&app));
        let lobby = ann.create("name=Ann").await;
        for (browser, name) in [(&mut bob, "Bob"), (&mut cat, "Cat")] {
            browser.page("POST", &format!("{lobby}/join"), &format!("name={name}")).await;
        }
        ann.page("POST", &format!("{lobby}/start"), "").await;
        for number in 1..=4 {
            let next = format!("{lobby}/race/{}", number + 1);
            let owner = ann.page("GET", &lobby, "").await.body;
            assert_eq!(owner.contains(&format!("action=\"{next}\"")), number < 4);
            let role = bob.page("GET", &lobby, "").await.body;
            assert!(role.contains(&format!("Race {number} <small>of 4</small>")));
            assert!(role.contains(&format!("{lobby}/live?race={number}\"")));
            assert!(!role.contains("/race/"));
            // The link to Co-op shows the same race.
            let seed = check_frame("role", &role, "Traitor", "traitor").await;
            let link = format!("/{seed}/coop?race={number}");
            assert!(role.contains(&link));
            assert_eq!(drawn_on(&role), drawn_on(&page_at(&link).await)[1..]);

            if number < 4 {
                assert_eq!(bob.page("POST", &next, "").await.status, StatusCode::FORBIDDEN);
                assert_eq!(ann.page("POST", &next, "").await.status, StatusCode::NO_CONTENT);
                tokio::time::sleep(SHORTEST_RACE).await;
            }
        }

        // Past the last race, which no page offers, the page must still agree with its live updates.
        ann.page("POST", &format!("{lobby}/race/5"), "").await;
        let role = bob.page("GET", &lobby, "").await.body;
        assert!(role.contains("Race 4 <small>of 4</small>"));
        assert!(role.contains(&format!("{lobby}/live?race=5\"")));
    }

    #[tokio::test]
    async fn a_taken_name_shows_the_form_again() {
        let app = app();
        let lobby = Browser::new(&app).create("name=Ann").await;
        let page = Browser::new(&app)
            .page("POST", &format!("{lobby}/join"), "name=ann")
            .await;
        assert_eq!(page.status, StatusCode::OK);
        assert!(page.body.contains("That name is taken"));
        assert!(page.body.contains(r#"value="ann""#));
    }

    #[tokio::test]
    async fn a_too_long_name_shows_the_form_again() {
        let app = app();
        let mut ann = Browser::new(&app);
        let lobby = ann.create("name=Ann").await;
        let name = "a".repeat(21);
        for path in ["/traitor/create", &format!("{lobby}/join"), &format!("{lobby}/name")] {
            // Ann is already in the lobby, so only a newcomer can be refused on joining.
            let mut bob = Browser::new(&app);
            let browser = if path.ends_with("/name") { &mut ann } else { &mut bob };
            let page = browser.page("POST", path, &format!("name={name}")).await;
            assert_eq!(page.status, StatusCode::OK, "{path}");
            assert!(page.body.contains("That name is too long"), "{path}");
            assert!(page.body.contains(&format!(r#"value="{name}""#)), "{path}");
        }
    }

    #[tokio::test]
    async fn a_kicked_player_is_told_and_returned_to_the_form() {
        let app = app();
        let [mut ann, mut bob] = [(); 2].map(|_| Browser::new(&app));
        let lobby = ann.create("name=Ann").await;
        bob.page("POST", &format!("{lobby}/join"), "name=Bob").await;
        let kick_ann = format!("{lobby}/kick/0");
        let kick_bob = format!("{lobby}/kick/1");
        assert!(ann.page("GET", &lobby, "").await.body.contains(&kick_bob));
        assert!(!bob.page("GET", &lobby, "").await.body.contains("/kick/"));
        let refused = bob.page("POST", &kick_ann, "").await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
        ann.page("POST", &kick_bob, "").await;
        let page = bob.page("GET", &lobby, "").await;
        assert!(page.body.contains("The owner removed you"));
        assert!(page.body.contains("/join"));
    }

    /// Following the address on the page brings the same live part that the page already shows.
    #[tokio::test]
    async fn a_page_follows_its_own_lobby() {
        let app = app();
        let [mut ann, mut bob] = [(); 2].map(|_| Browser::new(&app));
        let lobby = ann.create("name=Ann").await;
        for browser in [&mut ann, &mut bob] {
            let page = browser.page("GET", &lobby, "").await.body;
            let live = page.split("data-src=\"").nth(1).unwrap().split('"').next().unwrap();
            let response = browser.send("GET", live, "").await;
            let chunk = futures::StreamExt::next(&mut response.into_body().into_data_stream())
                .await
                .unwrap()
                .unwrap();
            let event = String::from_utf8(chunk.to_vec()).unwrap();
            let html = event.strip_prefix("event: lobby\n").expect(&event).trim_end();
            let html: Vec<_> = html.lines().map(|l| l.strip_prefix("data: ").unwrap_or("")).collect();
            assert!(page.contains(html.join("\n").trim()), "{event}\n{page}");
        }
    }

    #[tokio::test]
    async fn a_page_whose_lobby_is_gone_is_told_to_reload() {
        let mut ann = Browser::new(&app());
        let live = ann.page("GET", "/traitor/GONE/live?joined=true", "").await;
        assert_eq!(live.status, StatusCode::OK);
        assert_eq!(live.body, "event: reload\ndata: /traitor/GONE\n\n");
        let page = ann.page("GET", "/traitor/GONE", "").await;
        assert_eq!(page.status, StatusCode::NOT_FOUND);
        assert!(page.body.contains("Lobby not found"));
    }
}
