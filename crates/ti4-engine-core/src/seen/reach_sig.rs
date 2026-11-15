//! The reach signature of a position: everything `SeatReach::new`, `SeatFleet::new` and the movement hooks read, as a value that two
//! positions share exactly when every seat's movement reach is the same (docs/MCTS_REACH_CACHE.md).
//!
//! The signature is a [`ReachFacts`]: a 64-bit digest of the board (every unit with its owner, kind and damage, command tokens, system
//! flags, planet control and the units on planets: the part that changes most) and a snapshot of everything else the movement rules read
//! (`==`-compared, so a digest collision cannot cause a false hit unless the board digest itself collides). Public information only
//! (the board, the techs, the cards in play); no hand, no deck, no secret.
//!
//! What is read, and where (the invalidation table of the doc):
//! * the board: `SeatReach::new` (enemy ships, own command tokens, own unit types/systems, Aerie Hololattice `TOUCHED`), `SeatFleet::new`
//!   (every own ship and its origin), the hooks of Argent / Saar / Firmament / Mentak / Muaat (units, structures, planets);
//! * the meta: `phase` + the Keleres Law's Order mark (`blanked`), `activation_seq` (every "this activation" stamp), `round` (Nomad),
//!   `active_system`, `ion_storm`, the `FRACTURE_IN_PLAY` flag, `rules_version`;
//! * every player: faction, home system, techs and their exhaustion (Antimass Deflectors, Light-Wave Deflector, Gravity Drive, Valefar
//!   Assimilators), relics and legendary exhaustion (Circlet of the Void, Tempesta), the breakthrough, the leaders' state, the movement
//!   timers (`gravity_drive_used_activation`, `card_timers`), `round_marks` (Dominus Orb);
//! * the faction marks (`marks.tail`: Empyrean Aetherstream / Aetherpassage / Tether, Keleres, Nekro tokens, Ghost, Mentak), the wormhole
//!   tokens, the ingress/breach systems of the explore slice, the Gravleash scratch, the galaxy of the map slice;
//! * the law Shared Research (nebulae passable).

use std::hash::{Hash, Hasher};

use super::Seen;
use crate::containers::{Cow, Set, SortedMap};
use crate::generated::{Breakthrough, Faction, Planet, Relic, System, Technology, Wormhole};
use crate::ids::Seat;
use crate::query::{fleet, laws, reach};
use crate::keys::{Atom, MarkVal};
use crate::state::{CoreState, MAX_PLAYERS, MarkMap, MetaFlags, RoundKind};

/// A fast, order-sensitive 64-bit mixer (FxHash-like; the keys are not adversarial).
#[derive(Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        // A final avalanche so that the low bits are usable as a table index.
        let mut x = self.0;
        x ^= x >> 32;
        x = x.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^ (x >> 29)
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517C_C1B7_2722_0A95);
    }

    fn write_u8(&mut self, v: u8) {
        self.write_u64(u64::from(v));
    }

    fn write_u16(&mut self, v: u16) {
        self.write_u64(u64::from(v));
    }

    fn write_u32(&mut self, v: u32) {
        self.write_u64(u64::from(v));
    }

    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MetaFacts {
    rules_version: u32,
    round: u32,
    /// Only while a rule reads it: the active system (Ghosts' agent stamp, Heaven's Eye of the Firmament / a Nekro copy) ...
    active_system: Option<System>,
    /// ... and, for Lazax Gate Folding (Winnu), the active player and whether a system is active.
    active: Option<(Option<Seat>, bool)>,
    flags: MetaFlags,
    ion_storm: Option<(System, Wormhole)>,
    /// Whether some number in the faction marks equals the activation counter (the "this activation" stamps of the hooks).
    stamped: bool,
    blanked: bool,
    nebulae_passable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlayerFacts {
    seat: Seat,
    faction: crate::generated::Faction,
    home_system: Option<System>,
    /// Owned techs and what the Valefar Assimilators carry (exhaustion is not read by any movement rule).
    tech: (crate::state::TechSet, Vec<(Technology, Technology)>),
    relics: Vec<Relic>,
    legendary_exhausted: Vec<Planet>,
    breakthrough: Option<Breakthrough>,
    /// The timers that stamp an activation, as "is it this activation's": Gravity Drive used, Flank Speed, anomalies ignored, Silence, Dominus Orb.
    now: [bool; 5],
    silence_system: Option<System>,
}

/// The reach-relevant state of a position (see the module doc). `==` is exact except for the board, which is compared by its 64-bit digest.
#[derive(Debug, Clone)]
pub struct ReachFacts {
    /// Per seat: the digest of the board as that seat's movement reads it (own units exactly and own tokens, every seat's unit kinds per system,
    /// the flags, planets); `shared` is the part common to all.
    board: [u64; MAX_PLAYERS],
    meta: MetaFacts,
    players: Vec<PlayerFacts>,
    marks: Cow<MarkMap>,
    ingress: Set<System, 4>,
    breach: Set<System, 4>,
    wormhole_tokens: SortedMap<Wormhole, System, 5>,
    gravleash: SortedMap<System, i32, 4>,
    galaxy: Option<Cow<crate::galaxy::CoreGalaxy>>,
}

impl PartialEq for ReachFacts {
    fn eq(&self, o: &Self) -> bool {
        self.board == o.board
            && self.same_rest(o)
    }
}

impl ReachFacts {
    /// Everything but the board digests.
    #[must_use]
    pub fn same_rest(&self, o: &Self) -> bool {
        self.meta == o.meta
            && self.players == o.players
            && (Cow::ptr_eq(&self.marks, &o.marks) || self.marks == o.marks)
            && self.ingress == o.ingress
            && self.breach == o.breach
            && self.wormhole_tokens == o.wormhole_tokens
            && self.gravleash == o.gravleash
            && match (&self.galaxy, &o.galaxy) {
                (Some(a), Some(b)) => Cow::ptr_eq(a, b) || a == b,
                (None, None) => true,
                _ => false,
            }
    }
}

/// Whether any number inside `vals` equals `seq`.
fn marks_stamped<'a>(vals: impl Iterator<Item = &'a MarkVal>, seq: u32) -> bool {
    fn one(v: &MarkVal, seq: u32) -> bool {
        match v {
            MarkVal::Atom(Atom::Num(n)) => *n == seq,
            MarkVal::Atom(_) => false,
            MarkVal::Rec(items) | MarkVal::List(items) => items.iter().any(|i| one(i, seq)),
        }
    }
    vals.into_iter().any(|v| one(v, seq))
}

impl ReachFacts {
    /// The facts of a state.
    #[must_use]
    pub fn of(core: &CoreState) -> Self {
        let blanked = reach::blanked(core);
        let meta = core.meta();
        let act = meta.activation_seq;
        let stamped = marks_stamped(core.marks().tail.iter().map(|(_, v)| v), act);
        // One pass over the map: `shared` (flags, which unit kinds of which owner stand where, planets) and per seat its own units and tokens.
        let mut shared = Mix::default();
        let mut own: [Mix; MAX_PLAYERS] = std::array::from_fn(|_| Mix::default());
        for (system, cell) in core.board().systems() {
            let units = cell.units.as_slice();
            if units.is_empty() && cell.cmd.0 == 0 && cell.flags.0 == 0 {
                continue;
            }
            let ix = system.index();
            shared.write_usize(ix);
            shared.write_u8(cell.flags.0);
            // The kinds each owner has here (counts are not read by any movement rule; Corsair and the Ghosts' flagship read kinds).
            let mut kinds: [u16; 48] = [0; 48];
            let mut n = 0;
            for p in units {
                let k = (p.owner().0 as u16) << 8 | p.kind().index() as u16;
                if !kinds[..n].contains(&k) && n < kinds.len() {
                    kinds[n] = k;
                    n += 1;
                }
                let o = usize::from(p.owner().0) % MAX_PLAYERS;
                own[o].write_usize(ix);
                p.hash(&mut own[o]);
            }
            kinds[..n].sort_unstable();
            for k in &kinds[..n] {
                shared.write_u16(*k);
            }
            shared.write_u8(0xFE);
            for seat in cell.cmd.iter() {
                let o = usize::from(seat.0) % MAX_PLAYERS;
                own[o].write_usize(ix);
                own[o].write_u8(0xCC);
            }
        }
        shared.write_u8(0xFF);
        // Planets: control, every structure exactly, and of the ground forces only which seats have any (they never block or move a ship;
        // "a system holds one of my units" reads the presence).
        for (planet, cell) in core.board().planets() {
            let units = cell.units.as_slice();
            if units.is_empty() && cell.control.is_none() && cell.placed_in.is_none() {
                continue;
            }
            planet.index().hash(&mut shared);
            cell.control.map(|s| s.0).hash(&mut shared);
            cell.placed_in.map(|s| s.index()).hash(&mut shared);
            let mut ground = 0u16;
            for p in units {
                if fleet::is_ground_force(p.kind()) {
                    ground |= 1 << p.owner().0;
                } else {
                    p.hash(&mut shared);
                }
            }
            ground.hash(&mut shared);
        }
        let shared = shared.finish();
        let board: [u64; MAX_PLAYERS] = std::array::from_fn(|i| {
            let mut m = Mix(shared);
            m.write_u64(own[i].finish());
            m.finish()
        });
        let players = core
            .players()
            .iter()
            .map(|p| PlayerFacts {
                seat: p.seat,
                faction: p.faction,
                home_system: p.home_system,
                tech: (p.tech.owned, p.tech.assimilated.iter().map(|(a, b)| (*a, *b)).collect()),
                relics: p.cards.relics.as_slice().to_vec(),
                legendary_exhausted: p.cards.legendary_exhausted.iter().map(|(k, ())| *k).collect(),
                breakthrough: p.cards.breakthrough,
                now: [
                    p.timers.gravity_drive_used_activation.is(act),
                    p.card_timers.move_bonus_activation.is(act),
                    p.card_timers.anomalies_ignored_activation.is(act),
                    p.card_timers.silence_activation.is(act),
                    p.round_marks.contains(RoundKind::DominusOrb, act),
                ],
                silence_system: p.card_timers.silence_system,
            })
            .collect();
        Self {
            board,
            meta: MetaFacts {
                rules_version: meta.rules_version,
                round: meta.round,
                active_system: if stamped || core.players().iter().any(|p| matches!(p.faction, Faction::TheFirmament | Faction::TheNekroVirus)) { meta.active_system } else { None },
                active: core.players().iter().any(|p| reach::technology_text(core, p.seat, Technology::LazaxGateFolding)).then_some((meta.active, meta.active_system.is_none())),
                flags: MetaFlags(meta.flags.0 & MetaFlags::FRACTURE_IN_PLAY),
                ion_storm: meta.ion_storm,
                stamped,
                blanked,
                nebulae_passable: laws::nebulae_passable(core, blanked),
            },
            players,
            marks: core.marks().tail.clone(),
            ingress: core.explore().ingress,
            breach: core.explore().breach,
            wormhole_tokens: core.explore().wormhole_tokens.clone(),
            gravleash: core.transient().movement.gravleash_move_values.clone(),
            galaxy: core.map().galaxy.clone(),
        }
    }

    /// A 64-bit digest of the facts (the key of a table; equality is [`PartialEq`]). The non-board part is hashed through its `Debug` text,
    /// so this is for keys and measurements, not for the hot path of a lookup that already has the facts to compare.
    #[must_use]
    pub fn digest(&self) -> u64 {
        let mut h = Mix::default();
        self.board.hash(&mut h);
        format!("{:?}{:?}", self.meta, self.players).hash(&mut h);
        format!("{:?}{:?}{:?}{:?}", self.ingress, self.breach, self.wormhole_tokens, self.gravleash).hash(&mut h);
        format!("{:?}", self.marks).hash(&mut h);
        h.finish()
    }

    /// A digest of everything seat `seat`'s reach depends on (its board digest and the rest; the key of its table).
    #[must_use]
    pub fn seat_digest(&self, seat: Seat) -> u64 {
        let mut h = Mix::default();
        h.write_u64(self.board_of(seat));
        format!("{:?}{:?}{:?}{:?}{:?}{:?}{:?}", self.meta, self.players, self.marks, self.ingress, self.breach, self.wormhole_tokens, self.gravleash).hash(&mut h);
        h.finish()
    }

    /// The board digest as seat `seat`'s movement reads it.
    #[must_use]
    pub fn board_of(&self, seat: Seat) -> u64 {
        self.board[usize::from(seat.0) % MAX_PLAYERS]
    }

    /// The digests of the parts `(board, meta, players, marks+explore+scratch)` (diagnostics: which part changed).
    #[must_use]
    pub fn part_digests(&self) -> [u64; 4] {
        let d = |s: String| {
            let mut h = Mix::default();
            s.hash(&mut h);
            h.finish()
        };
        [
            d(format!("{:?}", self.board)),
            d(format!("{:?}", self.meta)),
            d(format!("{:?}", self.players)),
            d(format!("{:?}{:?}{:?}{:?}{:?}", self.marks, self.ingress, self.breach, self.wormhole_tokens, self.gravleash)),
        ]
    }
}

impl ReachFacts {
    /// Named digests of the single components (diagnostics: which part of the facts changed between two positions).
    #[must_use]
    pub fn fine_digests(&self) -> Vec<(String, u64)> {
        let d = |s: String| {
            let mut h = Mix::default();
            s.hash(&mut h);
            h.finish()
        };
        let m = &self.meta;
        let mut v = vec![
            ("board".to_owned(), d(format!("{:?}", self.board))),
            ("m.round".to_owned(), u64::from(m.round)),
            ("m.stamped".to_owned(), u64::from(m.stamped)),
            ("m.active_system".to_owned(), d(format!("{:?}{:?}", m.active_system, m.active))),
            ("m.blanked_nebulae".to_owned(), u64::from(m.blanked) * 2 + u64::from(m.nebulae_passable)),
            ("marks".to_owned(), d(format!("{:?}", self.marks))),
            ("explore".to_owned(), d(format!("{:?}{:?}{:?}", self.ingress, self.breach, self.wormhole_tokens))),
            ("gravleash".to_owned(), d(format!("{:?}", self.gravleash))),
        ];
        for (i, p) in self.players.iter().enumerate() {
            v.push((format!("p{i}.tech"), d(format!("{:?}", p.tech))));
            v.push((format!("p{i}.cards"), d(format!("{:?}{:?}{:?}", p.relics, p.legendary_exhausted, p.breakthrough))));
            v.push((format!("p{i}.now"), d(format!("{:?}{:?}", p.now, p.silence_system))));
        }
        v
    }
}

impl Seen<'_> {
    /// The reach signature of the position (see [`ReachFacts`]).
    #[must_use]
    pub fn reach_facts(&self) -> ReachFacts {
        ReachFacts::of(self.st())
    }
}

