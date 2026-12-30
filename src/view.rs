//! What the templates render: missions with their random extras resolved, and the "walls"
//! that list every option with the drawn ones lit.

use crate::model::{self, Mission, MissionsData};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub struct Part {
    pub name: String,
    pub img: String,
}

pub struct Card {
    pub name: String,
    /// Escaped HTML, safe to render as is. `*word*` in missions.json becomes `<em>`.
    pub description: String,
    pub details: Vec<String>,
    pub item: Option<Part>,
    pub loadout: Vec<Part>,
    pub number: Option<u32>,
    /// Items to tick off as they are used or found.
    pub checklist: Vec<Part>,
    /// Single race mission that comes with a Grand Prix one.
    pub nested: Option<Box<Card>>,
    /// Drawn for this seed: shown open and in colour.
    pub lit: bool,
}

pub struct Thumb {
    pub name: &'static str,
    pub img: String,
    pub lit: bool,
}

pub fn random_seed() -> String {
    rand::thread_rng().gen::<u32>().to_string()
}

/// All draws for a seed start from here, so a shared link always shows the same missions.
pub fn seeded_rng(seed: &str) -> StdRng {
    let mut hasher = DefaultHasher::new();
    seed.hash(&mut hasher);
    StdRng::seed_from_u64(hasher.finish())
}

fn emphasize(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let parts: Vec<&str> = text.split('*').collect();
    // An unpaired asterisk is just an asterisk.
    if parts.len() % 2 == 0 {
        return text;
    }
    parts
        .iter()
        .enumerate()
        .map(|(i, part)| if i % 2 == 1 { format!("<em>{part}</em>") } else { part.to_string() })
        .collect()
}

fn image(kind: &str, name: &str) -> String {
    format!("/assets/{}/{}.webp", kind, name.to_lowercase().replace(' ', "_"))
}

fn item_part(item: &str) -> Part {
    Part { name: item.replace('_', " "), img: format!("/assets/items/{item}.png") }
}

fn checklist(items: &[&str]) -> Vec<Part> {
    items.iter().map(|item| item_part(item)).collect()
}

const PARTS: [(&str, &[&str]); 4] = [
    ("characters", model::CHARACTERS),
    ("karts", model::KARTS),
    ("wheels", model::WHEELS),
    ("gliders", model::GLIDERS),
];

fn roll_loadout(rng: &mut StdRng) -> Vec<Part> {
    PARTS
        .iter()
        .map(|(kind, names)| {
            let name = names.choose(rng).unwrap();
            Part { name: name.to_string(), img: image(kind, name) }
        })
        .collect()
}

impl Card {
    /// A mission without its random extras.
    fn plain(mission: &Mission) -> Self {
        Card {
            name: mission.name.clone(),
            description: emphasize(&mission.description),
            details: mission.details.iter().map(|d| emphasize(d)).collect(),
            item: None,
            loadout: vec![],
            number: None,
            checklist: if mission.all_items {
                checklist(model::ITEMS)
            } else if mission.needs_gacha_item_checklist {
                checklist(model::GACHA_ITEMS)
            } else {
                vec![]
            },
            nested: None,
            lit: false,
        }
    }

    /// A drawn mission. The order of the rolls is part of what a seed means: don't reorder.
    pub fn drawn(mission: &Mission, rng: &mut StdRng, missions: &MissionsData) -> Self {
        let mut card = Card { lit: true, ..Card::plain(mission) };
        if mission.needs_random_item {
            card.item = Some(item_part(model::ITEMS.choose(rng).unwrap()));
        }
        if mission.needs_random_loadout {
            card.loadout = roll_loadout(rng);
        }
        card.number = mission.needs_random_number.map(|max| rng.gen_range(1..=max));
        if mission.needs_coop_singles {
            card.nested = missions
                .coop_single
                .choose(rng)
                .map(|m| Box::new(Card { lit: true, ..Card::plain(m) }));
        }
        card
    }
}

pub fn draw_solo(seed: &str, missions: &MissionsData) -> Vec<Card> {
    let mut rng = seeded_rng(seed);
    let chosen: Vec<&Mission> = missions.missions.choose_multiple(&mut rng, 2).collect();
    chosen.into_iter().map(|m| Card::drawn(m, &mut rng, missions)).collect()
}

pub fn draw_coop(seed: &str, missions: &MissionsData) -> Card {
    let mut rng = seeded_rng(seed);
    let mission = missions.coop_granprix.choose(&mut rng).unwrap();
    Card::drawn(mission, &mut rng, missions)
}

/// Every mission in the list, with the drawn ones in their usual place. The others get their
/// random extras from the same seed, so they are ready to play when someone opens one.
pub fn wall(list: &[Mission], mut drawn: Vec<Card>, seed: &str, missions: &MissionsData) -> Vec<Card> {
    list.iter()
        .map(|m| match drawn.iter().position(|d| d.name == m.name) {
            Some(i) => drawn.swap_remove(i),
            None => Card { lit: false, ..Card::drawn(m, &mut seeded_rng(seed), missions) },
        })
        .collect()
}

/// Every racer, kart, wheel and glider, with this seed's loadout lit.
pub fn loadout_walls(seed: &str) -> Vec<Vec<Thumb>> {
    let loadout = roll_loadout(&mut seeded_rng(seed));
    PARTS
        .iter()
        .zip(loadout)
        .map(|((kind, names), pick)| {
            names
                .iter()
                .map(|name| Thumb { name: *name, img: image(kind, name), lit: *name == pick.name })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missions() -> MissionsData {
        serde_json::from_str(include_str!("../missions.json")).unwrap()
    }

    #[test]
    fn emphasis_is_marked_up_and_html_escaped() {
        assert_eq!(emphasize("on *two* races"), "on <em>two</em> races");
        assert_eq!(emphasize("5 * 3 <b>"), "5 * 3 &lt;b&gt;");
    }

    #[test]
    fn walls_keep_every_mission_and_light_only_the_draw() {
        let data = missions();
        for seed in 0..200 {
            let seed = seed.to_string();
            let wall = wall(&data.missions, draw_solo(&seed, &data), &seed, &data);
            assert_eq!(wall.len(), data.missions.len());
            assert_eq!(wall.iter().filter(|c| c.lit).count(), 2);
        }
    }

    #[test]
    fn jack_of_all_trades_lists_every_item() {
        let data = missions();
        let jack = data.coop_granprix.iter().find(|m| m.name == "Jack of All Trades").unwrap();
        assert_eq!(Card::plain(jack).checklist.len(), model::ITEMS.len());
    }

    #[test]
    fn missions_that_were_not_drawn_still_pick_their_extras() {
        let data = missions();
        let solo = wall(&data.missions, vec![], "12", &data);
        let find = |name: &str| solo.iter().find(|c| c.name == name).unwrap();
        assert!(find("Picky Drinker").item.is_some());
        assert!(find("Tavern Brawler").number.is_some());
        assert_eq!(find("Randomizer").loadout.len(), 4);
        let coop = wall(&data.coop_granprix, vec![], "12", &data);
        assert!(coop.iter().any(|c| c.name == "Mission Marathon" && c.nested.is_some()));
        assert!(solo.iter().chain(&coop).all(|c| !c.lit));
    }

    #[test]
    fn loadout_lights_one_of_each_part() {
        for wall in loadout_walls("12") {
            assert_eq!(wall.iter().filter(|t| t.lit).count(), 1);
        }
    }
}
