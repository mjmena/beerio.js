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

use crate::draw::{self, random_seed, Card, Coop, Missions, Sections, Thumb};
use crate::model::MissionsData;
use crate::shell::{notice, page, Shell, Tab};
use crate::state::AppState;
use crate::traitor;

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
        .with_state(AppState::new(Missions::new(missions)))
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
    let missions = state.missions.solo(&seed);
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
    let Coop { grand_prix, singles } = state.missions.coop(&seed);
    page(CoopTemplate { shell: Shell::seeded(Tab::Coop, seed), missions: grand_prix, singles })
}

#[derive(Template)]
#[template(path = "randomizer.html")]
struct RandomizerTemplate {
    shell: Shell,
    walls: Vec<Vec<Thumb>>,
}

async fn randomizer(Path(seed): Path<String>) -> Response {
    let walls = draw::loadout_walls(&seed);
    page(RandomizerTemplate { shell: Shell::seeded(Tab::Loadout, seed), walls })
}

#[derive(Template)]
#[template(path = "all_missions.html")]
struct AllMissionsTemplate {
    shell: Shell,
    sections: Sections,
}

async fn all_missions(State(state): State<AppState>) -> Response {
    let seed = random_seed();
    let sections = state.missions.everything(&seed);
    page(AllMissionsTemplate { shell: Shell::seeded(Tab::Everything, seed), sections })
}

async fn mission_view(
    State(state): State<AppState>,
    Path((seed, name)): Path<(String, String)>,
) -> Response {
    match state.missions.opened(&seed, &name) {
        Some(sections) => page(AllMissionsTemplate { shell: Shell::seeded(Tab::Everything, seed), sections }),
        None => notice(StatusCode::NOT_FOUND, Tab::Everything, "No such mission", "It may have been renamed. Look for it under Everything."),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::draw::tests::made_up_missions;
    use axum::{
        body::{to_bytes, Body},
        http::{header::LOCATION, Request},
    };
    use tower::ServiceExt;

    /// The whole app with a few made-up missions.
    pub fn app() -> Router {
        build(made_up_missions())
    }

    async fn get(path: &str) -> Response {
        let request = Request::get(path).body(Body::empty()).unwrap();
        app().oneshot(request).await.unwrap()
    }

    async fn body(response: Response) -> String {
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// The names of the missions a page shows as drawn.
    pub fn drawn_on(page: &str) -> Vec<&str> {
        page.split("<article class=\"mission open drawn\">")
            .skip(1)
            .map(|article| {
                let name = article.split("aria-expanded=\"true\">").nth(1).unwrap();
                &name[..name.find('<').unwrap()]
            })
            .collect()
    }

    pub async fn page_at(path: &str) -> String {
        body(get(path).await).await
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

    /// What a seed draws is tested in `draw`. This checks that the pages show it.
    #[tokio::test]
    async fn pages_show_the_draw_with_its_extras() {
        let solo = page_at("/12/solo").await;
        assert_eq!(drawn_on(&solo), ["Kit", "Lap"]);
        for part in ["Toad", "Sneeker", "Sponge", "Wario Wing"] {
            assert!(solo.contains(&format!("<figcaption>{part}<")), "{part}");
        }
        assert!(solo.contains("<p class=\"number\">Race 4<"));

        assert_eq!(drawn_on(&page_at("/12/coop").await), ["Relay", "Feet"]);

        let fruit = page_at("/12/mission/Fruit").await;
        assert_eq!(drawn_on(&fruit), ["Fruit"]);
        assert!(fruit.contains("<figcaption>bullet bill<"));

        let relay = page_at("/12/mission/Relay").await;
        assert_eq!(drawn_on(&relay), ["Relay"]);
        assert!(relay.contains("<p class=\"single\"><b>For this race: Feet<"));

        let randomizer = page_at("/12/randomizer").await;
        for part in ["Bowser", "Landship", "Retro Off-Road", "Plane Glider"] {
            assert!(randomizer.contains(&format!("<figcaption>{part}<")), "{part}");
        }
    }
}
