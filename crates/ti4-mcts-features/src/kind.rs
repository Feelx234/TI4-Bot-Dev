//! Which asks the search decides (docs/MCTS_BOT_PLAN.md 2.2) and a stable name per ask kind.

use std::cell::Cell;

use ti4_engine_core::choice::{cards, combat, leaders, legendary, objectives, reaction, relic, strategy, tactical, turn, Ask, Choice, Opt};

/// The ask kinds the tree decides; every other ask is answered by the rule bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TreeKind {
    /// `Strategy(Draft)`.
    Draft,
    /// `Turn(ActionMenu)`: tactical, strategic, pass, component actions.
    Menu,
    /// `Turn(Closing)`: end the turn (or take the second action).
    Closing,
    /// `Tactical(Activate)` and Thunder's Edge Warfare's free tactical action (`Strategy(TeWarfareTactical)`), hard-filtered
    /// ([`crate::filter`]).
    Activate,
    /// `Tactical(Move)`: one hull per ask, or done.
    Move,
    /// `Objectives(Score)`: public and secret scoring.
    Score,
    /// `Strategy(ImperialScore)`.
    Imperial,
    /// `Strategy(PeaceAccords)`: Xxcha's annexation after Diplomacy (a planet, or decline). Lane selfplay-3 (user 2026-11-08: the rule
    /// bot of version 6 picked it at random).
    PeaceAccords,
    /// `Leaders(XxchaPlanet)`: Ggrocuto Rinn's "ready which planet" (the use itself is an action-menu option, [`Self::Menu`]).
    AgentPlanet,
    /// `Leaders(XxchaInfantry)`: Ggrocuto Rinn's "remove 1 infantry from that planet?" (offered only when the removal applies; the
    /// rules version decides whose infantry, the features name the option either way).
    AgentInfantry,
    /// `Strategy(Follow)` and Galactic Crisis Pact's `Strategy(CrisisPact)`: follow a strategy card's secondary or not (a strategy token
    /// when it costs one; a faction's token-free waiver). Lane selfplay-3 (user 2026-11-08: secondaries are major decisions; Leadership's
    /// follow question is its purchase question).
    Secondary,
    /// `Strategy(ResearchTechnology)`: which technology (Technology's primary and secondary, and the other researches).
    Research,
    /// `Strategy(PlaceStructure)`: where Construction places a structure (primary and secondary). Payments, token splits and the other
    /// follow-up details stay with the rule bot.
    Construct,
    // ---- The kinds of docs/MCTS_NEWKINDS.md (user decision 2026-11-15), appended (never reorder): searched only by a net whose header
    // knows them ([`known`], `dims.kinds`), and only at the searching seat's own questions ([`tree_kind_of`]).
    /// `Strategy(DiplomacySystem)`: Diplomacy's primary, the system the other seats get a command token in.
    Diplomacy,
    /// `Leaders(JolnarSwap)`: Rin, the Masters' Legacy (Jol-Nar hero), one question per held technology: trade it for which, or keep it.
    /// A major kind (user 2026-11-15).
    JolnarHero,
    /// The targets of action cards (`Cards(Pick)`), of the legendary planets' abilities (the follow-ups of `Legendary(Offer)`, not the
    /// offer) and of the relics (`Relic(..)` but the fragment and token-pool details).
    Target,
    /// `Combat(RetreatTo)` and Skilled Retreat's `Combat(Withdraw)`: which system the fleet retreats to.
    Retreat,
    /// Doctor Sucaban (Jol-Nar agent): `Strategy(SucabanOffer)` (exhaust or decline) and `Strategy(SucabanTrade)` (which infantry is removed
    /// for 1 resource off the research, or stop).
    JolnarAgent,
    // ---- The fused kinds (docs/MCTS_NEWKINDS.md, "Fusion"): the search may answer the question and its immediate follow-up of the same
    // seat as one pair (`ti4_mcts::fuse`).
    /// An action-card reaction window: `Reaction(Window)` whose options include the seat's action-card slot (`reaction:`), and its
    /// follow-up `Reaction(PlayCard)` (which card). Pass, or play (and which card).
    Window,
    /// `Legendary(Offer)`: use a legendary planet's ability (fused with its follow-up, a `target` question) or decline.
    LegendaryUse,
    /// `Combat(AnnounceRetreat)`: stay or announce a retreat (fused with the destination when it is asked at once, else two-step).
    RetreatAnnounce,
    // ---- docs/MCTS_TOKENSPLIT.md (user decision 2026-11-15), appended: the command-token allocations. Every such question of the engine
    // is ONE question whose options are complete allocations (the multi-ask conversion, docs/MULTIASK1_RESUME.md), so no fusion is
    // needed; the search caps the candidates ([`TOKEN_SPLIT_CAP`], `ti4_mcts::canon`).
    /// The command-token split: the status phase's redistribution `Strategy(StatusRedistribute)` (81.5; the status gain itself asks
    /// nothing), Warfare's `Strategy(WarfareRedistribute)` (and Thunder's Edge Warfare's two), and every gain split `Strategy(GainPool)`
    /// (Leadership, Summit, explorations, agenda riders...). Each option is a complete allocation.
    TokenSplit,
}

/// The candidates a [`TreeKind::TokenSplit`] node keeps at most (the rule bot's split and the cheapest other ones, `ti4_mcts::canon`).
pub const TOKEN_SPLIT_CAP: usize = 12;

/// The tree kinds of every net before docs/MCTS_NEWKINDS.md (the one-hot of their global block is this long).
pub const BASE_KINDS: usize = 13;
/// The kinds of the first new layout (no fusion): 18.
pub const KINDS_18: usize = 18;
/// The kinds of the fused layout (docs/MCTS_NEWKINDS.md): 21. The token split (docs/MCTS_TOKENSPLIT.md) makes 22.
pub const KINDS_21: usize = 21;

thread_local! {
    /// The tree kinds the current seat's net knows (a prefix of [`TreeKind::ALL`]) and the seat whose new-kind questions are tree
    /// decisions (`u8::MAX`: any seat).
    static SCOPE: Cell<(usize, u8)> = Cell::new((default_known(), u8::MAX));
}

/// The known kinds outside any [`scope`]: env `TI4_TREE_KINDS` (a count), default [`BASE_KINDS`] (nothing changes for a caller that never
/// opens a scope).
fn default_known() -> usize {
    std::env::var("TI4_TREE_KINDS").ok().and_then(|v| v.parse().ok()).map_or(BASE_KINDS, |n: usize| n.clamp(BASE_KINDS, TreeKind::ALL.len()))
}

/// The tree kinds known on this thread now.
#[must_use]
pub fn known() -> usize {
    SCOPE.with(|c| c.get().0)
}

/// Restores the previous scope when dropped.
pub struct Scope(usize, u8);

impl Drop for Scope {
    fn drop(&mut self) {
        SCOPE.with(|c| c.set((self.0, self.1)));
    }
}

/// Until the guard drops: the first `known` kinds of [`TreeKind::ALL`] are tree kinds on this thread, the new ones (index
/// [`BASE_KINDS`] and up) only at the questions of `own` (`None`: any seat). An MCTS seat opens this around its decisions with its net's
/// kind count, so an old net (13 kinds) sees exactly the old tree.
#[must_use]
pub fn scope(known: usize, own: Option<u8>) -> Scope {
    let k = known.clamp(BASE_KINDS, TreeKind::ALL.len());
    let prev = SCOPE.with(|c| c.replace((k, own.unwrap_or(u8::MAX))));
    Scope(prev.0, prev.1)
}

impl TreeKind {
    pub const ALL: [Self; 22] = [
        Self::Draft,
        Self::Menu,
        Self::Closing,
        Self::Activate,
        Self::Move,
        Self::Score,
        Self::Imperial,
        Self::PeaceAccords,
        Self::AgentPlanet,
        Self::AgentInfantry,
        Self::Secondary,
        Self::Research,
        Self::Construct,
        Self::Diplomacy,
        Self::JolnarHero,
        Self::Target,
        Self::Retreat,
        Self::JolnarAgent,
        Self::Window,
        Self::LegendaryUse,
        Self::RetreatAnnounce,
        Self::TokenSplit,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Menu => "menu",
            Self::Closing => "closing",
            Self::Activate => "activate",
            Self::Move => "move",
            Self::Score => "score",
            Self::Imperial => "imperial",
            Self::PeaceAccords => "peace",
            Self::AgentPlanet => "agent_planet",
            Self::AgentInfantry => "agent_infantry",
            Self::Secondary => "secondary",
            Self::Research => "research",
            Self::Construct => "construct",
            Self::Diplomacy => "diplomacy",
            Self::JolnarHero => "jolnar_hero",
            Self::Target => "target",
            Self::Retreat => "retreat",
            Self::JolnarAgent => "jolnar_agent",
            Self::Window => "window",
            Self::LegendaryUse => "legendary_use",
            Self::RetreatAnnounce => "retreat_announce",
            Self::TokenSplit => "token_split",
        }
    }

    /// The index in [`Self::ALL`] (the feature id of the kind).
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// A kind of docs/MCTS_NEWKINDS.md (unknown to the nets before it).
    #[must_use]
    pub const fn is_new(self) -> bool {
        self.index() >= BASE_KINDS
    }

    /// A fused kind (its node's candidates may be pairs: the question and its follow-up).
    #[must_use]
    pub const fn is_fused(self) -> bool {
        matches!(self, Self::Window | Self::LegendaryUse | Self::RetreatAnnounce)
    }
}

/// The tree kind of an ask over ALL kinds (no scope), by the table of the plan; `None` for the asks the rule bot answers. The option
/// count is not looked at here (an ask with one option after the filter is never a node: the caller decides that).
#[must_use]
pub const fn ask_tree_kind(ask: &Ask) -> Option<TreeKind> {
    match ask {
        Ask::Strategy(strategy::Ask::Draft) => Some(TreeKind::Draft),
        Ask::Strategy(strategy::Ask::ImperialScore) => Some(TreeKind::Imperial),
        Ask::Turn(turn::Ask::ActionMenu) => Some(TreeKind::Menu),
        Ask::Turn(turn::Ask::Closing { .. }) => Some(TreeKind::Closing),
        // Thunder's Edge Warfare (the product's default card set) activates a system without a token: the same decision.
        Ask::Tactical(tactical::Ask::Activate { .. }) | Ask::Strategy(strategy::Ask::TeWarfareTactical) => Some(TreeKind::Activate),
        Ask::Tactical(tactical::Ask::Move { .. }) => Some(TreeKind::Move),
        Ask::Objectives(objectives::Ask::Score { .. }) => Some(TreeKind::Score),
        Ask::Strategy(strategy::Ask::PeaceAccords { .. }) => Some(TreeKind::PeaceAccords),
        Ask::Leaders(leaders::Ask::XxchaPlanet) => Some(TreeKind::AgentPlanet),
        Ask::Leaders(leaders::Ask::XxchaInfantry) => Some(TreeKind::AgentInfantry),
        Ask::Strategy(strategy::Ask::Follow { .. } | strategy::Ask::CrisisPact { .. }) => Some(TreeKind::Secondary),
        Ask::Strategy(strategy::Ask::ResearchTechnology { .. }) => Some(TreeKind::Research),
        Ask::Strategy(strategy::Ask::PlaceStructure { .. }) => Some(TreeKind::Construct),
        // docs/MCTS_NEWKINDS.md.
        Ask::Strategy(strategy::Ask::DiplomacySystem) => Some(TreeKind::Diplomacy),
        Ask::Leaders(leaders::Ask::JolnarSwap { .. }) => Some(TreeKind::JolnarHero),
        Ask::Cards(cards::Ask::Pick { .. })
        | Ask::Legendary(
            legendary::Ask::Exterrix { .. }
            | legendary::Ask::ArmsVault
            | legendary::Ask::PlaceOnPlanet { .. }
            | legendary::Ask::PlaceFighters
            | legendary::Ask::Acropolis
            | legendary::Ask::Council
            | legendary::Ask::Maxis
            | legendary::Ask::Salvage
            | legendary::Ask::Aurex,
        )
        | Ask::Relic(
            relic::Ask::DominusOrb
            | relic::Ask::CrownOfEmphidia
            | relic::Ask::Neuraloop { .. }
            | relic::Ask::Codex
            | relic::Ask::TitanPrototype
            | relic::Ask::StellarConverter
            | relic::Ask::GainTechnology { .. }
            | relic::Ask::NanoForge,
        ) => Some(TreeKind::Target),
        Ask::Combat(combat::Ask::RetreatTo { .. } | combat::Ask::Withdraw { .. }) => Some(TreeKind::Retreat),
        Ask::Strategy(strategy::Ask::SucabanOffer { .. } | strategy::Ask::SucabanTrade) => Some(TreeKind::JolnarAgent),
        Ask::Reaction(reaction::Ask::PlayCard { .. }) => Some(TreeKind::Window),
        Ask::Legendary(legendary::Ask::Offer { .. }) => Some(TreeKind::LegendaryUse),
        Ask::Combat(combat::Ask::AnnounceRetreat { .. }) => Some(TreeKind::RetreatAnnounce),
        // docs/MCTS_TOKENSPLIT.md.
        Ask::Strategy(
            strategy::Ask::StatusRedistribute { .. }
            | strategy::Ask::WarfareRedistribute { .. }
            | strategy::Ask::TeWarfareRedistribute { .. }
            | strategy::Ask::TeWarfareRedistributeAfter { .. }
            | strategy::Ask::GainPool { .. },
        ) => Some(TreeKind::TokenSplit),
        _ => None,
    }
}

/// The full tree kind of a choice (no scope): [`ask_tree_kind`], and a reaction window that offers the seat's action-card slot is a
/// [`TreeKind::Window`] (the other ability windows stay with the rule bot).
#[must_use]
pub fn choice_tree_kind(choice: &Choice) -> Option<TreeKind> {
    ask_tree_kind(&choice.ask).or_else(|| {
        let slot = |o: &Opt| matches!(o, Opt::Reaction(reaction::Opt::Ability(reaction::AbilityId { kind: reaction::AbilityKind::Reaction, .. })));
        (matches!(choice.ask, Ask::Reaction(reaction::Ask::Window { .. })) && choice.opts.iter().any(slot)).then_some(TreeKind::Window)
    })
}

/// [`ask_tree_kind`] within the thread's known kinds ([`scope`]; no seat check).
#[must_use]
pub fn tree_kind(ask: &Ask) -> Option<TreeKind> {
    ask_tree_kind(ask).filter(|k| k.index() < known())
}

/// The tree kind of a choice on this thread: [`tree_kind`], and a new kind only at the scope's own seat (enemy questions of the new kinds
/// stay with the opponent model, the rule bot: docs/MCTS_NEWKINDS.md).
#[must_use]
pub fn tree_kind_of(choice: &Choice) -> Option<TreeKind> {
    scoped(choice_tree_kind(choice)?, choice.actor.0)
}

/// [`tree_kind_of`] of an ask asked of the seat `actor` (by the ask alone: a reaction window is no kind here).
#[must_use]
pub fn tree_kind_at(ask: &Ask, actor: u8) -> Option<TreeKind> {
    scoped(ask_tree_kind(ask)?, actor)
}

fn scoped(k: TreeKind, actor: u8) -> Option<TreeKind> {
    if !k.is_new() {
        return Some(k);
    }
    let (n, own) = SCOPE.with(Cell::get);
    (k.index() < n && (own == u8::MAX || own == actor)).then_some(k)
}

/// `Area.Variant` of an ask (`Tactical.Activate`, `Strategy.Draft`, `Generic.Confirm`): the area and the variant name of its
/// `Debug` text, without the parameters. Stable as long as the variant names are.
#[must_use]
pub fn ask_name(ask: &Ask) -> String {
    let text = format!("{ask:?}");
    let (area, rest) = text.split_once('(').unwrap_or((text.as_str(), ""));
    let variant: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if variant.is_empty() { area.to_owned() } else { format!("{area}.{variant}") }
}

/// FNV-1a of a text, for the hashed id features (ask names, option variants).
#[must_use]
pub fn fnv(text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for b in text.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use ti4_engine_core::Seat;

    #[test]
    fn names_drop_the_parameters() {
        assert_eq!(ask_name(&Ask::Tactical(tactical::Ask::Activate { seat: Seat(2) })), "Tactical.Activate");
        assert_eq!(ask_name(&Ask::Strategy(strategy::Ask::Draft)), "Strategy.Draft");
        assert_eq!(ask_name(&Ask::Turn(turn::Ask::Closing { second: true })), "Turn.Closing");
    }

    #[test]
    fn the_tree_kinds_follow_the_plan() {
        assert_eq!(tree_kind(&Ask::Strategy(strategy::Ask::Draft)), Some(TreeKind::Draft));
        assert_eq!(tree_kind(&Ask::Tactical(tactical::Ask::Move { seat: Seat(0) })), Some(TreeKind::Move));
        assert_eq!(tree_kind(&Ask::Objectives(objectives::Ask::Score { vp: 3 })), Some(TreeKind::Score));
        assert_eq!(tree_kind(&Ask::Strategy(strategy::Ask::WarfareRecall)), None);
        assert_eq!(tree_kind(&Ask::Strategy(strategy::Ask::PeaceAccords { controlled: 3 })), Some(TreeKind::PeaceAccords));
        assert_eq!(tree_kind(&Ask::Leaders(leaders::Ask::XxchaPlanet)), Some(TreeKind::AgentPlanet));
        assert_eq!(tree_kind(&Ask::Leaders(leaders::Ask::XxchaInfantry)), Some(TreeKind::AgentInfantry));
        assert_eq!(tree_kind(&Ask::Leaders(leaders::Ask::HacanBranch)), None);
        let follow = strategy::Ask::Follow { card: ti4_engine_core::generated::StrategyCard::Leadership, primary: Seat(1), costs_token: true };
        assert_eq!(tree_kind(&Ask::Strategy(follow)), Some(TreeKind::Secondary));
        assert_eq!(tree_kind(&Ask::Strategy(strategy::Ask::ResearchTechnology { cost: 4, owned: 2, decline: true })), Some(TreeKind::Research));
        assert_eq!(tree_kind(&Ask::Strategy(strategy::Ask::PlaceStructure { step: 0, only_pds: false })), Some(TreeKind::Construct));
        assert_eq!(tree_kind(&Ask::Strategy(strategy::Ask::GainPool { left: 2 })), None, "token splits are a new kind: off outside a scope");
        for (i, k) in TreeKind::ALL.iter().enumerate() {
            assert_eq!(k.index(), i);
            assert_eq!(k.is_new(), i >= BASE_KINDS);
        }
        // Appended only: the old kinds keep their ids (shards and nets index them).
        assert_eq!(TreeKind::ALL[..BASE_KINDS].iter().map(|k| k.name()).collect::<Vec<_>>().join(","), "draft,menu,closing,activate,move,score,imperial,peace,agent_planet,agent_infantry,secondary,research,construct");
    }

    #[test]
    fn the_new_kinds_map_and_stay_off_outside_a_scope() {
        use ti4_engine_core::generated::{ActionCard, Planet, System, Technology, Unit};
        let cases = [
            (Ask::Strategy(strategy::Ask::DiplomacySystem), TreeKind::Diplomacy),
            (Ask::Leaders(leaders::Ask::JolnarSwap { held: Technology::ALL[0] }), TreeKind::JolnarHero),
            (Ask::Cards(cards::Ask::Pick { card: ActionCard::ALL[0], what: cards::What::Player }), TreeKind::Target),
            (Ask::Legendary(legendary::Ask::PlaceOnPlanet { source: Planet::ALL[0], unit: Unit::ALL[0] }), TreeKind::Target),
            (Ask::Relic(relic::Ask::StellarConverter), TreeKind::Target),
            (Ask::Combat(combat::Ask::RetreatTo { system: System::ALL[0], fleet: 2 }), TreeKind::Retreat),
            (Ask::Combat(combat::Ask::Withdraw { system: System::ALL[0], fleet: 2 }), TreeKind::Retreat),
            (Ask::Strategy(strategy::Ask::SucabanOffer { researcher: Seat(1), source: Seat(0), copied: false }), TreeKind::JolnarAgent),
            (Ask::Strategy(strategy::Ask::SucabanTrade), TreeKind::JolnarAgent),
        ];
        for (ask, k) in cases {
            assert_eq!(ask_tree_kind(&ask), Some(k));
            assert_eq!(tree_kind(&ask), None, "{k:?} is off by default");
            assert_eq!(tree_kind_at(&ask, 0), None);
            {
                let _s = scope(TreeKind::ALL.len(), None);
                assert_eq!(tree_kind(&ask), Some(k));
                assert_eq!(tree_kind_at(&ask, 3), Some(k));
            }
            assert_eq!(tree_kind(&ask), None, "the scope is restored");
        }
        assert_eq!(ask_tree_kind(&Ask::Legendary(legendary::Ask::Offer { when: legendary::When::EndOfTurn })), Some(TreeKind::LegendaryUse), "the offer is the fused kind");
        assert_eq!(ask_tree_kind(&Ask::Combat(combat::Ask::AnnounceRetreat { system: System::ALL[0], forced: false, ships: 2 })), Some(TreeKind::RetreatAnnounce));
        assert_eq!(ask_tree_kind(&Ask::Reaction(reaction::Ask::PlayCard { event: ti4_engine_core::state::EventKind::ActionCardPlayed, relation: reaction::Relation::When })), Some(TreeKind::Window));
        assert_eq!(ask_tree_kind(&Ask::Reaction(reaction::Ask::Window { event: ti4_engine_core::state::EventKind::ActionCardPlayed, relation: reaction::Relation::When })), None, "a window is a kind by its options (choice_tree_kind)");
        assert!(TreeKind::ALL.iter().filter(|k| k.is_fused()).map(|k| k.index()).eq([18, 19, 20]));
        assert_eq!(ask_tree_kind(&Ask::Relic(relic::Ask::TokenPool)), None);
        // docs/MCTS_TOKENSPLIT.md: every complete-allocation token question, id 21, not fused.
        for ask in [
            strategy::Ask::StatusRedistribute { total: 5, floor: 2 },
            strategy::Ask::WarfareRedistribute { total: 5, floor: 2 },
            strategy::Ask::TeWarfareRedistribute { total: 5, floor: 0 },
            strategy::Ask::TeWarfareRedistributeAfter { total: 5, floor: 0 },
            strategy::Ask::GainPool { left: 3 },
        ] {
            assert_eq!(ask_tree_kind(&Ask::Strategy(ask)), Some(TreeKind::TokenSplit), "{ask:?}");
            let _s = scope(KINDS_21, None);
            assert_eq!(tree_kind(&Ask::Strategy(ask)), None, "a 21-kind net never searches it");
        }
        assert_eq!(TreeKind::TokenSplit.index(), 21);
        assert!(!TreeKind::TokenSplit.is_fused() && TreeKind::TokenSplit.is_new());
        assert_eq!(ask_tree_kind(&Ask::Strategy(strategy::Ask::WarfareRecall)), None);
        let trade = Ask::Strategy(strategy::Ask::SucabanTrade);
        let _s = scope(TreeKind::ALL.len(), Some(2));
        assert_eq!(tree_kind_at(&trade, 2), Some(TreeKind::JolnarAgent));
        assert_eq!(tree_kind_at(&trade, 1), None, "a new kind branches at the own seat only");
        assert_eq!(tree_kind_at(&Ask::Strategy(strategy::Ask::Draft), 1), Some(TreeKind::Draft), "the old kinds at every seat");
        let _old = scope(BASE_KINDS, Some(2));
        assert_eq!(tree_kind_at(&trade, 2), None, "a 13-kind net never searches it");
    }
}
