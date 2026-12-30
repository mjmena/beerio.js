//! The whole app: missions in, every route out. Starting the server is left to `main`.

use askama::Template;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{Redirect, Response},
    routing::get,
    Router,
};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use tower_http::services::ServeDir;

use crate::model::{Mission, MissionsData};
use crate::shell::{notice, page, Shell, Tab};
use crate::state::AppState;
use crate::traitor;
use crate::view::{self, random_seed, Card, Thumb};

/// Every route, ready to serve, with no lobbies yet. Assets are read from `assets` in the
/// working directory.
pub fn build(missions: MissionsData) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/{seed}", get(seed_redirect))
        .route("/{seed}/coop", get(coop))
        .route("/{seed}/solo", get(solo))
        .route("/{seed}/randomizer", get(randomizer))
        .route("/all_missions", get(all_missions))
        .route("/{seed}/mission/{name}", get(mission_view))
        .merge(traitor::routes())
        .nest_service("/assets", ServeDir::new("assets"))
        .with_state(AppState::new(missions))
}

fn encode(text: &str) -> String {
    utf8_percent_encode(text, NON_ALPHANUMERIC).to_string()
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
    shell: Shell,
    missions: Vec<Card>,
}

async fn solo(State(state): State<AppState>, Path(seed): Path<String>) -> Response {
    let missions = view::wall(
        &state.missions.missions,
        view::draw_solo(&seed, &state.missions),
        &seed,
        &state.missions,
    );
    page(SoloTemplate { shell: Shell::seeded(Tab::Solo, seed), missions })
}

#[derive(Template)]
#[template(path = "coop.html")]
struct CoopTemplate {
    shell: Shell,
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
    page(CoopTemplate { shell: Shell::seeded(Tab::Coop, seed), missions, singles })
}

#[derive(Template)]
#[template(path = "randomizer.html")]
struct RandomizerTemplate {
    shell: Shell,
    walls: Vec<Vec<Thumb>>,
}

async fn randomizer(Path(seed): Path<String>) -> Response {
    let walls = view::loadout_walls(&seed);
    page(RandomizerTemplate { shell: Shell::seeded(Tab::Loadout, seed), walls })
}

#[derive(Template)]
#[template(path = "all_missions.html")]
struct AllMissionsTemplate {
    shell: Shell,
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
    page(AllMissionsTemplate { shell: Shell::seeded(Tab::Everything, seed), sections })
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
        None => notice(StatusCode::NOT_FOUND, Tab::Everything, "No such mission", "It may have been renamed. Look for it under Everything."),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::{header::LOCATION, Request},
    };
    use tower::ServiceExt;

    /// The whole app with a few made-up missions, so editing missions.json breaks no test.
    pub fn app() -> Router {
        let missions = serde_json::json!({
            "missions": [
                { "name": "Fruit", "description": "", "needs_random_item": true },
                { "name": "Kit", "description": "", "needs_random_loadout": true },
                { "name": "Lap", "description": "", "needs_random_number": 4 },
                { "name": "Plain", "description": "" },
            ],
            "coop_granprix": [
                { "name": "Relay", "description": "", "needs_coop_singles": true },
            ],
            "coop_single": [
                { "name": "Hands", "description": "" },
                { "name": "Eyes", "description": "" },
                { "name": "Feet", "description": "" },
            ],
        });
        build(serde_json::from_value(missions).unwrap())
    }

    async fn get(path: &str) -> Response {
        let request = Request::get(path).body(Body::empty()).unwrap();
        app().oneshot(request).await.unwrap()
    }

    async fn body(response: Response) -> String {
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// What each drawn mission shows: its name, then its random extras.
    pub async fn drawn(path: &str) -> Vec<Vec<String>> {
        drawn_on(&body(get(path).await).await)
    }

    pub fn drawn_on(page: &str) -> Vec<Vec<String>> {
        page.split("<article class=\"mission")
            .filter_map(|article| article.strip_prefix(" open drawn"))
            .map(|article| {
                let markers = [
                    "aria-expanded=\"true\">",
                    "<figcaption>",
                    "<p class=\"number\">",
                    "<p class=\"single\"><b>",
                ];
                let mut found: Vec<(usize, String)> = markers
                    .iter()
                    .flat_map(|marker| article.match_indices(marker))
                    .map(|(at, marker)| {
                        let text = &article[at + marker.len()..];
                        (at, text[..text.find('<').unwrap()].to_string())
                    })
                    .collect();
                found.sort();
                found.into_iter().map(|(_, text)| text).collect()
            })
            .collect()
    }

    #[tokio::test]
    async fn every_mission_page_opens() {
        for (path, content) in [
            ("/12/solo", "Fruit"),
            ("/12/coop", "Relay"),
            ("/12/randomizer", "<figcaption>"),
            ("/all_missions", "Co-op single race"),
        ] {
            let response = get(path).await;
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert!(body(response).await.contains(content), "{path}");
        }
    }

    /// Checks the frame of a page: its tab, the class that style.css and app.js go by, and links
    /// that work. Returns the seed in the links. `name` tells failures apart.
    pub async fn check_frame(name: &str, page: &str, tab: &str, class: &str) -> String {
        assert!(page.contains(&format!("<body class=\"{class}\">")), "{name}: {page}");
        let nav = &page[page.find("<nav").unwrap()..page.find("</nav>").unwrap()];
        let after = |marker: &str, end: char| -> Vec<String> {
            nav.split(marker)
                .skip(1)
                .map(|rest| rest[..rest.find(end).unwrap()].to_string())
                .collect()
        };
        assert_eq!(after("aria-current=\"page\">", '<'), [tab], "{name}");

        let links = after("href=\"", '"');
        assert_eq!(links.len(), 5, "{name}");
        for link in &links {
            assert_eq!(get(link).await.status(), StatusCode::OK, "{link} on {name}");
        }
        let seed = links[0].split('/').nth(1).unwrap();
        assert!(!seed.is_empty(), "{name}");
        assert_eq!(links[1..3], [format!("/{seed}/coop"), format!("/{seed}/randomizer")], "{name}");
        seed.to_string()
    }

    /// The lobby, role and closed pages are checked by the whole game in `traitor`.
    #[tokio::test]
    async fn every_page_marks_its_tab_and_links_to_the_others() {
        for (path, tab, class) in [
            ("/a%20b/solo", "Solo", "solo"),
            ("/a%20b/coop", "Co-op", "coop"),
            ("/a%20b/randomizer", "Loadout", "randomizer"),
            ("/a%20b/mission/Kit", "Everything", "all"),
            ("/all_missions", "Everything", "all"),
            ("/12/mission/Nope", "Everything", "all"),
            ("/traitor/create", "Traitor", "traitor"),
            ("/traitor/GONE", "Traitor", "traitor"),
        ] {
            let seed = check_frame(path, &body(get(path).await).await, tab, class).await;
            if path.starts_with("/a%20b/") {
                assert_eq!(seed, "a%20b", "{path}");
            }
        }
    }

    #[tokio::test]
    async fn traitor_alone_is_not_taken_for_a_seed() {
        let response = get("/traitor").await;
        assert!(response.status().is_redirection());
        assert_eq!(response.headers()[LOCATION], "/traitor/create");
    }

    #[tokio::test]
    async fn an_unknown_mission_is_not_found() {
        let response = get("/12/mission/Nope").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(body(response).await.contains("No such mission"));
    }

    #[tokio::test]
    async fn a_grand_prix_mission_brings_its_race() {
        let coop = drawn("/12/coop").await;
        assert_eq!(coop.len(), 2);
        assert_eq!(coop[0], ["Relay"]);
        assert!(["Hands", "Eyes", "Feet"].contains(&coop[1][0].as_str()));

        let opened = drawn("/12/mission/Relay").await;
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0][0], "Relay");
        assert!(opened[0][1].starts_with("For this race: "));
    }

    /// If this fails, links that people have shared now show something else.
    #[tokio::test]
    async fn a_seed_always_draws_the_same() {
        let kit = ["Kit", "Toad", "Sneeker", "Sponge", "Wario Wing"];
        assert_eq!(drawn("/12/solo").await, [&kit[..], &["Lap", "Race 4"]]);
        assert_eq!(drawn("/12/coop").await, [["Relay"], ["Feet"]]);
        assert_eq!(drawn("/12/mission/Fruit").await, [["Fruit", "bullet bill"]]);
        assert_eq!(drawn("/12/mission/Relay").await, [["Relay", "For this race: Feet"]]);

        let randomizer = body(get("/12/randomizer").await).await;
        for part in ["Bowser", "Landship", "Retro Off-Road", "Plane Glider"] {
            assert!(randomizer.contains(&format!("<figcaption>{part}<")), "{part}");
        }
    }
}
