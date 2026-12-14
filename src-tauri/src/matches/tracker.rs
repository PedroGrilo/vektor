//! Turns the stream of Game State Integration payloads into finished matches.
//! Pure logic (no I/O) so it can be tested with recorded payloads.
//!
//! Only the local player's numbers count: when they are dead the game sends the
//! spectated player in `player`, recognised by a steamid different from the
//! provider's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Deserialize)]
pub struct Payload {
    pub provider: Option<Provider>,
    pub map: Option<MapState>,
    pub round: Option<RoundState>,
    pub player: Option<Player>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Provider {
    pub steamid: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct MapState {
    pub mode: Option<String>,
    pub name: Option<String>,
    /// warmup | live | intermission | gameover
    pub phase: Option<String>,
    pub round: Option<u32>,
    pub team_ct: Option<Team>,
    pub team_t: Option<Team>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Team {
    pub score: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
pub struct RoundState {
    /// freezetime | live | over
    pub phase: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Player {
    pub steamid: Option<String>,
    /// CT | T
    pub team: Option<String>,
    pub state: Option<PlayerState>,
    pub match_stats: Option<MatchStats>,
}

#[derive(Debug, Default, Deserialize)]
pub struct PlayerState {
    pub round_kills: Option<u32>,
    pub round_killhs: Option<u32>,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct MatchStats {
    pub kills: Option<i32>,
    pub assists: Option<i32>,
    pub deaths: Option<i32>,
    pub mvps: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MatchRecord {
    pub id: String,
    /// end of the match, ISO 8601
    pub date: String,
    pub map: String,
    pub mode: String,
    pub duration_s: u64,
    /// win | loss | tie | left (quit before the end)
    pub result: String,
    pub score_us: u32,
    pub score_them: u32,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub mvps: i32,
    pub headshots: u32,
    /// rounds with 3, 4 and 5+ kills
    pub multi: [u32; 3],
    pub avg_fps: Option<f64>,
    pub p1_fps: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiveMatch {
    pub map: String,
    pub mode: String,
    pub phase: String,
    pub round: u32,
    pub score_us: u32,
    pub score_them: u32,
    pub kills: i32,
    pub deaths: i32,
    pub headshots: u32,
}

struct Current {
    map: String,
    mode: String,
    phase: String,
    started: u64,
    last_seen: u64,
    team: Option<String>,
    ct: u32,
    t: u32,
    round: u32,
    stats: MatchStats,
    /// map round number -> best (kills, headshots) seen for us in it
    rounds: BTreeMap<u32, (u32, u32)>,
}

impl Current {
    fn scores(&self) -> (u32, u32) {
        match self.team.as_deref() {
            Some("T") => (self.t, self.ct),
            _ => (self.ct, self.t),
        }
    }

    fn finish(self, ended_normally: bool, now: u64) -> MatchRecord {
        let (us, them) = self.scores();
        let result = if !ended_normally {
            "left"
        } else if us > them {
            "win"
        } else if us < them {
            "loss"
        } else {
            "tie"
        };
        let mut multi = [0u32; 3];
        let mut headshots = 0;
        for &(k, hs) in self.rounds.values() {
            headshots += hs;
            match k {
                3 => multi[0] += 1,
                4 => multi[1] += 1,
                k if k >= 5 => multi[2] += 1,
                _ => {}
            }
        }
        MatchRecord {
            id: String::new(),
            date: String::new(),
            map: self.map,
            mode: self.mode,
            duration_s: now.saturating_sub(self.started),
            result: result.into(),
            score_us: us,
            score_them: them,
            kills: self.stats.kills.unwrap_or(0),
            deaths: self.stats.deaths.unwrap_or(0),
            assists: self.stats.assists.unwrap_or(0),
            mvps: self.stats.mvps.unwrap_or(0),
            headshots,
            multi,
            avg_fps: None,
            p1_fps: None,
        }
    }
}

#[derive(Default)]
pub struct Tracker {
    cur: Option<Current>,
}

/// A match that ended with fewer rounds than this (a warmup, a quick leave) is not kept.
const MIN_ROUNDS: u32 = 3;

impl Tracker {
    /// Feed one payload received at unix time `now`. Returns a match that just ended.
    pub fn feed(&mut self, p: &Payload, now: u64) -> Option<MatchRecord> {
        let Some(map) = p.map.as_ref().filter(|m| m.name.is_some()) else {
            // Back in the menu: whatever was running is over.
            return self.end(false, now);
        };
        let name = map.name.clone().unwrap_or_default();
        let mode = map.mode.clone().unwrap_or_default();
        let phase = map.phase.clone().unwrap_or_default();
        let mut done = None;
        if self.cur.as_ref().is_some_and(|c| c.map != name || c.mode != mode) {
            done = self.end(false, now);
        }
        if phase == "warmup" {
            // Warmup restarts the match on the same map (a new game after gameover).
            if let Some(c) = &self.cur
                && c.phase != "warmup"
            {
                let ended = c.phase == "gameover";
                done = done.or(self.end(ended, now));
            }
        }
        let c = self.cur.get_or_insert_with(|| Current {
            map: name,
            mode,
            phase: String::new(),
            started: now,
            last_seen: now,
            team: None,
            ct: 0,
            t: 0,
            round: 0,
            stats: MatchStats::default(),
            rounds: BTreeMap::new(),
        });
        c.last_seen = now;
        c.ct = map.team_ct.as_ref().and_then(|t| t.score).unwrap_or(c.ct);
        c.t = map.team_t.as_ref().and_then(|t| t.score).unwrap_or(c.t);
        c.round = map.round.unwrap_or(c.round);
        let me = p.provider.as_ref().and_then(|pr| pr.steamid.as_deref());
        if let Some(pl) = &p.player
            && me.is_some()
            && pl.steamid.as_deref() == me
        {
            if let Some(team) = &pl.team {
                c.team = Some(team.clone());
            }
            if let Some(ms) = &pl.match_stats {
                c.stats = ms.clone();
            }
            // Only while the round is being played: map.round already counts
            // the next round once this one is "over", before round_kills resets.
            let round_live = p.round.as_ref().and_then(|r| r.phase.as_deref()) == Some("live");
            if phase == "live"
                && round_live
                && let Some(st) = &pl.state
            {
                // round_kills resets each round; keep the best value seen per round.
                let r = c.rounds.entry(c.round).or_default();
                r.0 = r.0.max(st.round_kills.unwrap_or(0));
                r.1 = r.1.max(st.round_killhs.unwrap_or(0));
            }
        }
        c.phase = phase;
        done
    }

    /// The game stopped talking (closed or crashed).
    pub fn close(&mut self, now: u64) -> Option<MatchRecord> {
        let ended = self.cur.as_ref().is_some_and(|c| c.phase == "gameover");
        self.end(ended, now)
    }

    /// Seconds since the last payload of the current match.
    pub fn idle_for(&self, now: u64) -> Option<u64> {
        self.cur.as_ref().map(|c| now.saturating_sub(c.last_seen))
    }

    fn end(&mut self, ended_normally: bool, now: u64) -> Option<MatchRecord> {
        let c = self.cur.take()?;
        let ended_normally = ended_normally || c.phase == "gameover";
        if c.ct + c.t < MIN_ROUNDS {
            return None;
        }
        let end = if ended_normally { now } else { c.last_seen };
        Some(c.finish(ended_normally, end))
    }

    pub fn live(&self) -> Option<LiveMatch> {
        let c = self.cur.as_ref()?;
        let (us, them) = c.scores();
        Some(LiveMatch {
            map: c.map.clone(),
            mode: c.mode.clone(),
            phase: c.phase.clone(),
            round: c.round,
            score_us: us,
            score_them: them,
            kills: c.stats.kills.unwrap_or(0),
            deaths: c.stats.deaths.unwrap_or(0),
            headshots: c.rounds.values().map(|r| r.1).sum(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "76561198000000001";

    fn p(map: Option<(&str, u32, u32, u32)>, player: Option<(&str, u32, u32, i32, i32)>) -> Payload {
        p_phase("live", map, player)
    }

    fn p_phase(phase: &str, map: Option<(&str, u32, u32, u32)>, player: Option<(&str, u32, u32, i32, i32)>) -> Payload {
        let mut json = format!(r#"{{"provider":{{"steamid":"{ME}","timestamp":1}},"round":{{"phase":"live"}}"#);
        if let Some((name, round, ct, t)) = map {
            json += &format!(
                r#","map":{{"mode":"competitive","name":"{name}","phase":"{phase}","round":{round},"team_ct":{{"score":{ct}}},"team_t":{{"score":{t}}}}}"#
            );
        }
        if let Some((sid, rk, rhs, kills, deaths)) = player {
            json += &format!(
                r#","player":{{"steamid":"{sid}","team":"CT","state":{{"round_kills":{rk},"round_killhs":{rhs}}},"match_stats":{{"kills":{kills},"assists":1,"deaths":{deaths},"mvps":2,"score":30}}}}"#
            );
        }
        json += "}";
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn full_match_win() {
        let mut t = Tracker::default();
        assert!(t.feed(&p_phase("warmup", Some(("de_mirage", 0, 0, 0)), Some((ME, 0, 0, 0, 0))), 100).is_none());
        // round 0: 3 kills, 2 HS
        t.feed(&p(Some(("de_mirage", 0, 0, 0)), Some((ME, 1, 1, 1, 0))), 110);
        t.feed(&p(Some(("de_mirage", 0, 0, 0)), Some((ME, 3, 2, 3, 0))), 120);
        // round 1: we die, spectated player's numbers must be ignored
        t.feed(&p(Some(("de_mirage", 1, 1, 0)), Some(("other", 5, 5, 20, 1))), 130);
        // round 2: 5 kills
        t.feed(&p(Some(("de_mirage", 2, 1, 1)), Some((ME, 5, 1, 8, 1))), 140);
        let live = t.live().unwrap();
        assert_eq!((live.kills, live.headshots, live.score_us), (8, 3, 1));
        t.feed(&p_phase("gameover", Some(("de_mirage", 3, 13, 7)), Some((ME, 0, 0, 8, 1))), 2000);
        // back to the menu ends it
        let m = t.feed(&Payload::default(), 2010).unwrap();
        assert_eq!(m.result, "win");
        assert_eq!((m.score_us, m.score_them), (13, 7));
        assert_eq!((m.kills, m.deaths, m.assists, m.mvps), (8, 1, 1, 2));
        assert_eq!(m.headshots, 3);
        assert_eq!(m.multi, [1, 0, 1]);
        assert_eq!(m.duration_s, 1910);
        assert!(t.live().is_none());
    }

    #[test]
    fn leaving_early_is_left_not_loss() {
        let mut t = Tracker::default();
        t.feed(&p(Some(("de_inferno", 5, 2, 3)), Some((ME, 0, 0, 4, 3))), 100);
        let m = t.feed(&p(Some(("de_nuke", 0, 0, 0)), None), 500).unwrap();
        assert_eq!((m.map.as_str(), m.result.as_str(), m.duration_s), ("de_inferno", "left", 0));
        assert_eq!(t.live().unwrap().map, "de_nuke");
    }

    #[test]
    fn warmup_only_is_dropped() {
        let mut t = Tracker::default();
        t.feed(&p_phase("warmup", Some(("de_dust2", 0, 0, 0)), None), 100);
        assert!(t.feed(&Payload::default(), 200).is_none());
        assert!(t.close(300).is_none());
    }

    #[test]
    fn new_game_on_same_map_after_gameover() {
        let mut t = Tracker::default();
        t.feed(&p(Some(("de_anubis", 10, 9, 13)), Some((ME, 0, 0, 10, 15))), 100);
        t.feed(&p_phase("gameover", Some(("de_anubis", 22, 9, 13)), None), 200);
        let m = t.feed(&p_phase("warmup", Some(("de_anubis", 0, 0, 0)), None), 300).unwrap();
        assert_eq!(m.result, "loss");
        assert!(t.live().is_some());
    }

    #[test]
    fn kills_after_round_over_are_not_counted_twice() {
        let mut t = Tracker::default();
        t.feed(&p(Some(("de_ancient", 0, 0, 0)), Some((ME, 2, 2, 2, 0))), 100);
        // round over: map.round already 1, round_kills still 2
        let over: Payload = serde_json::from_str(&format!(
            r#"{{"provider":{{"steamid":"{ME}"}},"round":{{"phase":"over"}},"map":{{"mode":"competitive","name":"de_ancient","phase":"live","round":1,"team_ct":{{"score":1}},"team_t":{{"score":0}}}},"player":{{"steamid":"{ME}","team":"CT","state":{{"round_kills":2,"round_killhs":2}}}}}}"#
        ))
        .unwrap();
        t.feed(&over, 110);
        t.feed(&p(Some(("de_ancient", 1, 1, 0)), Some((ME, 0, 0, 2, 0))), 120);
        assert_eq!(t.live().unwrap().headshots, 2);
    }

    #[test]
    fn untrusted_payloads_parse() {
        let v: Payload = serde_json::from_str(r#"{"map":{"name":5}}"#).unwrap_or_default();
        assert!(v.map.is_none());
        let v: Payload = serde_json::from_str(r#"{"weird":true,"map":{"name":"de_x","extra":[1]}}"#).unwrap();
        assert_eq!(v.map.unwrap().name.as_deref(), Some("de_x"));
    }
}
