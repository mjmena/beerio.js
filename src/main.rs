use askama::Template;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
    Router,
};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use rand::Rng;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;
use tower_http::services::ServeDir;

mod lobby;
mod model;
mod state;
mod traitor;
mod view;

use model::{Mission, MissionsData};
use state::AppState;
use view::{Card, Thumb};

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
        .merge(traitor::routes())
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
    title: String,
    text: &'static str,
}

fn notice(status: StatusCode, tab: &'static str, title: impl ToString, text: &'static str) -> Response {
    let template = NoticeTemplate { tab, seed: random_seed(), title: title.to_string(), text };
    (status, page(template)).into_response()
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
    let missions = view::wall(
        &state.missions.missions,
        view::draw_solo(&seed, &state.missions),
        &seed,
        &state.missions,
    );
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
        Some(single) => view::wall(&state.missions.coop_single, vec![*single], &seed, &state.missions),
        None => vec![],
    };
    let missions = view::wall(&state.missions.coop_granprix, vec![drawn], &seed, &state.missions);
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
        view::wall(list, drawn.into_iter().collect(), &seed, missions)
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
