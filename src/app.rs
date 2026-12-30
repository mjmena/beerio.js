//! The whole app: missions in, every route out. Starting the server is left to `main`.

use askama::Template;
use axum::{
    extract::{Path, Query, State},
    response::{Redirect, Response},
    routing::get,
    Router,
};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::Deserialize;
use tower_http::services::ServeDir;

use crate::draw::{self, random_seed, Card, Coop, Missions, Race, Sections, Thumb};
use crate::shell::{page, Shell, Tab};
use crate::state::AppState;
use crate::traitor;

/// Every route, ready to serve, with no lobbies yet. Assets are read from `assets` in the
/// working directory.
pub fn build(missions: Missions) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/{seed}", get(seed_redirect))
        .route("/{seed}/coop", get(coop))
        .route("/{seed}/solo", get(solo))
        .route("/{seed}/randomizer", get(randomizer))
        .route("/draw/coop", get(|| fresh_draw("coop")))
        .route("/draw/solo", get(|| fresh_draw("solo")))
        .route("/draw/randomizer", get(|| fresh_draw("randomizer")))
        .route("/all_missions", get(all_missions))
        .merge(traitor::routes())
        .nest_service("/assets", ServeDir::new("assets"))
        .with_state(AppState::new(missions))
}

fn encode(text: &str) -> String {
    utf8_percent_encode(text, NON_ALPHANUMERIC).to_string()
}

#[derive(Template)]
#[template(path = "home.html")]
struct HomeTemplate {
    shell: Shell,
    mission_count: usize,
}

async fn home(State(state): State<AppState>) -> Response {
    page(HomeTemplate { shell: Shell::new(Tab::Home), mission_count: state.missions.count() })
}

/// Where "Draw again" and the home page lead: a page with a new seed.
async fn fresh_draw(page: &str) -> Redirect {
    Redirect::to(&format!("/{}/{page}", random_seed()))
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
    /// Only when the Grand Prix mission brings race missions.
    race: Option<Race>,
}

#[derive(Deserialize)]
struct CoopQuery {
    /// Which race of the Grand Prix: the first, unless this is a number.
    race: Option<String>,
}

async fn coop(
    State(state): State<AppState>,
    Path(seed): Path<String>,
    Query(query): Query<CoopQuery>,
) -> Response {
    let number = query.race.and_then(|race| race.parse().ok()).unwrap_or(1);
    let Coop { grand_prix, race } = state.missions.coop(&seed, number);
    let shell = Shell::seeded(Tab::Coop, seed).at_race(race.as_ref().map(|race| race.number));
    page(CoopTemplate { shell, missions: grand_prix, race })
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::draw::tests::made_up_missions;
    use axum::{
        body::{to_bytes, Body},
        http::{header::LOCATION, Request, StatusCode},
    };
    use tower::ServiceExt;

    /// The whole app with a few made-up missions.
    pub fn app() -> Router {
        build(Missions::new(made_up_missions()).unwrap())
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
            ("/all_missions", "Co-op race"),
        ] {
            let response = get(path).await;
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert!(body(response).await.contains(content), "{path}");
        }
    }

    /// Checks the frame of a page: the mode it marks, which may be none, the class that style.css
    /// and app.js go by, and links that work. Returns the seed in the links. `name` tells failures
    /// apart.
    pub async fn check_frame(name: &str, page: &str, tab: &str, class: &str) -> String {
        assert!(page.contains(&format!("<body class=\"{class}\">")), "{name}: {page}");
        let nav = &page[page.find("<nav").unwrap()..page.find("</nav>").unwrap()];
        let after = |marker: &str, end: char| -> Vec<String> {
            nav.split(marker)
                .skip(1)
                .map(|rest| rest[..rest.find(end).unwrap()].to_string())
                .collect()
        };
        let marked = after("aria-current=\"page\">", '<');
        assert_eq!(marked, if tab.is_empty() { vec![] } else { vec![tab] }, "{name}");

        let links = after("href=\"", '"');
        assert_eq!(links.len(), 5, "{name}");
        for link in &links {
            assert_eq!(get(link).await.status(), StatusCode::OK, "{link} on {name}");
        }
        assert_eq!(links[0], "/", "{name}");
        let seed = links[1].split('/').nth(1).unwrap();
        assert!(!seed.is_empty(), "{name}");
        assert_eq!(links[2].split('?').next().unwrap(), format!("/{seed}/coop"), "{name}");
        assert_eq!(links[3], format!("/{seed}/randomizer"), "{name}");
        seed.to_string()
    }

    /// The lobby, role and closed pages are checked by the whole game in `traitor`.
    #[tokio::test]
    async fn every_page_marks_its_mode_and_links_to_the_others() {
        for (path, tab, class) in [
            ("/a%20b/solo", "Solo", "solo"),
            ("/a%20b/coop", "Co-op", "coop"),
            ("/a%20b/randomizer", "Loadout", "randomizer"),
            ("/all_missions", "", "all"),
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
    async fn the_home_page_leads_everywhere() {
        let home = page_at("/").await;
        assert!(home.contains("<body class=\"home\">"));
        assert!(home.contains("All 8 missions"));
        let main = home.split("<main>").nth(1).unwrap();
        let links: Vec<&str> =
            main.split("href=\"").skip(1).map(|rest| &rest[..rest.find('"').unwrap()]).collect();
        assert_eq!(
            links,
            ["/draw/solo", "/draw/coop", "/draw/randomizer", "/traitor/create", "/all_missions"]
        );
        for link in links {
            let status = get(link).await.status();
            assert!(status.is_success() || status.is_redirection(), "{link}");
        }
    }

    #[tokio::test]
    async fn a_lobby_code_may_be_typed_carelessly() {
        for (query, lobby) in [("ab1c", "AB1C"), ("+aB1c+", "AB1C")] {
            let response = get(&format!("/traitor?code={query}")).await;
            assert!(response.status().is_redirection());
            assert_eq!(response.headers()[LOCATION], format!("/traitor/{lobby}"));
        }
        assert_eq!(get("/traitor?code=+").await.headers()[LOCATION], "/traitor/create");
        for query in ["a%2Fb", "hello!"] {
            let response = get(&format!("/traitor?code={query}")).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{query}");
            assert!(body(response).await.contains("Lobby not found"), "{query}");
        }
    }

    #[tokio::test]
    async fn traitor_alone_is_not_taken_for_a_seed() {
        let response = get("/traitor").await;
        assert!(response.status().is_redirection());
        assert_eq!(response.headers()[LOCATION], "/traitor/create");
    }

    #[tokio::test]
    async fn draw_again_leads_to_a_fresh_seed_on_the_same_page() {
        for kind in ["solo", "coop", "randomizer"] {
            let page = page_at(&format!("/12/{kind}")).await;
            let next = page.split("id=\"draw\" type=\"button\" data-draw=\"").nth(1).unwrap().split('"').next().unwrap();
            let mut links = vec![];
            for _ in 0..2 {
                let response = get(next).await;
                assert!(response.status().is_redirection(), "{next}");
                let link = response.headers()[LOCATION].to_str().unwrap().to_string();
                assert!(link.ends_with(&format!("/{kind}")), "{link}");
                assert_eq!(get(&link).await.status(), StatusCode::OK, "{link}");
                links.push(link);
            }
            assert_ne!(links[0], links[1]);
        }
    }

    /// Only the parts marked secret are hidden before the reveal. The drawn cards are not marked:
    /// app.js closes them, so they look like any other name.
    #[tokio::test]
    async fn the_whole_race_section_is_marked_secret() {
        let page = page_at("/12/coop").await;
        let (before, rest) = page.split_once("<section data-secret>").unwrap();
        let (secret, after) = rest.split_once("</section>").unwrap();
        assert_eq!(drawn_on(secret), ["Feet"]);
        assert!(secret.contains("Race 1 <small>of 4</small>"));
        for shown in [before, after] {
            assert!(!shown.contains("Feet") && !shown.contains("Race 1"), "{shown}");
        }
    }

    #[tokio::test]
    async fn the_button_leads_through_the_races_and_then_to_a_new_grand_prix() {
        let mut races = vec![];
        for number in 1..=4 {
            let page = page_at(&format!("/12/coop?race={number}")).await;
            assert!(page.contains(&format!("Race {number} <small>of 4</small>")));
            let drawn = drawn_on(&page);
            assert_eq!(drawn[0], "Relay");
            assert!(page.contains(&format!("href=\"/12/coop?race={number}\"")));
            races.push(drawn[1].to_string());
            let button = page.split("id=\"draw\"").nth(1).unwrap();
            if number < 4 {
                assert!(button.contains(&format!("data-next=\"?race={}\"", number + 1)));
                assert!(button.contains(">Next race<"));
            } else {
                assert!(!button.contains("data-next"));
                assert!(button.contains(">New Grand Prix<"));
            }
        }
        // There are three to draw from.
        races[..3].sort();
        assert_eq!(races[..3], ["Eyes", "Feet", "Hands"]);
        assert!(page_at("/12/coop?race=x").await.contains("Race 1 <small>"));
    }

    /// Without this, a draw that is still secret could flash up before app.js hides it.
    #[tokio::test]
    async fn the_script_holds_the_first_paint() {
        let page = page_at("/12/solo").await;
        let script = page.split("<script ").find(|tag| tag.starts_with("src=\"/assets/app.js")).unwrap();
        assert!(script[..script.find('>').unwrap()].contains("blocking=\"render\""));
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

        let everything = page_at("/all_missions").await;
        assert!(drawn_on(&everything).is_empty());
        assert!(everything.contains("<p class=\"race\"><b>For this race: "));
        assert!(everything.contains("<figure class=\"item\">"));

        let randomizer = page_at("/12/randomizer").await;
        for part in ["Bowser", "Landship", "Retro Off-Road", "Plane Glider"] {
            assert!(randomizer.contains(&format!("<figcaption>{part}<")), "{part}");
        }
    }
}
