//! Every lobby for Traitor Mode, and all the rules about them.
//!
//! Callers name a lobby by its code and a visitor by their private ID, if they have one. Whether
//! the visitor is in the lobby is decided here, as are all other rules. Locking, timers and
//! change announcements stay in here. Must be used inside a Tokio runtime, because players and
//! lobbies are removed on timers.

use rand::{distributions::Alphanumeric, Rng};
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// How long an away player keeps their place before the game starts.
const AWAY_GRACE: Duration = Duration::from_secs(30);
/// How long a lobby exists, counted from its creation.
pub const LOBBY_LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
const CODE_LENGTH: usize = 4;
/// How long a race lasts at least. The button for the next race takes the place of the last one, so
/// the second half of a double tap would otherwise skip a race for everyone.
pub const SHORTEST_RACE: Duration = Duration::from_secs(2);
const MIN_PLAYERS: usize = 3;
/// In UTF-16 code units, to match `maxlength` on the name fields in the templates.
const MAX_NAME_LENGTH: usize = 20;

/// The four characters that identify a lobby: letters and digits, always in upper case.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LobbyCode(String);

impl LobbyCode {
    fn random() -> Self {
        Self(random_text(CODE_LENGTH).to_uppercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LobbyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Reads a code in any letter case. No lobby has a code that is anything else.
impl FromStr for LobbyCode {
    type Err = LobbyError;

    fn from_str(typed: &str) -> Result<Self, LobbyError> {
        if typed.len() != CODE_LENGTH || !typed.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(LobbyError::NoSuchLobby);
        }
        Ok(Self(typed.to_uppercase()))
    }
}

/// A player's identity. Secret: whoever holds it can see that player's role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerId(String);

impl PlayerId {
    fn random() -> Self {
        Self(random_text(32))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for PlayerId {
    fn from(id: &str) -> Self {
        Self(id.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LobbyError {
    NoSuchLobby,
    NotAPlayer,
    NotOwner,
    CannotKickYourself,
    AlreadyStarted,
    NotStarted,
    NotEnoughPlayers,
    NameEmpty,
    NameTooLong,
    NameTaken,
}

impl fmt::Display for LobbyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoSuchLobby => "Lobby not found",
            Self::NotAPlayer => "You are not in this lobby",
            Self::NotOwner => "Only the owner can do that",
            Self::CannotKickYourself => "You cannot kick yourself",
            Self::AlreadyStarted => "This game has already started",
            Self::NotStarted => "This game has not started yet",
            Self::NotEnoughPlayers => "Not enough players",
            Self::NameEmpty => "Enter a name",
            Self::NameTooLong => "That name is too long. Use at most 20 characters.",
            Self::NameTaken => "That name is taken. Pick another.",
        })
    }
}

/// A lobby as one particular person is allowed to see it.
#[derive(Clone, Debug, PartialEq)]
pub enum LobbyView {
    Gathering(Gathering),
    /// The game has started and the visitor is in it.
    Playing {
        name: String,
        is_traitor: bool,
        is_owner: bool,
        seed: String,
        /// The race of the Grand Prix that everyone is on, counted from 1.
        race: usize,
    },
    /// The game has started without the visitor.
    AlreadyStarted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gathering {
    /// The visitor's name, if they have joined.
    pub your_name: Option<String>,
    pub you_are_owner: bool,
    /// The owner removed the visitor, who has not joined again.
    pub you_were_kicked: bool,
    pub players: Vec<PlayerView>,
    /// How many more players must join before the game can start.
    pub players_needed: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerView {
    /// Identifies the player within the lobby. Safe to show, unlike their ID.
    pub seat: u32,
    pub name: String,
    pub is_you: bool,
    pub is_away: bool,
    pub is_owner: bool,
}

struct Player {
    id: PlayerId,
    seat: u32,
    name: String,
    connections: usize,
    has_connected: bool,
    /// Counts absences, so an old timer cannot end a newer absence.
    absence: u64,
}

struct Lobby {
    /// In the order they joined, so the first is the owner.
    players: Vec<Player>,
    next_seat: u32,
    kicked: Vec<PlayerId>,
    /// Set when the game starts.
    traitor: Option<PlayerId>,
    seed: String,
    race: usize,
    /// When everyone moved on to this race. Nothing for the first.
    race_began: Option<Instant>,
    changes: watch::Sender<()>,
}

impl Lobby {
    fn player(&self, id: &PlayerId) -> Option<&Player> {
        self.players.iter().find(|p| p.id == *id)
    }

    fn player_mut(&mut self, id: &PlayerId) -> Option<&mut Player> {
        self.players.iter_mut().find(|p| p.id == *id)
    }

    /// The longest-present player: the creator, until they leave.
    fn owner(&self) -> Option<&PlayerId> {
        self.players.first().map(|p| &p.id)
    }

    fn check_player(&self, visitor: Option<&PlayerId>) -> Result<PlayerId, LobbyError> {
        let player = visitor.and_then(|id| self.player(id)).ok_or(LobbyError::NotAPlayer)?;
        Ok(player.id.clone())
    }

    fn check_owner(&self, visitor: Option<&PlayerId>) -> Result<PlayerId, LobbyError> {
        let id = self.check_player(visitor)?;
        if self.owner() != Some(&id) {
            return Err(LobbyError::NotOwner);
        }
        Ok(id)
    }

    fn announce(&self) {
        self.changes.send_replace(());
    }

    fn check_gathering(&self) -> Result<(), LobbyError> {
        match self.traitor {
            Some(_) => Err(LobbyError::AlreadyStarted),
            None => Ok(()),
        }
    }

    /// Tidies a name and checks that nobody other than `holder` is using it.
    fn check_name(&self, name: &str, holder: Option<&PlayerId>) -> Result<String, LobbyError> {
        let name = tidy_name(name)?;
        let taken = self
            .players
            .iter()
            .any(|p| Some(&p.id) != holder && p.name.to_lowercase() == name.to_lowercase());
        if taken {
            return Err(LobbyError::NameTaken);
        }
        Ok(name)
    }

    fn add_player(&mut self, name: String) -> PlayerId {
        let id = PlayerId::random();
        self.players.push(Player {
            id: id.clone(),
            seat: self.next_seat,
            name,
            connections: 0,
            has_connected: false,
            absence: 0,
        });
        self.next_seat += 1;
        id
    }

    fn view(&self, visitor: Option<&PlayerId>) -> LobbyView {
        let you = visitor.and_then(|id| self.player(id));
        if let Some(traitor) = &self.traitor {
            return match you {
                Some(player) => LobbyView::Playing {
                    name: player.name.clone(),
                    is_traitor: player.id == *traitor,
                    is_owner: self.owner() == Some(&player.id),
                    seed: self.seed.clone(),
                    race: self.race,
                },
                None => LobbyView::AlreadyStarted,
            };
        }
        LobbyView::Gathering(Gathering {
            your_name: you.map(|p| p.name.clone()),
            you_are_owner: you.is_some_and(|p| self.owner() == Some(&p.id)),
            you_were_kicked: visitor.is_some_and(|id| self.kicked.contains(id)),
            players: self
                .players
                .iter()
                .map(|p| PlayerView {
                    seat: p.seat,
                    name: p.name.clone(),
                    is_you: Some(&p.id) == visitor,
                    is_away: p.has_connected && p.connections == 0,
                    is_owner: self.owner() == Some(&p.id),
                })
                .collect(),
            players_needed: MIN_PLAYERS.saturating_sub(self.players.len()),
        })
    }
}

#[derive(Clone, Default)]
pub struct Lobbies {
    by_code: Arc<Mutex<HashMap<LobbyCode, Lobby>>>,
}

impl Lobbies {
    /// Creates a lobby whose first player is its creator. Returns its code.
    pub fn create(&self, creator: &str) -> Result<(LobbyCode, PlayerId), LobbyError> {
        let name = tidy_name(creator)?;
        let mut lobby = Lobby {
            players: Vec::new(),
            next_seat: 0,
            kicked: Vec::new(),
            traitor: None,
            seed: rand::thread_rng().gen::<u32>().to_string(),
            race: 1,
            race_began: None,
            changes: watch::Sender::new(()),
        };
        let id = lobby.add_player(name);

        let code = {
            let mut lobbies = self.lock();
            let code = loop {
                let code = LobbyCode::random();
                if !lobbies.contains_key(&code) {
                    break code;
                }
            };
            lobbies.insert(code.clone(), lobby);
            code
        };

        self.remove_if_still_absent(&code, &id, 0);
        let (lobbies, expiring) = (self.clone(), code.clone());
        tokio::spawn(async move {
            tokio::time::sleep(LOBBY_LIFETIME).await;
            lobbies.lock().remove(&expiring);
        });
        Ok((code, id))
    }

    /// Joins a lobby. Someone who is already in it (`current`) keeps their place.
    pub fn join(
        &self,
        code: &LobbyCode,
        current: Option<&PlayerId>,
        name: &str,
    ) -> Result<PlayerId, LobbyError> {
        let id = self.with_lobby(code, |lobby| {
            if let Some(player) = current.and_then(|id| lobby.player(id)) {
                return Ok(player.id.clone());
            }
            lobby.check_gathering()?;
            let name = lobby.check_name(name, None)?;
            let id = lobby.add_player(name);
            lobby.announce();
            Ok(id)
        })?;
        if current != Some(&id) {
            self.remove_if_still_absent(code, &id, 0);
        }
        Ok(id)
    }

    pub fn rename(
        &self,
        code: &LobbyCode,
        visitor: Option<&PlayerId>,
        name: &str,
    ) -> Result<(), LobbyError> {
        self.with_lobby(code, |lobby| {
            let id = lobby.check_player(visitor)?;
            lobby.check_gathering()?;
            let name = lobby.check_name(name, Some(&id))?;
            let player = lobby.player_mut(&id).ok_or(LobbyError::NotAPlayer)?;
            player.name = name;
            lobby.announce();
            Ok(())
        })
    }

    /// Lets the owner remove another player, who may join again.
    pub fn kick(
        &self,
        code: &LobbyCode,
        visitor: Option<&PlayerId>,
        seat: u32,
    ) -> Result<(), LobbyError> {
        self.with_lobby(code, |lobby| {
            let id = lobby.check_owner(visitor)?;
            lobby.check_gathering()?;
            // Whoever held an unknown seat has already left.
            let Some(position) = lobby.players.iter().position(|p| p.seat == seat) else {
                return Ok(());
            };
            if lobby.players[position].id == id {
                return Err(LobbyError::CannotKickYourself);
            }
            let player = lobby.players.remove(position);
            lobby.kicked.push(player.id);
            lobby.announce();
            Ok(())
        })
    }

    /// Lets the owner start the game: picks the Traitor and fixes the list of players.
    pub fn start(&self, code: &LobbyCode, visitor: Option<&PlayerId>) -> Result<(), LobbyError> {
        self.with_lobby(code, |lobby| {
            lobby.check_owner(visitor)?;
            lobby.check_gathering()?;
            if lobby.players.len() < MIN_PLAYERS {
                return Err(LobbyError::NotEnoughPlayers);
            }
            let pick = rand::thread_rng().gen_range(0..lobby.players.len());
            lobby.traitor = Some(lobby.players[pick].id.clone());
            lobby.announce();
            Ok(())
        })
    }

    /// Lets the owner move everyone on to the next race. Any other race is ignored, and so is a
    /// request that comes too soon after the last, because a double tap must not skip a race.
    pub fn go_to_race(
        &self,
        code: &LobbyCode,
        visitor: Option<&PlayerId>,
        race: usize,
    ) -> Result<(), LobbyError> {
        self.with_lobby(code, |lobby| {
            lobby.check_owner(visitor)?;
            if lobby.traitor.is_none() {
                return Err(LobbyError::NotStarted);
            }
            let too_soon = lobby.race_began.is_some_and(|began| began.elapsed() < SHORTEST_RACE);
            if race == lobby.race + 1 && !too_soon {
                lobby.race = race;
                lobby.race_began = Some(Instant::now());
                lobby.announce();
            }
            Ok(())
        })
    }

    pub fn view(&self, code: &LobbyCode, visitor: Option<&PlayerId>) -> Result<LobbyView, LobbyError> {
        self.with_lobby(code, |lobby| Ok(lobby.view(visitor)))
    }

    /// Follows a lobby live. A player is present while they hold at least one
    /// connection, and away once the last is dropped.
    pub fn connect(&self, code: &LobbyCode, visitor: Option<&PlayerId>) -> Result<Connection, LobbyError> {
        self.with_lobby(code, |lobby| {
            let mut returned = false;
            if let Some(player) = visitor.and_then(|id| lobby.player_mut(id)) {
                returned = player.connections == 0;
                player.connections += 1;
                player.has_connected = true;
            }
            if returned {
                lobby.announce();
            }
            Ok(Connection {
                lobbies: self.clone(),
                code: code.clone(),
                visitor: visitor.cloned(),
                changes: lobby.changes.subscribe(),
                is_first: true,
            })
        })
    }

    fn disconnect(&self, code: &LobbyCode, id: &PlayerId) {
        let absence = self.with_lobby(code, |lobby| {
            let player = lobby.player_mut(id).ok_or(LobbyError::NotAPlayer)?;
            player.connections -= 1;
            if player.connections > 0 {
                return Ok(None);
            }
            player.absence += 1;
            let absence = player.absence;
            if lobby.traitor.is_some() {
                return Ok(None);
            }
            lobby.announce();
            Ok(Some(absence))
        });
        if let Ok(Some(absence)) = absence {
            self.remove_if_still_absent(code, id, absence);
        }
    }

    fn remove_if_still_absent(&self, code: &LobbyCode, id: &PlayerId, absence: u64) {
        // A connection can be dropped while the runtime is shutting down.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (lobbies, code, id) = (self.clone(), code.clone(), id.clone());
        runtime.spawn(async move {
            tokio::time::sleep(AWAY_GRACE).await;
            let _ = lobbies.with_lobby(&code, |lobby| {
                lobby.check_gathering()?;
                let before = lobby.players.len();
                lobby
                    .players
                    .retain(|p| p.id != id || p.connections > 0 || p.absence != absence);
                if lobby.players.len() < before {
                    lobby.announce();
                }
                Ok(())
            });
        });
    }

    fn with_lobby<T>(
        &self,
        code: &LobbyCode,
        action: impl FnOnce(&mut Lobby) -> Result<T, LobbyError>,
    ) -> Result<T, LobbyError> {
        action(self.lock().get_mut(code).ok_or(LobbyError::NoSuchLobby)?)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<LobbyCode, Lobby>> {
        self.by_code.lock().unwrap()
    }
}

/// One open page following a lobby. Dropping it is how a player disconnects.
pub struct Connection {
    lobbies: Lobbies,
    code: LobbyCode,
    visitor: Option<PlayerId>,
    changes: watch::Receiver<()>,
    is_first: bool,
}

impl Connection {
    /// The current view the first time, then the latest view after each change.
    /// Several quick changes may arrive as one. `None` once the lobby has gone.
    pub async fn next(&mut self) -> Option<LobbyView> {
        if !std::mem::take(&mut self.is_first) {
            self.changes.changed().await.ok()?;
        }
        self.lobbies.view(&self.code, self.visitor.as_ref()).ok()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(id) = &self.visitor {
            self.lobbies.disconnect(&self.code, id);
        }
    }
}

fn tidy_name(name: &str) -> Result<String, LobbyError> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(LobbyError::NameEmpty);
    }
    if name.encode_utf16().count() > MAX_NAME_LENGTH {
        return Err(LobbyError::NameTooLong);
    }
    Ok(name)
}

fn random_text(length: usize) -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(length)
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::sleep;

    const fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn gathering(lobbies: &Lobbies, code: &LobbyCode, visitor: Option<&PlayerId>) -> Gathering {
        match lobbies.view(code, visitor).unwrap() {
            LobbyView::Gathering(gathering) => gathering,
            other => panic!("expected a gathering lobby, got {other:?}"),
        }
    }

    fn names(lobbies: &Lobbies, code: &LobbyCode) -> Vec<String> {
        let players = gathering(lobbies, code, None).players;
        players.into_iter().map(|p| p.name).collect()
    }

    /// A lobby of Ann, Bob and Cat, all connected.
    fn three_players(lobbies: &Lobbies) -> (LobbyCode, [PlayerId; 3], Vec<Connection>) {
        let (code, ann) = lobbies.create("Ann").unwrap();
        let bob = lobbies.join(&code, None, "Bob").unwrap();
        let cat = lobbies.join(&code, None, "Cat").unwrap();
        let ids = [ann, bob, cat];
        let connections = ids
            .iter()
            .map(|id| lobbies.connect(&code, Some(id)).unwrap())
            .collect();
        (code, ids, connections)
    }

    #[tokio::test(start_paused = true)]
    async fn creator_is_the_first_player() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("  Ann   Lee ").unwrap();
        let view = gathering(&lobbies, &code, Some(&ann));
        assert_eq!(view.your_name.as_deref(), Some("Ann Lee"));
        assert_eq!(view.players_needed, 2);
        assert_eq!(lobbies.create(" ").unwrap_err(), LobbyError::NameEmpty);
    }

    #[tokio::test(start_paused = true)]
    async fn names_are_unique_ignoring_case_and_spaces() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann Lee").unwrap();
        let taken = Err(LobbyError::NameTaken);
        assert_eq!(lobbies.join(&code, None, " ann  LEE "), taken);
        let bob = lobbies.join(&code, None, "Bob").unwrap();
        assert_eq!(
            lobbies.rename(&code, Some(&bob), "ANN LEE"),
            Err(LobbyError::NameTaken)
        );
        lobbies.rename(&code, Some(&ann), "ann lee").unwrap();
        assert_eq!(names(&lobbies, &code), ["ann lee", "Bob"]);
    }

    #[tokio::test(start_paused = true)]
    async fn names_are_limited_as_the_browser_limits_them() {
        let lobbies = Lobbies::default();
        // An emoji counts as two, as it does for the form's maxlength.
        for longest in ["a".repeat(20), "é".repeat(20), "🍺".repeat(10)] {
            let too_long = format!("{longest}a");
            let error = LobbyError::NameTooLong;
            assert_eq!(lobbies.create(&too_long).unwrap_err(), error);
            let (code, ann) = lobbies.create(&longest).unwrap();
            assert_eq!(lobbies.join(&code, None, &too_long), Err(error));
            assert_eq!(lobbies.rename(&code, Some(&ann), &too_long), Err(error));
            assert_eq!(names(&lobbies, &code), [longest.clone()]);
            lobbies.rename(&code, Some(&ann), "Ann").unwrap();
            lobbies.join(&code, None, &longest).unwrap();
        }
        // Only the tidied name counts.
        lobbies.create(&format!("Ann{}Lee", " ".repeat(30))).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn joining_twice_keeps_one_place() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        assert_eq!(lobbies.join(&code, Some(&ann), "Ann"), Ok(ann.clone()));
        assert_eq!(names(&lobbies, &code), ["Ann"]);
    }

    #[tokio::test(start_paused = true)]
    async fn refreshing_keeps_your_place() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        let old = lobbies.connect(&code, Some(&ann)).unwrap();
        drop(old);
        assert!(gathering(&lobbies, &code, None).players[0].is_away);
        sleep(secs(29)).await;
        let _new = lobbies.connect(&code, Some(&ann)).unwrap();
        sleep(secs(60)).await;
        assert!(!gathering(&lobbies, &code, None).players[0].is_away);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_absence_gets_a_full_grace_period() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        drop(lobbies.connect(&code, Some(&ann)).unwrap());
        sleep(secs(20)).await;
        drop(lobbies.connect(&code, Some(&ann)).unwrap());
        sleep(secs(20)).await;
        assert_eq!(names(&lobbies, &code), ["Ann"]);
        sleep(secs(11)).await;
        assert!(names(&lobbies, &code).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_player_who_never_connects_is_removed() {
        let lobbies = Lobbies::default();
        let (code, _) = lobbies.create("Ann").unwrap();
        sleep(secs(29)).await;
        assert!(!gathering(&lobbies, &code, None).players[0].is_away);
        sleep(secs(2)).await;
        assert!(names(&lobbies, &code).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn only_closing_the_last_tab_makes_you_away() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        let first = lobbies.connect(&code, Some(&ann)).unwrap();
        let _second = lobbies.connect(&code, Some(&ann)).unwrap();
        drop(first);
        sleep(secs(60)).await;
        assert!(!gathering(&lobbies, &code, None).players[0].is_away);
    }

    #[tokio::test(start_paused = true)]
    async fn starting_needs_three_players_and_the_owner() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        let bob = lobbies.join(&code, None, "Bob").unwrap();
        assert_eq!(
            lobbies.start(&code, Some(&ann)),
            Err(LobbyError::NotEnoughPlayers)
        );
        lobbies.join(&code, None, "Cat").unwrap();
        assert_eq!(
            lobbies.start(&code, Some(&"newcomer".into())),
            Err(LobbyError::NotAPlayer)
        );
        assert_eq!(lobbies.start(&code, Some(&bob)), Err(LobbyError::NotOwner));
        lobbies.start(&code, Some(&ann)).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn starting_fixes_the_players_and_picks_one_traitor() {
        let lobbies = Lobbies::default();
        let (code, ids, mut connections) = three_players(&lobbies);
        connections.pop(); // Cat is away when the game starts.
        sleep(secs(10)).await;
        lobbies.start(&code, Some(&ids[0])).unwrap();
        drop(connections);
        sleep(secs(600)).await;

        let traitors = ids
            .iter()
            .filter(|id| match lobbies.view(&code, Some(id)).unwrap() {
                LobbyView::Playing { is_traitor, .. } => is_traitor,
                other => panic!("lost their place: {other:?}"),
            })
            .count();
        assert_eq!(traitors, 1);

        let started = LobbyError::AlreadyStarted;
        assert_eq!(lobbies.view(&code, None), Ok(LobbyView::AlreadyStarted));
        assert_eq!(lobbies.join(&code, None, "Dan"), Err(started));
        assert_eq!(lobbies.rename(&code, Some(&ids[0]), "Zed"), Err(started));
        assert_eq!(lobbies.start(&code, Some(&ids[0])), Err(started));
    }

    #[tokio::test(start_paused = true)]
    async fn the_owner_moves_everyone_on_one_race_at_a_time() {
        let lobbies = Lobbies::default();
        let (code, [ann, bob, _], mut connections) = three_players(&lobbies);
        assert_eq!(lobbies.go_to_race(&code, Some(&ann), 2), Err(LobbyError::NotStarted));
        lobbies.start(&code, Some(&ann)).unwrap();
        assert_eq!(lobbies.go_to_race(&code, Some(&bob), 2), Err(LobbyError::NotOwner));
        let race = |view: LobbyView| match view {
            LobbyView::Playing { race, .. } => race,
            other => panic!("not playing: {other:?}"),
        };
        connections[1].next().await; // The first call never waits.
        for (wait, asked, now) in
            [(0, 1, 1), (0, 3, 1), (0, 2, 2), (0, 2, 2), (1, 3, 2), (1, 3, 3), (1, 4, 3)]
        {
            sleep(secs(wait)).await;
            lobbies.go_to_race(&code, Some(&ann), asked).unwrap();
            assert_eq!(race(lobbies.view(&code, Some(&bob)).unwrap()), now);
        }
        assert_eq!(race(connections[1].next().await.unwrap()), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn ownership_passes_on_when_the_owner_leaves() {
        let lobbies = Lobbies::default();
        let (code, [ann, bob, _], mut connections) = three_players(&lobbies);
        let is_owner = |id| gathering(&lobbies, &code, Some(id)).you_are_owner;
        assert!(is_owner(&ann));
        connections.remove(0);
        sleep(secs(29)).await;
        assert!(is_owner(&ann) && !is_owner(&bob));
        sleep(secs(2)).await;
        assert!(is_owner(&bob));

        let ann = lobbies.join(&code, Some(&ann), "Ann").unwrap();
        assert!(!is_owner(&ann));
    }

    #[tokio::test(start_paused = true)]
    async fn a_kicked_player_leaves_at_once_and_may_rejoin() {
        let lobbies = Lobbies::default();
        let (code, [ann, bob, _], _connections) = three_players(&lobbies);
        let seat = gathering(&lobbies, &code, None).players[1].seat;
        lobbies.kick(&code, Some(&ann), seat).unwrap();
        assert_eq!(names(&lobbies, &code), ["Ann", "Cat"]);
        let view = gathering(&lobbies, &code, Some(&bob));
        assert!(view.you_were_kicked && view.your_name.is_none());

        let bob = lobbies.join(&code, Some(&bob), "Bob").unwrap();
        assert_eq!(names(&lobbies, &code), ["Ann", "Cat", "Bob"]);
        assert!(!gathering(&lobbies, &code, Some(&bob)).you_were_kicked);
        // A late click on the old seat must not hit the new one.
        lobbies.kick(&code, Some(&ann), seat).unwrap();
        assert_eq!(names(&lobbies, &code), ["Ann", "Cat", "Bob"]);
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_owner_kicks_and_never_themselves_or_mid_game() {
        let lobbies = Lobbies::default();
        let (code, [ann, bob, _], _connections) = three_players(&lobbies);
        let players = gathering(&lobbies, &code, None).players;
        let kick = |id, player: usize| lobbies.kick(&code, Some(id), players[player].seat);
        assert_eq!(kick(&bob, 2), Err(LobbyError::NotOwner));
        assert_eq!(kick(&ann, 0), Err(LobbyError::CannotKickYourself));
        lobbies.start(&code, Some(&ann)).unwrap();
        assert_eq!(kick(&ann, 1), Err(LobbyError::AlreadyStarted));
    }

    #[tokio::test(start_paused = true)]
    async fn connections_see_each_change() {
        let lobbies = Lobbies::default();
        let (code, ann) = lobbies.create("Ann").unwrap();
        let mut watching = lobbies.connect(&code, None).unwrap();
        assert!(matches!(
            watching.next().await,
            Some(LobbyView::Gathering(_))
        ));
        lobbies.rename(&code, Some(&ann), "Anna").unwrap();
        match watching.next().await {
            Some(LobbyView::Gathering(view)) => assert_eq!(view.players[0].name, "Anna"),
            other => panic!("unexpected view {other:?}"),
        }
        // Ann never connected, so her removal is announced too.
        match watching.next().await {
            Some(LobbyView::Gathering(view)) => assert!(view.players.is_empty()),
            other => panic!("unexpected view {other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn lobbies_expire_twelve_hours_after_creation() {
        let lobbies = Lobbies::default();
        let (code, _) = lobbies.create("Ann").unwrap();
        let mut watching = lobbies.connect(&code, None).unwrap();
        sleep(LOBBY_LIFETIME - secs(1)).await;
        assert!(lobbies.view(&code, None).is_ok());
        sleep(secs(2)).await;
        assert_eq!(
            lobbies.view(&code, None),
            Err(LobbyError::NoSuchLobby)
        );
        watching.next().await; // The first call never waits.
        assert_eq!(watching.next().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn live_codes_are_never_reused() {
        // Enough lobbies that random codes alone would almost surely collide.
        let lobbies = Lobbies::default();
        let created: Vec<_> = (0..6000).map(|_| lobbies.create("Ann").unwrap()).collect();
        for (code, id) in &created {
            assert!(gathering(&lobbies, code, Some(id)).your_name.is_some());
        }
    }

    #[test]
    fn a_code_is_four_letters_or_digits_in_any_case() {
        for typed in ["ab1c", "AB1C", "aB1c"] {
            assert_eq!(typed.parse::<LobbyCode>().unwrap().as_str(), "AB1C");
        }
        for typed in ["", "abc", "abcde", "ab c", "ab/c", "\u{e9}ab", "a\r\nb"] {
            assert_eq!(typed.parse::<LobbyCode>(), Err(LobbyError::NoSuchLobby), "{typed:?}");
        }
        for _ in 0..100 {
            let code = LobbyCode::random();
            assert_eq!(code.as_str().parse(), Ok(code));
        }
    }

    /// What is wrong with the lobby comes first, then with the visitor, then with what they ask.
    #[tokio::test(start_paused = true)]
    async fn only_players_can_act() {
        let lobbies = Lobbies::default();
        let (code, [ann, bob, _], _connections) = three_players(&lobbies);
        let gone: LobbyCode = "GONE".parse().unwrap();
        assert_eq!(lobbies.rename(&gone, None, ""), Err(LobbyError::NoSuchLobby));
        assert_eq!(lobbies.start(&gone, None), Err(LobbyError::NoSuchLobby));
        assert_eq!(lobbies.kick(&gone, None, 0), Err(LobbyError::NoSuchLobby));
        assert_eq!(lobbies.go_to_race(&gone, None, 2), Err(LobbyError::NoSuchLobby));

        let seat = gathering(&lobbies, &code, None).players[1].seat;
        lobbies.kick(&code, Some(&ann), seat).unwrap();
        for visitor in [None, Some(&bob)] {
            let refused = Err(LobbyError::NotAPlayer);
            assert_eq!(lobbies.rename(&code, visitor, "Ann"), refused);
            assert_eq!(lobbies.start(&code, visitor), refused);
            assert_eq!(lobbies.kick(&code, visitor, 0), refused);
            assert_eq!(lobbies.go_to_race(&code, visitor, 2), refused);
        }
    }
}
