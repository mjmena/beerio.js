//! PROTOTYPE, throwaway: how should players get around, and should there be a home page?
//!
//! Three navigation models next to the current one, on every existing page, switchable via
//! `?variant=` (now, A, B, C). A won; A1, A2 and A3 replace its back arrow on the pages
//! behind the home page. A cookie carries the choice across links. Debug builds only.

use askama::Template;
use axum::{
    extract::{Request, State},
    http::header::{COOKIE, SET_COOKIE},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};

use crate::draw::{random_seed, Card};
use crate::shell::{page, Shell, Tab};
use crate::state::AppState;

tokio::task_local! {
    static VARIANT: &'static str;
}

/// The variant of the page being rendered. Empty when the prototype is not in use.
pub fn variant() -> &'static str {
    VARIANT.try_with(|v| *v).unwrap_or("")
}

fn known(key: &str) -> Option<&'static str> {
    ["now", "A", "A1", "A2", "A3", "B", "C"].into_iter().find(|k| *k == key)
}

pub async fn layer(request: Request, next: Next) -> Response {
    if !cfg!(debug_assertions) {
        return next.run(request).await;
    }
    let asked = request
        .uri()
        .query()
        .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("variant=")))
        .and_then(known);
    let kept = request
        .headers()
        .get(COOKIE)
        .and_then(|c| c.to_str().ok())
        .and_then(|c| c.split("; ").find_map(|p| p.strip_prefix("proto_nav=")))
        .and_then(known);
    let mut response = VARIANT.scope(asked.or(kept).unwrap_or(""), next.run(request)).await;
    if let Some(key) = asked {
        let cookie = format!("proto_nav={key}; Path=/; SameSite=Lax");
        response.headers_mut().append(SET_COOKIE, cookie.parse().unwrap());
    }
    response
}

#[derive(Template)]
#[template(path = "prototype/home_a.html")]
struct HomeA {
    shell: Shell,
    count: usize,
}

#[derive(Template)]
#[template(path = "prototype/home_c.html")]
struct HomeC {
    shell: Shell,
    /// The names standing before each of the four modes, then all the others.
    before: Vec<Vec<Card>>,
    rest: Vec<Card>,
}

/// The landing page, for the variants that have one.
pub async fn home(State(state): State<AppState>) -> Response {
    let sections = state.missions.everything(&random_seed());
    match variant() {
        "A" | "A1" | "A2" | "A3" => {
            let count = sections.iter().map(|(_, cards)| cards.len()).sum();
            page(HomeA { shell: Shell::new(Tab::Home), count })
        }
        "C" => {
            let mut lists: Vec<Vec<Card>> = sections.into_iter().map(|(_, cards)| cards).collect();
            let before = [0, 0, 1, 2]
                .into_iter()
                .map(|list| {
                    let take = lists[list].len().min(5);
                    lists[list].drain(..take).collect()
                })
                .collect();
            page(HomeC { shell: Shell::new(Tab::Home), before, rest: lists.into_iter().flatten().collect() })
        }
        // Says that this is the landing page, for the switcher.
        "now" | "B" => Redirect::to(&format!("/{}/solo?landing", random_seed())).into_response(),
        _ => crate::app::root().await.into_response(),
    }
}
