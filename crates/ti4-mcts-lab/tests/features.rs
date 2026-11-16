//! `ti4-mcts-features` on fixed positions: rule-bot games of fixed seeds, stopped at a fixed decision.

use ti4_engine_core::choice::Choice;
use ti4_engine_core::generated::{ActionCard, SecretObjective};
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::CoreState;
use ti4_mcts_features::encode::{self, Encoded, FA, FG, FO, FP, FS, MAX_OBJ, MAX_SYS, SEATS};
use ti4_mcts_features::kind::{self, TreeKind};
use ti4_mcts_features::shard::{Meta, Record, ShardWriter};
use ti4_mcts_features::{filter, npy};
use ti4_mcts_lab::{rule_bot, start, Asked, Decide, Table};

/// Plays the rule bot and keeps the position and the question of the first ask that `want` accepts (then stops the game).
struct Catch<F: Fn(&Asked<'_>) -> bool> {
    want: F,
    got: Option<(CoreState, Choice)>,
}

impl<F: Fn(&Asked<'_>) -> bool> Decide for Catch<F> {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if self.got.is_none() && (self.want)(a) {
            self.got = Some((a.at.clone(), a.choice.clone()));
            return Err("caught".to_owned());
        }
        Ok(rule_bot(t, a).0)
    }
}

fn position(seed: u64, want: impl Fn(&Asked<'_>) -> bool) -> (Table, CoreState, Choice) {
    let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
    let mut c = Catch { want, got: None };
    let _ = ti4_mcts_lab::play(&t, &mut pos, &mut c, 6000, 12, |_, _| {});
    let (core, choice) = c.got.expect("the decision was reached");
    (t, core, choice)
}

fn first_of(seed: u64, k: TreeKind, from_round: u32) -> (Table, CoreState, Choice) {
    position(seed, move |a| kind::tree_kind_of(a.choice) == Some(k) && a.at.meta().round >= from_round && a.choice.opts.len() >= 2)
}

fn enc(t: &Table, core: &CoreState, choice: &Choice) -> Encoded {
    let seen = Seen::new(core, t.kernel, choice.actor);
    encode::encode(&seen, choice)
}

#[test]
fn the_widths_are_the_constants_and_the_names_match() {
    let (t, core, choice) = first_of(3, TreeKind::Activate, 1);
    let e = enc(&t, &core, &choice);
    assert_eq!(e.sys.len(), MAX_SYS * FS);
    assert_eq!(e.seat.len(), SEATS * FP);
    assert_eq!(e.obj.len(), MAX_OBJ * FO);
    assert_eq!(e.glob.len(), FG);
    assert_eq!(e.opt.len(), choice.opts.len() * FA);
    assert_eq!(e.adj.len(), MAX_SYS * encode::ADJ_BYTES);
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let names = encode::column_names(&seen, &choice);
    assert_eq!([names[0].len(), names[1].len(), names[2].len(), names[3].len(), names[4].len()], [FS, FP, FO, FG, FA]);
    for block in &names {
        let set: std::collections::BTreeSet<&String> = block.iter().collect();
        assert_eq!(set.len(), block.len(), "column names are unique within a block");
    }
    assert!(e.sys.iter().chain(&e.seat).chain(&e.obj).chain(&e.glob).chain(&e.opt).all(|v| v.is_finite() && (-1.0..=64.0).contains(v)));
}

#[test]
fn the_map_has_37_systems_with_symmetric_adjacency_and_four_homes() {
    let (t, core, choice) = first_of(5, TreeKind::Draft, 1);
    let e = enc(&t, &core, &choice);
    let present = (0..MAX_SYS).filter(|i| e.sys[i * FS] == 1.0).count();
    assert_eq!(present, 37, "Learn to Play 4p");
    assert!(e.sys_id[..37].iter().all(|x| *x >= 0) && e.sys_id[37..].iter().all(|x| *x == -1));
    let bit = |i: usize, j: usize| e.adj[i * encode::ADJ_BYTES + j / 8] & (1 << (j % 8)) != 0;
    for i in 0..37 {
        assert!(!bit(i, i));
        for j in 0..37 {
            assert_eq!(bit(i, j), bit(j, i), "adjacency {i} {j}");
        }
        assert!((0..37).any(|j| bit(i, j)), "slot {i} has a neighbour");
    }
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let f = encode::Frame::new(&seen, choice.actor);
    let homes: Vec<usize> = f.homes.iter().map(|h| h.expect("every seat has a home on the map")).collect();
    assert_eq!(homes.iter().collect::<std::collections::BTreeSet<_>>().len(), 4);
    for (r, h) in homes.iter().enumerate() {
        assert_eq!(f.dist[*h][*h], 0);
        // The home flags of the system token.
        let names = encode::column_names(&seen, &choice);
        let col = names[0].iter().position(|n| *n == format!("home_of_p{r}")).expect("a home column");
        assert_eq!(e.sys[h * FS + col], 1.0);
    }
    // The actor's home holds its starting fleet: some space units of seat block 0.
    let col = names_of(&t, &core, &choice, 0, "p0_space_Carrier");
    assert!(e.sys[homes[0] * FS + col] > 0.0, "a carrier at home at the start");
}

fn names_of(t: &Table, core: &CoreState, choice: &Choice, block: usize, name: &str) -> usize {
    let seen = Seen::new(core, t.kernel, choice.actor);
    encode::column_names(&seen, choice)[block].iter().position(|n| n == name).unwrap_or_else(|| panic!("no column {name}"))
}

#[test]
fn the_seats_are_actor_relative() {
    let (t, core, choice) = first_of(7, TreeKind::Menu, 1);
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let rel = encode::relative_seats(&seen, choice.actor);
    assert_eq!(rel[0], choice.actor);
    let e_actor = enc(&t, &core, &choice);
    assert_eq!(e_actor.seat_fac[0], seen.seat(choice.actor).map(|v| v.faction as i16).unwrap_or(-1));
    // The same position seen by the next seat: its seat blocks are a rotation of the actor's (the seat sheet does not depend on the viewer).
    let other = rel[1];
    let mut as_other = choice.clone();
    as_other.actor = other;
    let seen_other = Seen::new(&core, t.kernel, other);
    let e_other = encode::encode(&seen_other, &as_other);
    for r in 0..SEATS {
        let r_other = (r + SEATS - 1) % SEATS;
        assert_eq!(&e_actor.seat[r * FP..(r + 1) * FP], &e_other.seat[r_other * FP..(r_other + 1) * FP], "seat block {r}");
        assert_eq!(e_actor.seat_fac[r], e_other.seat_fac[r_other]);
    }
    // The unit counts of the system tokens rotate too.
    for slot in 0..37 {
        for r in 0..SEATS {
            let r_other = (r + SEATS - 1) % SEATS;
            let a = &e_actor.sys[slot * FS + 1 + r * 17..slot * FS + 1 + (r + 1) * 17];
            let b = &e_other.sys[slot * FS + 1 + r_other * 17..slot * FS + 1 + (r_other + 1) * 17];
            assert_eq!(a, b, "slot {slot} seat block {r}");
        }
    }
}

#[test]
fn hidden_information_does_not_reach_the_features() {
    let (t, core, choice) = first_of(11, TreeKind::Activate, 2);
    let before = enc(&t, &core, &choice);
    let mut changed = core.clone();
    // Every other seat's action cards and secrets in hand replaced by others (the counts stay: they are public), every deck reversed.
    let n = changed.players().len();
    for i in 0..n {
        let p = changed.players_mut().edit(i);
        if p.seat == choice.actor {
            continue;
        }
        let (hand, secrets) = (p.cards.hand.len(), p.cards.secrets.len());
        p.cards.hand.clear();
        for k in 0..hand {
            p.cards.hand.push(ActionCard::ALL[(k * 7 + 3) % ActionCard::COUNT]);
        }
        p.cards.secrets.clear();
        for k in 0..secrets {
            p.cards.secrets.push(SecretObjective::ALL[(k * 5 + 17 + i) % SecretObjective::COUNT]);
        }
    }
    let decks = changed.decks_mut();
    let mut objective = decks.objective.cards().to_vec();
    objective.reverse();
    decks.objective.set(objective);
    let mut agenda = decks.agenda.cards().to_vec();
    agenda.reverse();
    decks.agenda.set(agenda);
    let mut action = decks.action.cards().to_vec();
    action.reverse();
    decks.action.set(action);
    let mut secret = decks.secret.cards().to_vec();
    secret.reverse();
    decks.secret.set(secret);
    assert_ne!(changed, core, "the change is real");
    assert_eq!(enc(&t, &changed, &choice), before, "the features read nothing hidden");
    // The control: the actor's own secrets are read.
    let mut mine = core.clone();
    let i = (0..n).find(|i| mine.players().iter().nth(*i).is_some_and(|p| p.seat == choice.actor)).expect("the actor plays");
    let p = mine.players_mut().edit(i);
    p.cards.secrets.clear();
    p.cards.secrets.push(SecretObjective::ALL[1]);
    p.cards.secrets.push(SecretObjective::ALL[2]);
    assert_ne!(enc(&t, &mine, &choice), before, "the actor's own hand is a feature");
}

#[test]
fn the_activation_filter_on_a_fixed_position() {
    let (t, core, choice) = first_of(13, TreeKind::Activate, 1);
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let kept = filter::activate(&seen, &choice).expect("an activation");
    assert_eq!(kept.keep.len(), choice.opts.len());
    assert!(!kept.passthrough);
    assert!(kept.kept() >= 1 && kept.kept() < choice.opts.len(), "{} of {}", kept.kept(), choice.opts.len());
    for (i, o) in choice.opts.iter().enumerate() {
        let system = filter::system_of(o).expect("a system option");
        assert_eq!(kept.keep[i], kept.why[i] != 0);
        assert_eq!(kept.why[i], filter::reasons(&seen, choice.actor, system));
        // A system with one of my docks is always a production system.
        let mine_dock = seen.system(system).planets().as_slice().iter().any(|p| seen.system(system).planet(*p).units.iter().any(|u| u.owner() == choice.actor && u.kind().data().production.is_some()));
        if mine_dock {
            assert!(kept.why[i] & filter::PRODUCE != 0);
        }
    }
    // The encoding's mask is the filter.
    let e = encode::encode(&seen, &choice);
    assert_eq!(e.mask, kept.keep);
    // Deterministic.
    assert_eq!(encode::encode(&seen, &choice), e);
    assert_eq!(filter::activate(&Seen::new(&core, t.kernel, choice.actor), &choice), Some(kept));
}

#[test]
fn options_point_at_their_systems_and_objectives() {
    let (t, core, choice) = first_of(17, TreeKind::Move, 1);
    let e = enc(&t, &core, &choice);
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let f = encode::Frame::new(&seen, choice.actor);
    for (i, o) in choice.opts.iter().enumerate() {
        if let ti4_engine_core::choice::Opt::Tactical(ti4_engine_core::choice::tactical::Opt::Move { origin, kind, .. }) = o {
            assert_eq!(e.opt_ptr[i * 3], f.slot(*origin).map_or(-1, |x| x as i16));
            assert_eq!(e.opt_ptr[i * 3 + 2], kind.index() as i16);
        }
    }
    let (t, core, choice) = first_of(19, TreeKind::Score, 1);
    let e = enc(&t, &core, &choice);
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let objs = encode::objective_slots(&seen);
    for (i, o) in choice.opts.iter().enumerate() {
        if let ti4_engine_core::choice::Opt::Objectives(ti4_engine_core::choice::objectives::Opt::Score(r)) = o {
            let slot = e.opt_ptr[i * 3 + 1];
            assert!(slot >= 0, "a scored objective has a slot");
            assert_eq!(objs[slot as usize], *r);
        }
    }
}

#[test]
fn a_shard_round_trips_its_shapes_and_rotates_the_outcome() {
    let (t, core, choice) = first_of(23, TreeKind::Draft, 1);
    let seen = Seen::new(&core, t.kernel, choice.actor);
    let e = encode::encode(&seen, &choice);
    let rel = encode::relative_seats(&seen, choice.actor);
    let k = e.k();
    let mut w = ShardWriter::new();
    w.plain = true;
    w.names = Some(encode::column_names(&seen, &choice));
    let mut rel4 = [0u8; SEATS];
    for (i, s) in rel.iter().take(SEATS).enumerate() {
        rel4[i] = s.0;
    }
    let mut pi = vec![0.0; k];
    pi[0] = 1.0;
    for _ in 0..3 {
        w.push(Record { enc: e.clone(), pi: pi.clone(), meta: Meta { actor: choice.actor.0, rel: rel4, ..Meta::default() } });
    }
    // Seat 2 wins with 10 VP.
    let mut z = vec![0.0; SEATS];
    z[2] = 1.0;
    let vp = vec![3.0, 4.0, 10.0, 5.0];
    let records: Vec<Record> = (0..3).map(|_| Record { enc: e.clone(), pi: pi.clone(), meta: Meta { actor: choice.actor.0, rel: rel4, ..Meta::default() } }).collect();
    w.end_game(&z, &vp);
    let dir = std::env::temp_dir().join(format!("mcts-shard-test-{}", std::process::id()));
    let n = w.write(&dir).expect("written");
    assert_eq!(n, 3);
    let read = |name: &str| std::fs::read(dir.join(name)).expect("file");
    let header_len = |bytes: &[u8]| 10 + usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    let z_file = read("z.npy");
    let h = header_len(&z_file);
    let zs: Vec<f32> = z_file[h..].chunks(2).map(|c| npy::f16_value(u16::from_le_bytes([c[0], c[1]]))).collect();
    assert_eq!(zs.len(), 3 * SEATS);
    let winner_block = rel.iter().position(|s| s.0 == 2).expect("seat 2 plays");
    for rec in 0..3 {
        for r in 0..SEATS {
            assert_eq!(zs[rec * SEATS + r], if r == winner_block { 1.0 } else { 0.0 });
        }
    }
    let off = read("opt_off.npy");
    let h = header_len(&off);
    let offs: Vec<u32> = off[h..].chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    assert_eq!(offs, vec![0, k as u32, 2 * k as u32, 3 * k as u32]);
    let sys = read("sys.npy");
    assert_eq!(sys.len() - header_len(&sys), 3 * MAX_SYS * FS * 2);
    let schema = String::from_utf8(read("schema.json")).expect("utf8");
    assert!(schema.contains("\"feature_version\": 3") && schema.contains("\"p0_space_Carrier\""));
    // The same records gzip-compressed (the default): every file decompresses to the plain one.
    let mut gz = ShardWriter::new();
    assert!(gz.compress());
    for r in records {
        gz.push(r);
    }
    gz.end_game(&z, &vp);
    let gz_dir = dir.join("gz");
    assert_eq!(gz.write(&gz_dir).expect("written"), 3);
    for name in ["sys", "z", "opt_off", "meta", "opt", "pi", "adj"] {
        let packed = std::fs::read(gz_dir.join(format!("{name}.npy.gz"))).expect("a gz file");
        let mut plain = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&packed[..]), &mut plain).expect("gzip");
        assert_eq!(plain, read(&format!("{name}.npy")), "{name}");
    }
    assert!(!gz_dir.join("sys.npy").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Collects every tree ask of a rule-bot game (position and question).
struct All(Vec<(CoreState, Choice)>);

impl Decide for All {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if kind::tree_kind_of(a.choice).is_some() && a.choice.opts.len() >= 2 {
            self.0.push((a.at.clone(), a.choice.clone()));
        }
        Ok(rule_bot(t, a).0)
    }
}

#[test]
fn the_caching_encoder_and_the_counted_reach_equal_the_reference() {
    for seed in [5u64, 17] {
        let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
        let mut all = All(Vec::new());
        let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
        assert!(all.0.len() > 300, "a whole game: {}", all.0.len());
        let mut enc = encode::Encoder::default();
        for (i, (core, choice)) in all.0.iter().enumerate() {
            let seen = Seen::new(core, t.kernel, choice.actor);
            assert_eq!(enc.encode(&Seen::new(core, t.kernel, choice.actor), choice), encode::encode(&seen, choice), "seed {seed} ask {i}");
            if i % 5 == 0 {
                let systems = seen.map_systems();
                for seat in seen.seating_order().as_slice() {
                    let counts = seen.movable_counts(*seat, &systems);
                    for (s, n) in systems.iter().zip(&counts) {
                        assert_eq!(usize::from(*n), seen.movable_into(*seat, *s).len(), "seed {seed} ask {i} seat {seat:?} {s:?}");
                    }
                }
            }
        }
    }
}

/// Lane selfplay-3: Peace Accords and Ggrocuto Rinn's ready question are tree kinds; every option names its planet (the planet columns,
/// the system pointer), the decline names none; the agent's action-menu option carries what readying is worth.
#[test]
fn the_xxcha_questions_are_tree_kinds_with_planet_columns() {
    let seen_names = |t: &Table, core: &CoreState, choice: &Choice| {
        let seen = Seen::new(core, t.kernel, choice.actor);
        encode::column_names(&seen, choice)[4].clone()
    };
    let col = |names: &[String], n: &str| names.iter().position(|x| x == n).unwrap_or_else(|| panic!("column {n}"));
    let mut checked = [false; 3];
    for seed in 1..40u64 {
        if checked.iter().all(|c| *c) {
            break;
        }
        for (i, k) in [TreeKind::PeaceAccords, TreeKind::AgentPlanet].into_iter().enumerate() {
            if checked[i] {
                continue;
            }
            let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
            let mut c = Catch { want: move |a: &Asked<'_>| kind::tree_kind_of(a.choice) == Some(k) && a.choice.opts.len() >= 2, got: None };
            let _ = ti4_mcts_lab::play(&t, &mut pos, &mut c, 6000, 12, |_, _| {});
            let Some((core, choice)) = c.got else { continue };
            let e = enc(&t, &core, &choice);
            let names = seen_names(&t, &core, &choice);
            let (planet, ptr) = (col(&names, "planet"), 0);
            for (j, o) in choice.opts.iter().enumerate() {
                let row = &e.opt[j * FA..(j + 1) * FA];
                let named = !o.is_decline();
                assert_eq!(row[planet], if named { 1.0 } else { 0.0 }, "{k:?} option {j}");
                if named {
                    assert!(e.opt_ptr[j * 3 + ptr] >= 0, "{k:?} option {j} points at its system");
                    assert!(row[col(&names, "planet_resources")] + row[col(&names, "planet_influence")] > 0.0 || row[col(&names, "planet_legendary")] == 0.0);
                }
                if k == TreeKind::AgentPlanet {
                    assert_eq!(row[col(&names, "planet_exhausted")], 1.0, "the ready question offers exhausted planets");
                }
                if k == TreeKind::PeaceAccords && named {
                    assert_eq!(row[col(&names, "planet_mine")], 0.0, "Peace Accords annexes another's or a free planet");
                }
            }
            let seen = Seen::new(&core, t.kernel, choice.actor);
            let glob = &encode::column_names(&seen, &choice)[3];
            assert_eq!(e.glob[col(glob, &format!("ask_{}", k.name()))], 1.0, "the global block names the kind");
            checked[i] = true;
        }
        if !checked[2] {
            let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
            let agent = |a: &Asked<'_>| {
                a.choice.opts.iter().any(|o| matches!(o, ti4_engine_core::choice::Opt::Turn(ti4_engine_core::choice::turn::Opt::Leader(ti4_engine_core::generated::Leader::GgrocutoRinn))))
            };
            let mut c = Catch { want: agent, got: None };
            let _ = ti4_mcts_lab::play(&t, &mut pos, &mut c, 6000, 12, |_, _| {});
            if let Some((core, choice)) = c.got {
                let e = enc(&t, &core, &choice);
                let names = seen_names(&t, &core, &choice);
                let own = col(&names, "agent_own_exhausted");
                let rows: Vec<f32> = (0..choice.opts.len()).map(|j| e.opt[j * FA + own]).collect();
                let at = choice.opts.iter().position(|o| matches!(o, ti4_engine_core::choice::Opt::Turn(ti4_engine_core::choice::turn::Opt::Leader(_)))).expect("the agent");
                let seen = Seen::new(&core, t.kernel, choice.actor);
                let exhausted = seen.controlled_planets(choice.actor).as_slice().iter().filter(|(_, p)| !seen.planet_is_ready(*p)).count();
                assert!((rows[at] - exhausted as f32 / 4.0).abs() < 1e-6);
                assert!(rows.iter().enumerate().all(|(j, v)| j == at || *v == 0.0), "only the agent's option carries the columns");
                checked[2] = true;
            }
        }
    }
    assert_eq!(checked, [true; 3], "Peace Accords, the ready question and the agent's menu option were all reached");
}

/// A version-3 record starts with the version-2 record of the same state, block by block (the extra columns are appended), the option
/// block is identical, and the caching encoder of either version equals its reference.
#[test]
fn version_3_extends_version_2_and_the_encoders_agree() {
    use ti4_mcts_features::encode::{FA, FEATURE_VERSION_2, FG_V2, FO_V2, FP_V2, FS_V2};
    let (t, mut pos) = start(&ti4_mcts_lab::spec(11)).expect("the table builds");
    let mut all = All(Vec::new());
    let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
    let (mut e2c, mut e3c) = (encode::Encoder::with_version(FEATURE_VERSION_2), encode::Encoder::with_version(3));
    for (i, (core, choice)) in all.0.iter().enumerate().step_by(3) {
        let seen = Seen::new(core, t.kernel, choice.actor);
        let (e2, e3) = (encode::encode_v(&seen, choice, 2), encode::encode_v(&seen, choice, 3));
        assert_eq!(e2.sys.len(), MAX_SYS * FS_V2);
        assert_eq!(e3.sys.len(), MAX_SYS * FS);
        let cut = |v3: &[f32], w3: usize, w2: usize, n: usize| -> Vec<f32> { (0..n).flat_map(|k| v3[k * w3..k * w3 + w2].to_vec()).collect() };
        assert_eq!(cut(&e3.sys, FS, FS_V2, MAX_SYS), e2.sys, "sys {i}");
        assert_eq!(cut(&e3.seat, FP, FP_V2, SEATS), e2.seat, "seat {i}");
        assert_eq!(cut(&e3.obj, FO, FO_V2, MAX_OBJ), e2.obj, "obj {i}");
        assert_eq!(e3.glob[..FG_V2], e2.glob[..], "glob {i}");
        assert_eq!((&e3.opt, &e3.opt_kind, &e3.opt_ptr, &e3.mask, e3.ask_kind, &e3.sys_id, &e3.adj, &e3.seat_fac, &e3.obj_id), (&e2.opt, &e2.opt_kind, &e2.opt_ptr, &e2.mask, e2.ask_kind, &e2.sys_id, &e2.adj, &e2.seat_fac, &e2.obj_id), "rest {i}");
        assert_eq!(e3.opt.len(), choice.opts.len() * FA);
        assert_eq!(e2c.encode(&seen, choice), e2, "cached v2 {i}");
        assert_eq!(e3c.encode(&seen, choice), e3, "cached v3 {i}");
        assert!(e3.sys.iter().chain(&e3.seat).chain(&e3.obj).chain(&e3.glob).all(|x| x.is_finite() && x.abs() < 64.0), "finite and bounded {i}");
    }
}

/// Every question with 2+ options, of an old or a new tree kind (docs/MCTS_NEWKINDS.md), by the full mapping.
struct AllKinds(Vec<(CoreState, Choice)>);

impl Decide for AllKinds {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if kind::choice_tree_kind(a.choice).is_some() && a.choice.opts.len() >= 2 {
            self.0.push((a.at.clone(), a.choice.clone()));
        }
        Ok(rule_bot(t, a).0)
    }
}

#[test]
fn the_new_kinds_append_columns_and_leave_the_old_layout_alone() {
    use ti4_mcts_features::encode::{Layout, LOOK_COLS, NK_COLS, PAIR_COLS, TS_COLS};
    use ti4_mcts_features::kind::{BASE_KINDS, KINDS_18, KINDS_21};
    let mut seen_new = std::collections::BTreeSet::new();
    for seed in [11u64, 12, 13] {
        let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
        let mut all = AllKinds(Vec::new());
        let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
        for (version, all_k) in [(3u32, KINDS_18), (5, KINDS_18), (5, KINDS_21), (5, TreeKind::ALL.len())] {
            let (l13, l18) = (Layout::of(version).unwrap(), Layout::with_kinds(version, all_k).unwrap());
            let extra = NK_COLS + if all_k > KINDS_18 { LOOK_COLS + PAIR_COLS } else { 0 } + if all_k > KINDS_21 { TS_COLS } else { 0 };
            assert_eq!((l18.fg, l18.fa, l18.fs, l18.fp), (l13.fg + all_k - BASE_KINDS, l13.fa + extra, l13.fs, l13.fp));
            let (mut e13c, mut e18c) = (encode::Encoder::with_version(version), encode::Encoder::with_version(version).with_kinds(all_k));
            for (i, (core, choice)) in all.0.iter().enumerate() {
                let seen = Seen::new(core, t.kernel, choice.actor);
                let k = kind::choice_tree_kind(choice).unwrap();
                if k.index() >= all_k {
                    continue;
                }
                let (e13, e18) = (e13c.encode(&seen, choice), e18c.encode(&seen, choice));
                assert_eq!((e13.glob.len(), e18.glob.len()), (l13.fg, l18.fg));
                assert_eq!((e13.opt.len(), e18.opt.len()), (choice.opts.len() * l13.fa, choice.opts.len() * l18.fa));
                assert_eq!((&e13.sys, &e13.seat, &e13.obj, &e13.sys_id, &e13.adj, &e13.opt_kind, &e13.mask, e13.ask_kind), (&e18.sys, &e18.seat, &e18.obj, &e18.sys_id, &e18.adj, &e18.opt_kind, &e18.mask, e18.ask_kind), "{i}");
                let names = encode::column_names_vk(&seen, choice, version, all_k);
                assert_eq!((names[3].len(), names[4].len()), (l18.fg, l18.fa));
                for block in &names {
                    let set: std::collections::BTreeSet<&String> = block.iter().collect();
                    assert_eq!(set.len(), block.len(), "column names are unique within a block");
                }
                let deleg = names[3].iter().position(|n| n == "ask_delegated").unwrap();
                let own = names[3].iter().position(|n| *n == format!("ask_{}", k.name())).unwrap();
                let rows = |e: &Encoded, w: usize, cut: usize| -> Vec<f32> { (0..choice.opts.len()).flat_map(|j| e.opt[j * w..j * w + cut].to_vec()).collect() };
                if k.is_new() {
                    seen_new.insert(k);
                    // The old layout: a delegated ask, as before the new kinds.
                    assert_eq!(e13.glob[deleg], 1.0, "{k:?} is delegated for a 13-kind net");
                    assert_eq!((e18.glob[deleg], e18.glob[own]), (0.0, 1.0), "{k:?} has its own column");
                    assert!(own >= l13.fg, "the new kind columns come after every old global column");
                } else {
                    // An old kind: the old record, then zero columns.
                    assert_eq!(e18.glob[..l13.fg], e13.glob[..], "glob {i}");
                    assert!(e18.glob[l13.fg..].iter().all(|x| *x == 0.0));
                    assert_eq!(rows(&e18, l18.fa, l13.fa), e13.opt, "opt {i}");
                    assert!((0..choice.opts.len()).all(|j| e18.opt[j * l18.fa + l13.fa..(j + 1) * l18.fa].iter().all(|x| *x == 0.0)), "the new option columns are zero on old kinds {i}");
                    assert_eq!(e18.opt_ptr, e13.opt_ptr);
                }
                assert!(e18.opt.iter().chain(&e18.glob).all(|x| x.is_finite() && x.abs() < 64.0));
            }
        }
    }
    assert!(!seen_new.is_empty(), "the rule-bot games reach some new-kind question");
    eprintln!("new kinds seen: {seen_new:?}");
}

/// docs/MCTS_TOKENSPLIT.md: the 22-kind layout is the 21-kind one plus the `ask_token_split` global column (last) and the token-split option
/// columns (after the pair columns): every record of another kind is the 21-kind record and zeros; a token-split question is delegated under
/// 21 kinds and its own kind under 22, its options carry the pools after the allocation.
#[test]
fn the_token_split_appends_columns_to_the_fused_layout() {
    use ti4_mcts_features::encode::{token_split_after, Layout, TS_COLS};
    use ti4_mcts_features::kind::KINDS_21;
    let (l21, l22) = (Layout::with_kinds(5, KINDS_21).unwrap(), Layout::with_kinds(5, 22).unwrap());
    assert_eq!((l22.fg, l22.fa, l22.fs, l22.fp, l22.fo), (l21.fg + 1, l21.fa + TS_COLS, l21.fs, l21.fp, l21.fo));
    let (mut splits, mut others) = (0usize, 0usize);
    for seed in [11u64, 12, 13] {
        let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
        let mut all = AllKinds(Vec::new());
        let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
        let (mut c21, mut c22) = (encode::Encoder::with_version(5).with_kinds(KINDS_21), encode::Encoder::with_version(5).with_kinds(22));
        for (i, (core, choice)) in all.0.iter().enumerate() {
            let seen = Seen::new(core, t.kernel, choice.actor);
            let (e21, e22) = (c21.encode(&seen, choice), c22.encode(&seen, choice));
            let k = choice.opts.len();
            let names = encode::column_names_vk(&seen, choice, 5, 22);
            assert_eq!((names[3].len(), names[4].len()), (l22.fg, l22.fa));
            assert_eq!(names[3].last().map(String::as_str), Some("ask_token_split"));
            assert_eq!(names[4][l21.fa], "ts_tactic");
            let deleg = names[3].iter().position(|n| n == "ask_delegated").unwrap();
            let base = |e: &Encoded, w: usize| -> Vec<f32> { (0..k).flat_map(|j| e.opt[j * w..j * w + l21.fa].to_vec()).collect() };
            assert_eq!(base(&e22, l22.fa), e21.opt, "{i}: the 21-kind columns of every option row");
            assert_eq!((&e21.sys, &e21.seat, &e21.mask, &e21.opt_ptr), (&e22.sys, &e22.seat, &e22.mask, &e22.opt_ptr));
            let ts = (0..k).map(|j| e22.opt[j * l22.fa + l21.fa..(j + 1) * l22.fa].to_vec()).collect::<Vec<_>>();
            if kind::choice_tree_kind(choice) == Some(TreeKind::TokenSplit) {
                splits += 1;
                assert_eq!(e21.glob[deleg], 1.0, "delegated under 21 kinds");
                assert_eq!((e22.glob[deleg], e22.glob[l22.fg - 1]), (0.0, 1.0));
                let mut seen_pools = std::collections::BTreeSet::new();
                for (j, o) in choice.opts.iter().enumerate() {
                    let (after, _) = token_split_after(&seen, choice.actor, o).expect("every option is an allocation");
                    assert_eq!(ts[j][..3], [after[0] as f32 / 8.0, after[1] as f32 / 8.0, after[2] as f32 / 8.0]);
                    assert!(seen_pools.insert(after), "{i}: the options are distinct allocations");
                }
            } else {
                others += 1;
                assert_eq!(e22.glob[..l21.fg], e21.glob[..], "glob {i}");
                assert_eq!(e22.glob[l21.fg], 0.0);
                assert!(ts.iter().all(|r| r.iter().all(|x| *x == 0.0)), "{i}: zero token-split columns on other kinds");
            }
        }
    }
    eprintln!("token splits {splits}, other questions {others}");
    assert!(splits >= 3 && others > 100);
}
