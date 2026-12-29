//! PROTOTYPE - throwaway. Do not ship.
//!
//! Question: what should the whole app look like, mainly on phones?
//! Three variants of every page, switchable via `?variant=A|B|C` on the existing routes
//! (no param = today's design). Debug builds only. Traitor pages use a canned lobby, so
//! nothing here creates or changes real rooms.

use crate::model::{self, Mission};
use crate::state::AppState;
use crate::{resolve_mission_display, Loadout, MissionDisplayData};
use askama::Template;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use std::hash::{Hash, Hasher};

pub const ENABLED: bool = cfg!(debug_assertions);

pub struct Part {
    pub name: String,
    pub img: String,
}

pub struct M {
    pub name: String,
    pub desc: String, // escaped HTML, *x* -> <em>x</em>
    pub details: Vec<String>,
    pub item: Option<String>,
    pub loadout: Vec<Part>,
    pub number: Option<u32>,
    pub nested: Option<Box<M>>,
    pub gacha: Vec<String>,
    pub on: bool,
    pub long: bool, // needs the smaller headline
}

pub struct Section {
    pub id: &'static str,
    pub title: &'static str,
    pub rows: Vec<M>,
}

pub struct Thumb {
    pub name: &'static str,
    pub img: String,
    pub on: bool,
}

pub struct Page {
    pub seed: String,
    /// solo | coop | randomizer | mission | all | setup | lobby | role
    pub view: &'static str,
    pub solo: Vec<M>,
    pub coop: Vec<M>,
    pub loadout: Vec<Part>,
    pub all: Vec<Section>,
    pub walls: Vec<Vec<Thumb>>,
    pub room: String,
    pub me: &'static str,
    pub players: Vec<&'static str>,
    pub traitor: bool,
    pub deal: &'static str,
}

#[derive(Template)]
#[template(path = "prototype/a_glass.html")]
struct VariantA { p: Page }
#[derive(Template)]
#[template(path = "prototype/b_grid.html")]
struct VariantB { p: Page }
#[derive(Template)]
#[template(path = "prototype/c_wall.html")]
struct VariantC { p: Page }

fn rich(s: &str) -> String {
    let s = s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut out = String::new();
    for (i, bit) in s.split('*').enumerate() {
        if i > 0 { out.push_str(if i % 2 == 1 { "<em>" } else { "</em>" }); }
        out.push_str(bit);
    }
    out
}

fn img(kind: &str, name: &str) -> String {
    format!("/assets/{}/{}.webp", kind, name.to_lowercase().replace(' ', "_"))
}

fn parts(l: Loadout) -> Vec<Part> {
    vec![
        Part { name: l.char_name, img: l.char_img },
        Part { name: l.kart_name, img: l.kart_img },
        Part { name: l.wheel_name, img: l.wheel_img },
        Part { name: l.glider_name, img: l.glider_img },
    ]
}

fn plain(m: &Mission) -> M {
    M {
        name: m.name.clone(),
        desc: rich(&m.description),
        details: m.details.iter().map(|d| rich(d)).collect(),
        item: None, loadout: vec![], number: None, nested: None, gacha: vec![], on: false,
        long: m.name.len() > 16 || m.name.split([' ', '-']).any(|w| w.len() > 9),
    }
}

fn full(d: MissionDisplayData) -> M {
    let mut m = plain(&d.mission);
    m.on = true;
    m.item = d.random_item_img;
    m.loadout = d.random_loadout.map(parts).unwrap_or_default();
    m.number = d.random_number;
    m.nested = d.nested_mission.map(|n| {
        let mut n = plain(&n);
        n.on = true;
        n.gacha = d.nested_gacha_items.unwrap_or_default();
        Box::new(n)
    });
    m
}

fn rng_for(seed: &str) -> StdRng {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    seed.to_string().hash(&mut h);
    StdRng::seed_from_u64(h.finish())
}

// Draws below consume the RNG in the same order as the real handlers in main.rs.
fn draw_solo(s: &AppState, seed: &str) -> Vec<M> {
    let mut rng = rng_for(seed);
    let chosen: Vec<Mission> = s.missions.missions.choose_multiple(&mut rng, 2).cloned().collect();
    chosen.into_iter().map(|m| full(resolve_mission_display(m, &mut rng, s))).collect()
}

fn draw_coop(s: &AppState, seed: &str) -> Vec<M> {
    let mut rng = rng_for(seed);
    let m = s.missions.coop_granprix.choose(&mut rng).unwrap().clone();
    vec![full(resolve_mission_display(m, &mut rng, s))]
}

fn draw_loadout(seed: &str) -> Vec<Part> {
    let mut rng = rng_for(seed);
    let c = model::CHARACTERS.choose(&mut rng).unwrap();
    let k = model::KARTS.choose(&mut rng).unwrap();
    let w = model::WHEELS.choose(&mut rng).unwrap();
    let g = model::GLIDERS.choose(&mut rng).unwrap();
    vec![
        Part { name: c.to_string(), img: img("characters", c) },
        Part { name: k.to_string(), img: img("karts", k) },
        Part { name: w.to_string(), img: img("wheels", w) },
        Part { name: g.to_string(), img: img("gliders", g) },
    ]
}

/// Missions list with the drawn ones swapped in (lit, with their random extras).
fn rows(list: &[Mission], drawn: Vec<M>) -> Vec<M> {
    let mut drawn = drawn;
    list.iter()
        .map(|m| match drawn.iter().position(|d| d.name == m.name) {
            Some(i) => drawn.swap_remove(i),
            None => plain(m),
        })
        .collect()
}

pub async fn layer(State(s): State<AppState>, req: Request, next: Next) -> Response {
    let query = req.uri().query().unwrap_or("").to_string();
    let q = |k: &str| {
        query.split('&').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('=')).map(str::to_string)
    };
    let v = q("variant").unwrap_or_default();
    let path = req.uri().path().to_string();
    if !ENABLED || req.method() != Method::GET || !matches!(v.as_str(), "A" | "B" | "C") || path.starts_with("/assets") {
        return next.run(req).await;
    }

    let segs: Vec<&str> = path.split('/').filter(|x| !x.is_empty()).collect();
    let fresh = rand::thread_rng().gen_range(0..1_000_000u32).to_string();
    let mut picked: Option<Mission> = None;
    let (view, raw_seed, room) = match segs.as_slice() {
        ["all_missions"] => ("all", fresh, "BEER"),
        ["traitor", "create"] => ("setup", fresh, "BEER"),
        ["traitor", room] => ("lobby", "7".into(), *room),
        ["traitor", room, "role"] => ("role", "7".into(), *room),
        [seed, "solo"] => ("solo", seed.to_string(), "BEER"),
        [seed, "coop"] => ("coop", seed.to_string(), "BEER"),
        [seed, "randomizer"] => ("randomizer", seed.to_string(), "BEER"),
        [seed, "mission", name] => {
            picked = crate::find_mission(&s.missions, name);
            if picked.is_none() { return next.run(req).await; }
            ("mission", seed.to_string(), "BEER")
        }
        [] => return Redirect::to(&format!("/{}/solo?variant={}", fresh, v)).into_response(),
        [seed] => return Redirect::to(&format!("/{}/solo?variant={}", seed, v)).into_response(),
        _ => return next.run(req).await,
    };
    let seed = percent_encoding::percent_decode_str(&raw_seed).decode_utf8_lossy().to_string();

    let one = |m: Mission| vec![full(resolve_mission_display(m, &mut rng_for(&seed), &s))];
    let solo = match &picked { Some(m) => one(m.clone()), None => draw_solo(&s, &seed) };
    let coop = draw_coop(&s, &seed);

    // What is lit in the full lists depends on the page being looked at.
    let lit = || match view {
        "solo" => draw_solo(&s, &seed),
        "mission" => picked.clone().map(one).unwrap_or_default(),
        "coop" => draw_coop(&s, &seed),
        _ => vec![],
    };
    let nested: Vec<M> = if view == "coop" {
        draw_coop(&s, &seed).into_iter().filter_map(|m| m.nested.map(|n| *n)).collect()
    } else { lit() };
    let all = vec![
        Section { id: "solo", title: "Solo", rows: rows(&s.missions.missions, lit()) },
        Section { id: "coop", title: "Co-op Grand Prix", rows: rows(&s.missions.coop_granprix, lit()) },
        Section { id: "single", title: "Co-op single race", rows: rows(&s.missions.coop_single, nested) },
    ];

    let loadout = draw_loadout(&seed);
    let wall = |kind: &str, names: &[&'static str], hit: &str| {
        names.iter().map(|n| Thumb { name: *n, img: img(kind, n), on: *n == hit }).collect::<Vec<_>>()
    };
    let walls = vec![
        wall("characters", model::CHARACTERS, &loadout[0].name),
        wall("karts", model::KARTS, &loadout[1].name),
        wall("wheels", model::WHEELS, &loadout[2].name),
        wall("gliders", model::GLIDERS, &loadout[3].name),
    ];

    let p = Page {
        seed: raw_seed, view, solo, coop, loadout, all, walls,
        room: room.to_string(),
        me: "Sam",
        players: vec!["Alex", "Sam", "Jordan", "Casey", "Riley"],
        traitor: q("as").as_deref() == Some("traitor"),
        deal: if rand::thread_rng().gen_bool(0.5) { "traitor" } else { "innocent" },
    };
    let html = match v.as_str() {
        "A" => VariantA { p }.render(),
        "B" => VariantB { p }.render(),
        _ => VariantC { p }.render(),
    };
    Html(html.unwrap()).into_response()
}
