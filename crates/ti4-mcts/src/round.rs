//! The round-deep search (user decision 2026-11-08, an experiment next to the default search): the tree branches only on the **major**
//! decisions, the minor ones are played by the policy, and the lines run to the end of the round.
//!
//! **Major (tree) decisions**, [`MAJOR`] / [`is_major`]: every tree kind of `ti4_mcts_features::kind` except unit movement:
//!
//! | kind | ask |
//! |---|---|
//! | `Draft` | strategy card pick |
//! | `Menu` | tactical action, strategic action, pass, component actions |
//! | `Closing` | end the turn / take the second action |
//! | `Activate` | which system to activate (hard-filtered as in the default search) |
//! | `Score` | public and secret scoring |
//! | `Imperial` | Imperial's point |
//! | `PeaceAccords`, `AgentPlanet`, `AgentInfantry` | Xxcha's annexation, Ggrocuto Rinn's planet and infantry questions |
//! | `Secondary`, `Research`, `Construct` | follow a secondary (Leadership: its purchase), which technology, where Construction builds |
//!
//! **Minor decisions** are never branched on: `Move` (one hull per ask, canonical order) is answered by the evaluator's top candidate
//! (`minor=policy`, the net's argmax; `minor=rule`: the rule bot); everything that is no tree kind (retreats, bombardment, the small
//! asks, production) stays with the rule bot as in the default search. Opponents' major decisions are tree nodes too (max^n over the
//! four seats), their minor ones are played the same way.
//!
//! **Horizon** (`horizon=round`): the first tree question of a later round than the root's (the next strategy phase, after the status
//! phase) is a leaf valued by the evaluator's 4-seat vector; the end of the game is exact. `horizon=none`: no horizon.
//!
//! **Leaf** (`leaf=net`): a new major node backs up the evaluator's value at that node; the lines reach the horizon only when the tree
//! does. `leaf=policy`: a new major node backs up the value of a greedy line from it (every decision by the evaluator's top candidate)
//! to the horizon or the end, so every simulation's line reaches the end of the round.
//!
//! **Combat dice**: sampled once per line from the search's own stream (keyed by the node), except rolls of at least `chance` dice
//! (`chance=N`), which stay hit-count chance nodes (default: none).
//!
//! **Selection**: the root keeps Gumbel-top-k + sequential halving (the agent's `m`); below the root PUCT on a sharpened prior
//! `softmax(logits / temp)` over the top-k candidates by prior, widened progressively ([`RoundCfg::widened`]), so the simulations
//! follow the policy's line and go deep.
//!
//! When the real question is a minor one (a `Move`), the agent searches it with the default search as before, so the agent still plays
//! complete games. Round-mode trees are not reused between decisions.
//!
//! Spec keys on the `mcts:` agent: `mode=round,k=4,c=1.0,temp=1.0,horizon=round,leaf=net,minor=policy,chance=0` ([`RoundCfg::set`]).

use ti4_chance::{Kind, Request};
use ti4_mcts_features::kind::TreeKind;

/// The major tree kinds: every old tree kind but `Move`, and of the new kinds of docs/MCTS_NEWKINDS.md the Jol-Nar hero (user
/// 2026-11-15); the other new kinds (Diplomacy's system, targets, retreats, Doctor Sucaban) are minor here (inside a round tree the policy
/// answers them; at the real root the default search with their own budget). The token split (docs/MCTS_TOKENSPLIT.md) is minor too: at
/// the status phase the round horizon (the next strategy phase) comes right after it, so a round tree would be one ply of leaf values,
/// the default search's; inside an action-phase round tree it would only split the visits just before the horizon.
pub const MAJOR: [TreeKind; 13] = [
    TreeKind::Draft,
    TreeKind::Menu,
    TreeKind::Closing,
    TreeKind::Activate,
    TreeKind::Score,
    TreeKind::Imperial,
    TreeKind::PeaceAccords,
    TreeKind::AgentPlanet,
    TreeKind::AgentInfantry,
    TreeKind::Secondary,
    TreeKind::Research,
    TreeKind::Construct,
    TreeKind::JolnarHero,
];

/// Whether a tree kind is a major decision (the one place that says so).
#[must_use]
pub const fn is_major(kind: TreeKind) -> bool {
    if kind.is_new() {
        return matches!(kind, TreeKind::JolnarHero);
    }
    !matches!(kind, TreeKind::Move)
}

/// What a new node backs up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaf {
    /// The evaluator's value at the node.
    Net,
    /// The value at the end of a greedy policy line from the node to the horizon.
    Policy,
}

/// Who answers the minor questions inside the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Minor {
    /// The evaluator's top candidate.
    Policy,
    /// The rule bot (seeded by the node).
    Rule,
}

/// Where the lines stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Horizon {
    /// The first tree question of a later round than the root's.
    Round,
    /// The end of the game.
    None,
}

/// The round mode's knobs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundCfg {
    /// Candidates selectable below the root before widening.
    pub k: usize,
    /// PUCT's constant.
    pub c_puct: f32,
    /// The prior's temperature (below 1: sharper than the net).
    pub temp: f32,
    pub horizon: Horizon,
    pub leaf: Leaf,
    pub minor: Minor,
    /// Rolls of at least this many dice are chance nodes (0: none, every roll sampled).
    pub chance_dice: u8,
    /// The horizon in rounds (1: the end of the root's round; 2: the end of the next one; `hrounds=` key).
    pub rounds: u32,
}

impl Default for RoundCfg {
    fn default() -> Self {
        Self { k: 4, c_puct: 1.0, temp: 1.0, horizon: Horizon::Round, leaf: Leaf::Net, minor: Minor::Policy, chance_dice: 0, rounds: 1 }
    }
}

impl RoundCfg {
    /// Set a spec key (`k`, `c`, `temp`, `horizon`, `leaf`, `minor`, `chance`). `Ok(false)`: not a round key.
    ///
    /// # Errors
    /// A bad value.
    pub fn set(&mut self, k: &str, v: &str) -> Result<bool, String> {
        let bad = |e: &dyn std::fmt::Display| format!("{k}={v}: {e}");
        match k {
            "k" => self.k = v.parse::<usize>().map_err(|e| bad(&e))?.max(1),
            "c" => self.c_puct = v.parse().map_err(|e| bad(&e))?,
            "temp" => self.temp = v.parse::<f32>().map_err(|e| bad(&e))?.max(1e-3),
            "horizon" => {
                self.horizon = match v {
                    "round" => Horizon::Round,
                    "none" => Horizon::None,
                    _ => return Err(bad(&"want round or none")),
                }
            }
            "leaf" => {
                self.leaf = match v {
                    "net" => Leaf::Net,
                    "policy" => Leaf::Policy,
                    _ => return Err(bad(&"want net or policy")),
                }
            }
            "minor" => {
                self.minor = match v {
                    "policy" => Minor::Policy,
                    "rule" => Minor::Rule,
                    _ => return Err(bad(&"want policy or rule")),
                }
            }
            "chance" => self.chance_dice = v.parse().map_err(|e| bad(&e))?,
            "hrounds" => self.rounds = v.parse::<u32>().map_err(|e| bad(&e))?.max(1),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Whether a roll is a chance node (a hit-threshold roll of at least `chance_dice` dice; with 0 none is).
    #[must_use]
    pub const fn is_chance_node(&self, req: &Request) -> bool {
        match req.kind {
            Kind::Dice { n, hits_on: Some(_), .. } => self.chance_dice > 0 && n >= self.chance_dice,
            _ => false,
        }
    }

    /// Whether a position of round `round` lies past the horizon of a root of round `root`.
    #[must_use]
    pub const fn past_horizon(&self, round: u32, root: u32) -> bool {
        matches!(self.horizon, Horizon::Round) && round >= root + self.rounds
    }

    /// The candidates selectable at a node with `visits` (sum of its children's visits) out of `total`: `k`, one more each time the
    /// visits reach `k * 2^j` (`j >= 1`: `2k`, `4k`, `8k`, ...), at most `total`.
    #[must_use]
    pub fn widened(&self, visits: u32, total: usize) -> usize {
        let k = self.k.max(1);
        let mut allowed = k;
        let mut at = 2 * k as u64;
        while u64::from(visits) >= at && allowed < total {
            allowed += 1;
            at *= 2;
        }
        allowed.min(total)
    }

    /// PUCT below the root: over the `widened` candidates of highest prior `softmax(logits / temp)` (ties: the lower index), not dead,
    /// `argmax q(a) + c * prior(a) * sqrt(1 + N) / (1 + n(a))` with `q` the completed Q (unvisited: the node's mixed value).
    #[must_use]
    pub fn select(&self, logits: &[f32], n: &[u32], q: &[f32], dead: &[bool]) -> Option<usize> {
        let scaled: Vec<f32> = logits.iter().map(|l| l / self.temp).collect();
        let prior = crate::gumbel::softmax(&scaled);
        let mut order: Vec<usize> = (0..prior.len()).collect();
        order.sort_by(|a, b| prior[*b].total_cmp(&prior[*a]).then(a.cmp(b)));
        let sum_n: u32 = n.iter().sum();
        let allowed = self.widened(sum_n, order.len());
        let root_n = (1.0 + sum_n as f32).sqrt();
        order
            .into_iter()
            .filter(|a| !dead[*a])
            .take(allowed)
            .map(|a| (a, q[a] + self.c_puct * prior[a] * root_n / (1.0 + n[a] as f32)))
            .max_by(|x, y| x.1.total_cmp(&y.1).then(y.0.cmp(&x.0)))
            .map(|(a, _)| a)
    }
}

/// The index of the largest value (ties: the lower index; empty: 0).
#[must_use]
pub fn argmax(x: &[f32]) -> usize {
    (0..x.len()).max_by(|a, b| x[*a].total_cmp(&x[*b]).then(b.cmp(a))).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ti4_chance::Domain;

    #[test]
    fn the_major_set_is_every_tree_kind_but_movement() {
        for k in TreeKind::ALL {
            assert_eq!(is_major(k), MAJOR.contains(&k), "{k:?}");
        }
        assert!(!is_major(TreeKind::Move));
        assert_eq!(MAJOR.len(), ti4_mcts_features::kind::BASE_KINDS - 1 + 1, "the old kinds but Move, and the Jol-Nar hero");
        assert!(is_major(TreeKind::JolnarHero) && !is_major(TreeKind::Target) && !is_major(TreeKind::JolnarAgent) && !is_major(TreeKind::TokenSplit));
    }

    #[test]
    fn widening_and_selection_stay_in_the_top_k() {
        let r = RoundCfg::default();
        assert_eq!(r.widened(0, 10), 4);
        assert_eq!(r.widened(7, 10), 4);
        assert_eq!(r.widened(8, 10), 5);
        assert_eq!(r.widened(16, 10), 6);
        assert_eq!(r.widened(1 << 20, 10), 10);
        assert_eq!(r.widened(100, 2), 2);
        // Six candidates, priors descending by index 5..0; nothing visited: the top prior; with its Q low and many visits, the next ones,
        // never one outside the top 4 while the node has fewer than 8 visits.
        let logits = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
        let dead = [false; 6];
        assert_eq!(r.select(&logits, &[0; 6], &[0.5; 6], &dead), Some(5));
        let n = [0, 0, 0, 0, 0, 7];
        let q = [0.9, 0.9, 0.5, 0.5, 0.5, 0.0];
        let a = r.select(&logits, &n, &q, &dead).unwrap();
        assert!((2..5).contains(&a), "{a}");
        let mut dead2 = dead;
        dead2[5] = true;
        assert_eq!(r.select(&logits, &[0; 6], &[0.5; 6], &dead2), Some(4));
        assert_eq!(argmax(&[1.0, 3.0, 3.0]), 1);
    }

    #[test]
    fn only_big_rolls_are_chance_nodes() {
        let roll = |n| Request::new(Domain::Dice, Kind::Dice { n, sides: 10, hits_on: Some(6) });
        let mut r = RoundCfg::default();
        assert!(!r.is_chance_node(&roll(12)));
        r.chance_dice = 6;
        assert!(r.is_chance_node(&roll(6)) && !r.is_chance_node(&roll(5)));
        assert!(!r.is_chance_node(&Request::new(Domain::Dice, Kind::Index { n: 4 })));
        assert!(r.set("leaf", "policy").unwrap() && r.leaf == Leaf::Policy);
        assert!(!r.set("sims", "1").unwrap());
        assert!(r.set("horizon", "x").is_err());
    }
}
