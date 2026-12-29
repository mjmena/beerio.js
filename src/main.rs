use askama::Template;
use axum::{
    extract::{Form, Path, Query, State},
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Redirect, Response,
    },
    routing::{get, post},
    Router,
};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use rand::Rng;
use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::convert::Infallible;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use tower_http::services::ServeDir;

mod model;
mod state;
mod view;

use model::{Mission, MissionsData};
use state::{AppState, Lobby, LobbyEvent, LobbyStatus, Player};
use view::{Card, Thumb};

/// How long a player may be gone (reload, locked phone) before leaving the lobby.
const LEAVE_GRACE: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let state = AppState::new().expect("Failed to load missions");

    let app = Router::new()
        .route("/", get(root))
        .route("/{seed}", get(seed_redirect))
        .route("/{seed}/coop", get(coop))
        .route("/{seed}/solo", get(solo))
        .route("/{seed}/randomizer", get(randomizer))
        .route("/all_missions", get(all_missions))
        .route("/{seed}/mission/{name}", get(mission_view))
        .route("/traitor/create", get(traitor_setup).post(traitor_create))
        .route("/traitor/{room_id}/join", get(traitor_join_view).post(traitor_join_action))
        .route("/traitor/{room_id}", get(traitor_lobby_view))
        .route("/traitor/{room_id}/sse", get(traitor_lobby_sse))
        .route("/traitor/{room_id}/start", post(traitor_start))
        .route("/traitor/{room_id}/name/{old_name}", post(traitor_change_name_action))
        .route("/traitor/{room_id}/role", get(traitor_role_view))
        .nest_service("/assets", ServeDir::new("assets"))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    println!("Listening on http://0.0.0.0:3000");
    axum::serve(listener, app).await.unwrap();
}

/// Goes in the stylesheet and script URLs. Files in the Nix store all carry the same
/// modification time, so without it browsers would keep old copies after a deploy.
fn asset_version() -> &'static str {
    static VERSION: LazyLock<String> = LazyLock::new(|| {
        let mut hasher = DefaultHasher::new();
        include_str!("../assets/style.css").hash(&mut hasher);
        include_str!("../assets/app.js").hash(&mut hasher);
        format!("{:x}", hasher.finish())
    });
    &VERSION
}

fn random_seed() -> String {
    rand::thread_rng().gen::<u32>().to_string()
}

fn encode(text: &str) -> String {
    utf8_percent_encode(text, NON_ALPHANUMERIC).to_string()
}

fn page(template: impl Template) -> Response {
    Html(template.render().unwrap()).into_response()
}

#[derive(Template)]
#[template(path = "notice.html")]
struct NoticeTemplate {
    tab: &'static str,
    seed: String,
    title: &'static str,
    text: &'static str,
}

fn notice(status: StatusCode, tab: &'static str, title: &'static str, text: &'static str) -> Response {
    (status, page(NoticeTemplate { tab, seed: random_seed(), title, text })).into_response()
}

fn lobby_not_found() -> Response {
    notice(StatusCode::NOT_FOUND, "traitor", "No such lobby", "It may have closed. Open a new one and share its link.")
}

async fn root() -> Redirect {
    Redirect::to(&format!("/{}/solo", random_seed()))
}

async fn seed_redirect(Path(seed): Path<String>) -> Redirect {
    Redirect::to(&format!("/{}/solo", encode(&seed)))
}

// --- Missions ---

#[derive(Template)]
#[template(path = "solo.html")]
struct SoloTemplate {
    tab: &'static str,
    seed: String,
    missions: Vec<Card>,
}

async fn solo(State(state): State<AppState>, Path(seed): Path<String>) -> Response {
    let missions = view::wall(&state.missions.missions, view::draw_solo(&seed, &state.missions));
    page(SoloTemplate { tab: "solo", seed, missions })
}

#[derive(Template)]
#[template(path = "coop.html")]
struct CoopTemplate {
    tab: &'static str,
    seed: String,
    missions: Vec<Card>,
    /// Empty unless the Grand Prix mission comes with a single race one.
    singles: Vec<Card>,
}

async fn coop(State(state): State<AppState>, Path(seed): Path<String>) -> Response {
    let mut drawn = view::draw_coop(&seed, &state.missions);
    let singles = match drawn.nested.take() {
        Some(single) => view::wall(&state.missions.coop_single, vec![*single]),
        None => vec![],
    };
    let missions = view::wall(&state.missions.coop_granprix, vec![drawn]);
    page(CoopTemplate { tab: "coop", seed, missions, singles })
}

#[derive(Template)]
#[template(path = "randomizer.html")]
struct RandomizerTemplate {
    tab: &'static str,
    seed: String,
    walls: Vec<Vec<Thumb>>,
}

async fn randomizer(Path(seed): Path<String>) -> Response {
    let walls = view::loadout_walls(&seed);
    page(RandomizerTemplate { tab: "randomizer", seed, walls })
}

#[derive(Template)]
#[template(path = "all_missions.html")]
struct AllMissionsTemplate {
    tab: &'static str,
    seed: String,
    sections: Vec<(&'static str, Vec<Card>)>,
}

/// Every mission in the game, optionally with one of them open.
fn everything(seed: String, missions: &MissionsData, open: Option<&Mission>) -> Response {
    let wall = |list: &[Mission]| {
        let drawn = open.map(|m| Card::drawn(m, &mut view::seeded_rng(&seed), missions));
        view::wall(list, drawn.into_iter().collect())
    };
    let sections = vec![
        ("Solo", wall(&missions.missions)),
        ("Co-op Grand Prix", wall(&missions.coop_granprix)),
        ("Co-op single race", wall(&missions.coop_single)),
    ];
    page(AllMissionsTemplate { tab: "all", seed, sections })
}

async fn all_missions(State(state): State<AppState>) -> Response {
    everything(random_seed(), &state.missions, None)
}

async fn mission_view(
    State(state): State<AppState>,
    Path((seed, name)): Path<(String, String)>,
) -> Response {
    let data = &state.missions;
    let mission = data.missions.iter()
        .chain(&data.coop_granprix)
        .chain(&data.coop_single)
        .find(|m| m.name.eq_ignore_ascii_case(&name));
    match mission {
        Some(mission) => everything(seed, data, Some(mission)),
        None => notice(StatusCode::NOT_FOUND, "all", "No such mission", "It may have been renamed. Look for it under Everything."),
    }
}

// --- Traitor mode ---

#[derive(Template)]
#[template(path = "traitor_setup.html")]
struct TraitorSetupTemplate {
    tab: &'static str,
    seed: String,
}

async fn traitor_setup() -> Response {
    page(TraitorSetupTemplate { tab: "traitor", seed: random_seed() })
}

async fn traitor_create(State(state): State<AppState>) -> Redirect {
    // Use a short random string for room ID
    let room_id: String = rand::thread_rng()
        .sample_iter(&rand::distributions::Alphanumeric)
        .take(4)
        .map(char::from)
        .collect::<String>()
        .to_uppercase();

    let (tx, _rx) = broadcast::channel(100);
    let lobby = Lobby {
        players: Vec::new(),
        status: LobbyStatus::Waiting,
        seed: random_seed(),
        tx,
    };
    state.lobbies.write().unwrap().insert(room_id.clone(), lobby);

    Redirect::to(&format!("/traitor/{}", room_id))
}

fn lobby_url(room_id: &str, player: &str) -> String {
    format!("/traitor/{}?player={}", encode(room_id), encode(player))
}

fn role_url(room_id: &str, player: &str) -> String {
    format!("/traitor/{}/role?player={}", encode(room_id), encode(player))
}

#[derive(Deserialize)]
struct NameForm {
    name: String,
}

async fn traitor_join_view(Path(room_id): Path<String>) -> Redirect {
    Redirect::to(&format!("/traitor/{}", encode(&room_id)))
}

async fn traitor_join_action(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Form(form): Form<NameForm>,
) -> Response {
    let mut lobbies = state.lobbies.write().unwrap();
    let Some(lobby) = lobbies.get_mut(&room_id) else {
        return lobby_not_found();
    };
    let wanted = form.name.trim();
    if wanted.is_empty() || lobby.status != LobbyStatus::Waiting {
        // The lobby page explains why.
        return Redirect::to(&format!("/traitor/{}", encode(&room_id))).into_response();
    }
    let name = lobby.free_name(wanted);
    lobby.players.push(Player::new(name.clone()));
    lobby.announce_players();
    // The name in the URL is what identifies this browser. Weak, but fine for a casual game.
    Redirect::to(&lobby_url(&room_id, &name)).into_response()
}

#[derive(Template)]
#[template(path = "traitor_lobby.html")]
struct TraitorLobbyTemplate {
    tab: &'static str,
    seed: String,
    room_id: String,
    player_name: String,
    players: Vec<String>,
    started: bool,
}

#[derive(Deserialize)]
struct LobbyQuery {
    #[serde(default)]
    player: String,
}

async fn traitor_lobby_view(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Query(LobbyQuery { player }): Query<LobbyQuery>,
) -> Response {
    let mut lobbies = state.lobbies.write().unwrap();
    let Some(lobby) = lobbies.get_mut(&room_id) else {
        return lobby_not_found();
    };
    let started = lobby.status == LobbyStatus::Started;
    if !player.is_empty() {
        if started {
            return Redirect::to(&role_url(&room_id, &player)).into_response();
        }
        rejoin(lobby, &player);
    }
    page(TraitorLobbyTemplate {
        tab: "traitor",
        seed: random_seed(),
        room_id,
        player_name: player,
        players: lobby.names(),
        started,
    })
}

/// Put a player back who was dropped while their phone was away.
fn rejoin(lobby: &mut Lobby, name: &str) {
    if lobby.player_mut(name).is_none() {
        lobby.players.push(Player::new(name.to_string()));
        lobby.announce_players();
    }
}

/// Held by a player's event stream; dropped when they disconnect.
struct PlayerLeaveGuard {
    state: AppState,
    room_id: String,
    player_name: String,
}

impl Drop for PlayerLeaveGuard {
    fn drop(&mut self) {
        let state = self.state.clone();
        let room_id = std::mem::take(&mut self.room_id);
        let name = std::mem::take(&mut self.player_name);

        // Drop is sync and may run while the lobbies are locked, so clean up in a task.
        tokio::spawn(async move {
            if let Some(player) = state.lobbies.write().unwrap().get_mut(&room_id).and_then(|l| l.player_mut(&name)) {
                player.connections = player.connections.saturating_sub(1);
            }
            tokio::time::sleep(LEAVE_GRACE).await;
            let mut lobbies = state.lobbies.write().unwrap();
            let Some(lobby) = lobbies.get_mut(&room_id) else { return };
            // Once the game is on, everyone keeps their role whatever their phone does.
            if lobby.status == LobbyStatus::Waiting
                && lobby.player_mut(&name).is_some_and(|p| p.connections == 0)
            {
                lobby.players.retain(|p| p.name != name);
                lobby.announce_players();
            }
        });
    }
}

fn to_sse(event: LobbyEvent) -> Event {
    match event {
        LobbyEvent::Players(names) => Event::default().event("players").json_data(names).unwrap(),
        LobbyEvent::GameStarted => Event::default().event("game_start").data("started"),
    }
}

async fn traitor_lobby_sse(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Query(LobbyQuery { player }): Query<LobbyQuery>,
) -> Response {
    let mut lobbies = state.lobbies.write().unwrap();
    let Some(lobby) = lobbies.get_mut(&room_id) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let guard = if player.is_empty() {
        None
    } else {
        if lobby.status == LobbyStatus::Waiting {
            rejoin(lobby, &player);
        }
        if let Some(p) = lobby.player_mut(&player) {
            p.connections += 1;
        }
        Some(PlayerLeaveGuard { state: state.clone(), room_id: room_id.clone(), player_name: player })
    };

    // Start with where things stand now, for anyone who was away.
    let mut current = vec![LobbyEvent::Players(lobby.names())];
    if lobby.status == LobbyStatus::Started {
        current.push(LobbyEvent::GameStarted);
    }
    let updates = BroadcastStream::new(lobby.tx.subscribe()).filter_map(|event| event.ok());
    let stream = tokio_stream::iter(current).chain(updates).map(move |event| {
        let _connected = &guard;
        Ok::<Event, Infallible>(to_sse(event))
    });

    // Tell nginx to pass events on right away.
    ([("x-accel-buffering", "no")], Sse::new(stream).keep_alive(KeepAlive::default())).into_response()
}

async fn traitor_start(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Query(LobbyQuery { player }): Query<LobbyQuery>,
) -> Response {
    let mut lobbies = state.lobbies.write().unwrap();
    let Some(lobby) = lobbies.get_mut(&room_id) else {
        return lobby_not_found();
    };
    if lobby.status == LobbyStatus::Waiting {
        if lobby.players.is_empty() {
            return Redirect::to(&format!("/traitor/{}", encode(&room_id))).into_response();
        }
        let traitor = rand::thread_rng().gen_range(0..lobby.players.len());
        lobby.players[traitor].is_traitor = true;
        lobby.status = LobbyStatus::Started;
        let _ = lobby.tx.send(LobbyEvent::GameStarted);
    }
    Redirect::to(&role_url(&room_id, &player)).into_response()
}

async fn traitor_change_name_action(
    State(state): State<AppState>,
    Path((room_id, old_name)): Path<(String, String)>,
    Form(form): Form<NameForm>,
) -> Response {
    let mut lobbies = state.lobbies.write().unwrap();
    let Some(lobby) = lobbies.get_mut(&room_id) else {
        return lobby_not_found();
    };
    let wanted = form.name.trim();
    let mut name = old_name.clone();
    if !wanted.is_empty() && wanted != old_name && lobby.status == LobbyStatus::Waiting {
        let free = lobby.free_name(wanted);
        if let Some(player) = lobby.player_mut(&old_name) {
            player.name = free.clone();
            // The page reconnects under the new name.
            player.connections = 0;
            name = free;
            lobby.announce_players();
        }
    }
    Redirect::to(&lobby_url(&room_id, &name)).into_response()
}

#[derive(Template)]
#[template(path = "traitor_role.html")]
struct TraitorRoleTemplate {
    tab: &'static str,
    seed: String,
    is_traitor: bool,
    player_name: String,
    others: Vec<String>,
    missions: Vec<Card>,
}

async fn traitor_role_view(
    State(state): State<AppState>,
    Path(room_id): Path<String>,
    Query(LobbyQuery { player }): Query<LobbyQuery>,
) -> Response {
    let lobbies = state.lobbies.read().unwrap();
    let Some(lobby) = lobbies.get(&room_id) else {
        return lobby_not_found();
    };
    if lobby.status == LobbyStatus::Waiting {
        return Redirect::to(&lobby_url(&room_id, &player)).into_response();
    }
    let Some(me) = lobby.players.iter().find(|p| p.name == player) else {
        return notice(StatusCode::FORBIDDEN, "traitor", "You’re not in this game", "It started without you. Join the next one.");
    };

    // Traitor mode plays the co-op missions.
    let mut mission = view::draw_coop(&lobby.seed, &state.missions);
    let nested = mission.nested.take();
    page(TraitorRoleTemplate {
        tab: "traitor",
        seed: lobby.seed.clone(),
        is_traitor: me.is_traitor,
        player_name: me.name.clone(),
        others: lobby.names().into_iter().filter(|n| *n != me.name).collect(),
        missions: std::iter::once(mission).chain(nested.map(|n| *n)).collect(),
    })
}
