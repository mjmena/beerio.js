# Beerio

A party companion for Mario Kart drinking games. It hands out missions and loadouts, and runs Traitor Mode for a group.

## Language

### Missions and draws

**Seed**:
The text in a link that decides its draw. Everyone who opens the link sees the same draw, until the missions themselves are edited.

**Draw**:
What a seed picks for one mode: two solo missions, a co-op mission or a loadout.
_Avoid_: Roll, pick, result

**Loadout**:
A racer, kart, wheels and glider to play with.
_Avoid_: Build, kit, randomizer

**Grand Prix mission**:
A co-op mission that lasts a whole Grand Prix. Some bring a race mission with them.

**Race mission**:
A co-op mission that lasts a single race.
_Avoid_: Nested mission, single, co-op single

### Missions

**Mission**:
A challenge to complete while playing Mario Kart. It is for solo play, a co-op Grand Prix or a co-op single race.
_Avoid_: Task, quest

**Seed**:
The text in a link that decides what is drawn. The same seed always gives the same draw, so everyone who opens a shared link sees the same thing.
_Avoid_: Room, game ID

**Draw**:
The missions or loadout that a seed picks, with any random extras they need, such as an item or a race number.
_Avoid_: Roll, result, reroll

**Loadout**:
A racer, kart, wheels and glider to play with.
_Avoid_: Build, combo, setup

### Traitor Mode

**Lobby**:
A group of players gathered for one game of Traitor Mode. Its list of players is fixed once the game starts.
_Avoid_: Room, game room

**Lobby code**:
The four characters that identify a lobby and are shared to invite people.
_Avoid_: Room ID, room code, share code

**Player**:
A person who has joined a lobby. Their name is a label, unique within the lobby, and not their identity.
_Avoid_: User, member

**Owner**:
The player who can start the game and kick others. This is the lobby's creator, or the longest-present player once the creator has left.
_Avoid_: Host, admin, leader

**Away**:
Describes a player who has lost their connection but still holds their place in the lobby.
_Avoid_: Offline, disconnected, inactive

**Kick**:
The owner's removal of a player before the game starts. A kicked player may join again.
_Avoid_: Ban, remove

**Traitor**:
The one player secretly chosen, when the game starts, to sabotage the mission.
_Avoid_: Impostor, saboteur

**Innocent**:
Any player in a started game who is not the Traitor.
_Avoid_: Crewmate, loyal player
