//! Routes and pages for Traitor Mode. The rules themselves live in `lobby`, the page of a lobby
//! that is still gathering in `lobby_page`, and addresses and cookies in `visit`.

use askama::Template;
use axum::{
    extract::{Form, Path, Query, State},
    handler::Handler,
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post, MethodRouter},
    Router,
};
use serde::Deserialize;

use crate::draw::{Card, Coop, Race};
use crate::lobby::{LobbyCode, LobbyError, LobbyView};
use crate::lobby_page::{self, DrawnFor, RejectedName};
use crate::shell::{notice, page, Shell, Tab};
use crate::state::AppState;
use crate::visit::{LobbyAddress, Visit};

pub fn routes() -> Router<AppState> {
    Router::new()
        // Otherwise the mission routes would take it for a seed.
        .route("/traitor", get(find))
        .route("/traitor/create", get(setup).post(create))
        .route("/traitor/{code}", get(current_page))
        .route("/traitor/{code}/join", action(join))
        .route("/traitor/{code}/name", action(rename))
        .route("/traitor/{code}/start", action(start))
        .route("/traitor/{code}/kick/{seat}", action(kick))
        .route("/traitor/{code}/race/{number}", action(go_to_race))
        .route("/traitor/{code}/live", get(live))
}

/// Something to do in a lobby. When it is refused, its address stays in the address bar, so opening
/// that must lead somewhere: to the lobby.
fn action<H: Handler<T, AppState>, T: 'static>(handler: H) -> MethodRouter<AppState> {
    post(handler).get(|visit: Visit| async move { visit.lobby.redirect() })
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
    address: LobbyAddress,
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
async fn find(Query(form): Query<CodeForm>) -> Response {
    match form.code.trim() {
        "" => Redirect::to("/traitor/create").into_response(),
        typed => match typed.parse::<LobbyCode>() {
            Ok(code) => LobbyAddress { code }.redirect().into_response(),
            Err(error) => error.into_response(),
        },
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
        Ok((code, id)) => LobbyAddress { code }.enter(&id),
        Err(error) => setup_page(form.name, Some(error.to_string())),
    }
}

async fn join(State(state): State<AppState>, visit: Visit, Form(form): Form<NameForm>) -> Response {
    match state.lobbies.join(&visit.lobby.code, visit.visitor.as_ref(), &form.name) {
        Ok(id) => visit.lobby.enter(&id),
        Err(reason) => render_current(&state, visit, Some(RejectedName { name: form.name, reason })),
    }
}

async fn rename(State(state): State<AppState>, visit: Visit, Form(form): Form<NameForm>) -> Response {
    match state.lobbies.rename(&visit.lobby.code, visit.visitor.as_ref(), &form.name) {
        Ok(()) => visit.lobby.redirect().into_response(),
        Err(reason) => render_current(&state, visit, Some(RejectedName { name: form.name, reason })),
    }
}

async fn start(State(state): State<AppState>, visit: Visit) -> Response {
    no_content(state.lobbies.start(&visit.lobby.code, visit.visitor.as_ref()))
}

async fn kick(
    State(state): State<AppState>,
    visit: Visit,
    Path((_, seat)): Path<(String, u32)>,
) -> Response {
    no_content(state.lobbies.kick(&visit.lobby.code, visit.visitor.as_ref(), seat))
}

async fn go_to_race(
    State(state): State<AppState>,
    visit: Visit,
    Path((_, number)): Path<(String, usize)>,
) -> Response {
    no_content(state.lobbies.go_to_race(&visit.lobby.code, visit.visitor.as_ref(), number))
}

/// The outcome shows up through the live connection, so success says nothing.
fn no_content(result: Result<(), LobbyError>) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error.into_response(),
    }
}

async fn current_page(State(state): State<AppState>, visit: Visit) -> Response {
    render_current(&state, visit, None)
}

async fn live(State(state): State<AppState>, visit: Visit, Query(page): Query<DrawnFor>) -> Response {
    // Only fails when the lobby is gone.
    let connection = state.lobbies.connect(&visit.lobby.code, visit.visitor.as_ref()).ok();
    lobby_page::follow(visit.lobby, page, connection)
}

/// The right page for this person at this moment: lobby, role or closed. Only a gathering lobby
/// has a use for a `rejected` name.
fn render_current(state: &AppState, visit: Visit, rejected: Option<RejectedName>) -> Response {
    let view = match state.lobbies.view(&visit.lobby.code, visit.visitor.as_ref()) {
        Ok(view) => view,
        Err(error) => return error.into_response(),
    };
    match view {
        LobbyView::Gathering(lobby) => lobby_page::show(visit.lobby, lobby, rejected),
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
                address: visit.lobby,
                is_owner,
                missions: grand_prix,
                race,
                lobby_race: number,
            })
        }
        LobbyView::AlreadyStarted => page(ClosedTemplate { shell: Shell::new(Tab::Traitor) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lobby::SHORTEST_RACE;
    use crate::app::tests::{app, check_frame, drawn_on, page_at};
    use axum::{
        body::{to_bytes, Body},
        http::{
            header::{COOKIE, LOCATION, SET_COOKIE},
            Request,
        },
    };
    use tower::ServiceExt;

    struct Browser {
        app: Router,
        /// Each with the path it is for.
        cookies: Vec<(String, String)>,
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
                cookies: vec![],
            }
        }

        async fn send(&mut self, method: &str, path: &str, form: &str) -> Response {
            let mut request = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/x-www-form-urlencoded");
            let address = path.split('?').next().unwrap();
            for (scope, cookie) in &self.cookies {
                if address.strip_prefix(scope).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
                    request = request.header(COOKIE, format!("other=1; {cookie}"));
                }
            }
            let request = request.body(Body::from(form.to_string())).unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            if let Some(cookie) = response.headers().get(SET_COOKIE) {
                let cookie = cookie.to_str().unwrap();
                assert!(cookie.contains("HttpOnly"));
                let scope = cookie.split("; Path=").nth(1).unwrap().split(';').next().unwrap();
                self.cookies.retain(|(path, _)| path != scope);
                self.cookies.push((scope.to_string(), cookie.split(';').next().unwrap().to_string()));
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

    /// Where forms are sent. Players end up at these addresses when something is refused.
    const ACTIONS: [&str; 5] = ["join", "name", "start", "kick/1", "race/2"];

    #[tokio::test]
    async fn visiting_the_address_of_an_action_leads_to_the_lobby() {
        let app = app();
        let mut ann = Browser::new(&app);
        let lobby = ann.create("name=Ann").await;
        for action in ACTIONS {
            let page = ann.page("GET", &format!("{lobby}/{action}"), "").await;
            assert!(page.status.is_redirection(), "{action}: {}", page.status);
            assert_eq!(page.location.as_deref(), Some(lobby.as_str()), "{action}");
        }
    }

    #[tokio::test]
    async fn any_spelling_leads_to_the_lobby() {
        let app = app();
        let mut ann = Browser::new(&app);
        // Until a code has a letter in it, which one of digits alone would not.
        let lobby = loop {
            let lobby = ann.create("name=Ann").await;
            if lobby[9..].contains(char::is_alphabetic) {
                break lobby;
            }
        };
        let typed = lobby.to_lowercase();
        let encoded = format!("/traitor/%{:02X}{}", lobby.as_bytes()[9], &lobby[10..]);
        for path in [typed.clone(), format!("{typed}/join"), format!("{typed}/name"), encoded] {
            let page = ann.page("GET", &path, "").await;
            assert!(page.status.is_redirection(), "{path}: {}", page.status);
            assert_eq!(page.location.as_deref(), Some(lobby.as_str()), "{path}");
        }
        assert!(ann.page("GET", &lobby, "").await.body.contains(r#"value="Ann""#));
    }

    #[tokio::test]
    async fn what_cannot_be_a_lobby_code_is_not_found() {
        let mut ann = Browser::new(&app());
        for code in ["A%0D%0AB", "A%2FB", "ABC", "ABCDE", "%C3%89ABC", "%FF", "GONE"] {
            for path in ["", "/live?joined=true"] {
                if (code, path) == ("GONE", "/live?joined=true") {
                    continue; // The page of a lobby that is gone is told to reload.
                }
                let page = ann.page("GET", &format!("/traitor/{code}{path}"), "").await;
                assert_eq!(page.status, StatusCode::NOT_FOUND, "{code}{path}");
                assert!(page.body.contains("Lobby not found"), "{code}{path}");
            }
            for action in ACTIONS {
                let page = ann.page("POST", &format!("/traitor/{code}/{action}"), "name=Ann").await;
                assert_eq!(page.status, StatusCode::NOT_FOUND, "{code}/{action}");
                assert!(page.body.contains("Lobby not found"), "{code}/{action}");
            }
        }
    }

    /// It makes no difference whether the browser has a cookie the lobby does not know, or none.
    #[tokio::test]
    async fn someone_who_is_not_in_the_lobby_cannot_act_in_it() {
        let app = app();
        let [mut ann, mut kicked, mut newcomer] = [(); 3].map(|_| Browser::new(&app));
        let lobby = ann.create("name=Ann").await;
        kicked.page("POST", &format!("{lobby}/join"), "name=Bob").await;
        ann.page("POST", &format!("{lobby}/kick/1"), "").await;

        for (browser, notice) in [
            (&mut kicked, "The owner removed you. You can join again."),
            (&mut newcomer, "You are not in this lobby"),
        ] {
            // Ann's name is taken, but that is not what is wrong.
            for name in ["Zed", "Ann"] {
                let page = browser.page("POST", &format!("{lobby}/name"), &format!("name={name}")).await;
                assert_eq!(page.status, StatusCode::OK);
                assert!(page.body.contains(&format!(r#"action="{lobby}/join""#)), "{notice}");
                assert!(page.body.contains(&format!(r#"value="{name}""#)), "{notice}");
                assert!(page.body.contains(notice), "{notice}");
            }
            for action in ["start", "kick/0", "race/2"] {
                let page = browser.page("POST", &format!("{lobby}/{action}"), "").await;
                assert_eq!(page.status, StatusCode::FORBIDDEN, "{action}");
                assert!(page.body.contains("You are not in this lobby"), "{action}");
            }
        }
    }

    #[tokio::test]
    async fn one_person_can_be_in_two_lobbies() {
        let app = app();
        let [mut ann, mut bob] = [(); 2].map(|_| Browser::new(&app));
        let own = ann.create("name=Ann").await;
        let other = bob.create("name=Bob").await;
        ann.page("POST", &format!("{other}/join"), "name=Annie").await;
        for (lobby, name) in [(&own, "Ann"), (&other, "Annie")] {
            let page = ann.page("GET", lobby, "").await.body;
            assert!(page.contains(&format!(r#"value="{name}""#)), "{name}");
        }
        ann.page("POST", &format!("{own}/name"), "name=Zed").await;
        assert!(ann.page("GET", &own, "").await.body.contains(r#"value="Zed""#));
        assert!(ann.page("GET", &other, "").await.body.contains(r#"value="Annie""#));
    }
}
