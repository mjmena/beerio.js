//! What a seed draws, ready for the templates: missions with their random extras resolved, and
//! the "walls" that list every option with the drawn ones lit.
//!
//! People share links with seeds in them. The order of the rolls is part of what a seed means,
//! so changing it changes what those links show.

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
    /// The race mission that a Grand Prix mission brings.
    pub race: Option<Box<Card>>,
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

/// All draws for a seed start from here, so everyone who opens a shared link sees
/// the same draw. Editing the missions can change it.
fn seeded_rng(seed: &str) -> StdRng {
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
            race: None,
            lit: false,
        }
    }

    fn lit(self) -> Self {
        Card { lit: true, ..self }
    }
}

/// A mission with its extras rolled.
struct Roll<'a> {
    mission: &'a Mission,
    card: Card,
    /// The race mission that a Grand Prix mission brings.
    race: Option<&'a Mission>,
}

impl Roll<'_> {
    /// One card, with any race mission inside it.
    fn into_card(self) -> Card {
        let race = self.race.map(|race| Box::new(Card::plain(race).lit()));
        Card { race, ..self.card }
    }
}

pub struct Coop {
    pub grand_prix: Vec<Card>,
    /// Empty unless the Grand Prix mission brings a race mission.
    pub races: Vec<Card>,
}

/// Every mission, by the page section it is listed under.
pub type Sections = Vec<(&'static str, Vec<Card>)>;

/// All the missions, and what each seed draws from them.
pub struct Missions(MissionsData);

impl Missions {
    pub fn new(data: MissionsData) -> Self {
        Self(data)
    }

    /// Every solo mission, with this seed's two lit.
    pub fn solo(&self, seed: &str) -> Vec<Card> {
        let mut rng = seeded_rng(seed);
        let chosen: Vec<&Mission> = self.0.missions.choose_multiple(&mut rng, 2).collect();
        let drawn = chosen
            .into_iter()
            .map(|mission| (mission, self.roll(mission, &mut rng).into_card()))
            .collect();
        self.wall(&self.0.missions, drawn, seed)
    }

    /// Every co-op mission, with this seed's lit.
    pub fn coop(&self, seed: &str) -> Coop {
        let drawn = self.draw_coop(seed);
        let races = match drawn.race {
            Some(race) => {
                self.wall(&self.0.coop_race, vec![(race, Card::plain(race).lit())], seed)
            }
            None => vec![],
        };
        let grand_prix = self.wall(&self.0.coop_granprix, vec![(drawn.mission, drawn.card)], seed);
        Coop { grand_prix, races }
    }

    /// Only the missions a game of Traitor Mode is played with: the same ones as in co-op.
    pub fn traitor(&self, seed: &str) -> Vec<Card> {
        let drawn = self.draw_coop(seed);
        let race = drawn.race.map(|race| Card::plain(race).lit());
        std::iter::once(drawn.card).chain(race).collect()
    }

    /// Every mission in the game, none of them lit.
    pub fn everything(&self, seed: &str) -> Sections {
        let wall = |list| self.wall(list, vec![], seed);
        vec![
            ("Solo", wall(&self.0.missions)),
            ("Co-op Grand Prix", wall(&self.0.coop_granprix)),
            ("Co-op race", wall(&self.0.coop_race)),
        ]
    }

    fn draw_coop(&self, seed: &str) -> Roll<'_> {
        let mut rng = seeded_rng(seed);
        let mission = self.0.coop_granprix.choose(&mut rng).unwrap();
        self.roll(mission, &mut rng)
    }

    /// Don't reorder the rolls: see the top of this file.
    fn roll<'a>(&'a self, mission: &'a Mission, rng: &mut StdRng) -> Roll<'a> {
        let mut card = Card::plain(mission).lit();
        if mission.needs_random_item {
            card.item = Some(item_part(model::ITEMS.choose(rng).unwrap()));
        }
        if mission.needs_random_loadout {
            card.loadout = roll_loadout(rng);
        }
        card.number = mission.needs_random_number.map(|max| rng.gen_range(1..=max));
        let race = if mission.needs_race_mission { self.0.coop_race.choose(rng) } else { None };
        Roll { mission, card, race }
    }

    /// Every mission in the list, with the drawn ones in their usual place. The others get their
    /// random extras from the same seed, so they are ready to play when someone opens one.
    fn wall(&self, list: &[Mission], mut drawn: Vec<(&Mission, Card)>, seed: &str) -> Vec<Card> {
        list.iter()
            .map(|m| match drawn.iter().position(|(mission, _)| std::ptr::eq(*mission, m)) {
                Some(i) => drawn.swap_remove(i).1,
                None => Card { lit: false, ..self.roll(m, &mut seeded_rng(seed)).into_card() },
            })
            .collect()
    }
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
pub mod tests {
    use super::*;

    /// A few made-up missions, so editing missions.json breaks no test.
    pub fn made_up_missions() -> MissionsData {
        serde_json::from_value(serde_json::json!({
            "missions": [
                { "name": "Fruit", "description": "", "needs_random_item": true },
                { "name": "Kit", "description": "", "needs_random_loadout": true },
                { "name": "Lap", "description": "", "needs_random_number": 4 },
                { "name": "Plain", "description": "" },
            ],
            "coop_granprix": [
                { "name": "Relay", "description": "", "needs_race_mission": true },
            ],
            "coop_race": [
                { "name": "Hands", "description": "" },
                { "name": "Eyes", "description": "" },
                { "name": "Feet", "description": "" },
            ],
        }))
        .unwrap()
    }

    fn made_up() -> Missions {
        Missions::new(made_up_missions())
    }

    fn real() -> Missions {
        Missions::new(serde_json::from_str(include_str!("../missions.json")).unwrap())
    }

    /// The lit cards, each as its name followed by its random extras.
    fn lit<'a>(cards: impl IntoIterator<Item = &'a Card>) -> Vec<Vec<String>> {
        cards
            .into_iter()
            .filter(|card| card.lit)
            .map(|card| {
                let parts = card.item.iter().chain(&card.loadout).map(|part| part.name.clone());
                std::iter::once(card.name.clone())
                    .chain(parts)
                    .chain(card.number.map(|n| n.to_string()))
                    .chain(card.race.as_ref().map(|race| race.name.clone()))
                    .collect()
            })
            .collect()
    }

    fn all(sections: &Sections) -> impl Iterator<Item = &Card> {
        sections.iter().flat_map(|(_, cards)| cards)
    }

    #[test]
    fn emphasis_is_marked_up_and_html_escaped() {
        assert_eq!(emphasize("on *two* races"), "on <em>two</em> races");
        assert_eq!(emphasize("5 * 3 <b>"), "5 * 3 &lt;b&gt;");
    }

    /// If this fails, links that people have shared now show something else.
    #[test]
    fn a_seed_always_draws_the_same() {
        let missions = made_up();
        let kit = ["Kit", "Toad", "Sneeker", "Sponge", "Wario Wing"];
        assert_eq!(lit(&missions.solo("12")), [&kit[..], &["Lap", "4"]]);
        let coop = missions.coop("12");
        assert_eq!(lit(&coop.grand_prix), [["Relay"]]);
        assert_eq!(lit(&coop.races), [["Feet"]]);

        let loadout: Vec<&str> =
            loadout_walls("12").iter().flatten().filter(|t| t.lit).map(|t| t.name).collect();
        assert_eq!(loadout, ["Bowser", "Landship", "Retro Off-Road", "Plane Glider"]);
    }

    /// If this fails, shared co-op and Traitor Mode links now show something else.
    #[test]
    fn a_seed_always_draws_the_same_in_co_op() {
        let mut data = made_up_missions();
        for (name, races) in [("Marathon", 48), ("Sprint", 4)] {
            data.coop_granprix.push(Mission {
                name: name.to_string(),
                needs_random_number: Some(races),
                ..data.coop_granprix[0].clone()
            });
        }
        let missions = Missions::new(data);
        let draws: Vec<String> = (1..=8)
            .map(|seed| lit(&missions.traitor(&seed.to_string())).concat().join(" "))
            .collect();
        let pinned = [
            "Marathon 30 Feet",
            "Marathon 42 Eyes",
            "Marathon 35 Eyes",
            "Marathon 45 Feet",
            "Sprint 3 Feet",
            "Relay Feet",
            "Sprint 1 Eyes",
            "Relay Eyes",
        ];
        assert_eq!(draws, pinned);
    }

    #[test]
    fn walls_keep_every_mission_and_light_only_the_draw() {
        let missions = real();
        for seed in 0..200 {
            let seed = seed.to_string();
            let solo = missions.solo(&seed);
            assert_eq!(solo.len(), missions.0.missions.len());
            assert_eq!(lit(&solo).len(), 2);
            let coop = missions.coop(&seed);
            assert_eq!(coop.grand_prix.len(), missions.0.coop_granprix.len());
            assert_eq!(lit(&coop.grand_prix).len(), 1);
            if !coop.races.is_empty() {
                assert_eq!(coop.races.len(), missions.0.coop_race.len());
                assert_eq!(lit(&coop.races).len(), 1);
            }
        }
    }

    #[test]
    fn traitor_mode_plays_the_co_op_draw() {
        let missions = real();
        for seed in 0..200 {
            let seed = seed.to_string();
            let coop = missions.coop(&seed);
            let traitor = missions.traitor(&seed);
            assert!(traitor.iter().all(|card| card.lit));
            assert_eq!(lit(&traitor), lit(coop.grand_prix.iter().chain(&coop.races)));
        }
    }

    #[test]
    fn everything_lists_each_mission_unlit() {
        let missions = made_up();
        let sections = missions.everything("1");
        let names: Vec<&str> = all(&sections).map(|card| card.name.as_str()).collect();
        assert_eq!(names, ["Fruit", "Kit", "Lap", "Plain", "Relay", "Hands", "Eyes", "Feet"]);
        assert!(all(&sections).all(|card| !card.lit));
    }

    #[test]
    fn missions_that_share_a_name_are_not_mixed_up() {
        let mut data = made_up_missions();
        for (number, mission) in data.missions.iter_mut().enumerate() {
            mission.name = "Twin".to_string();
            mission.description = number.to_string();
        }
        let missions = Missions::new(data);
        for seed in 0..50 {
            let solo = missions.solo(&seed.to_string());
            assert_eq!(lit(&solo).len(), 2);
            let order: Vec<&str> = solo.iter().map(|card| card.description.as_str()).collect();
            assert_eq!(order, ["0", "1", "2", "3"]);
        }
    }

    #[test]
    fn jack_of_all_trades_lists_every_item() {
        let sections = real().everything("1");
        let jack = all(&sections).find(|card| card.name == "Jack of All Trades").unwrap();
        assert_eq!(jack.checklist.len(), model::ITEMS.len());
    }

    #[test]
    fn missions_that_were_not_drawn_still_pick_their_extras() {
        let sections = real().everything("12");
        let find = |name: &str| all(&sections).find(|c| c.name == name).unwrap();
        assert!(find("Picky Drinker").item.is_some());
        assert!(find("Tavern Brawler").number.is_some());
        assert_eq!(find("Randomizer").loadout.len(), 4);
        assert!(find("Mission Marathon").race.is_some());
    }

    #[test]
    fn loadout_lights_one_of_each_part() {
        for wall in loadout_walls("12") {
            assert_eq!(wall.iter().filter(|t| t.lit).count(), 1);
        }
    }
}
