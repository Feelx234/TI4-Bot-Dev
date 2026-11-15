//! docs/MCTS_NEWKINDS.md: a net widened by `tools/mcts/expand_kinds.py` gives bit for bit the outputs of the old net on every question of
//! an old kind (the old net reads the 13-kind encoding, the expanded one the 18-kind encoding of the same question).
//!
//! The nets: env `TI4_NEWKINDS_NETS=OLD.t4w,EXPANDED.t4w`, default W5f and its expansion under `/root/deploytmp`; skipped when absent.

use ti4_engine_core::choice::Choice;
use ti4_engine_core::seen::Seen;
use ti4_engine_core::state::CoreState;
use ti4_mcts_features::encode::{Encoder, Layout, MAX_OBJ, MAX_SYS, SEATS};
use ti4_mcts_features::kind::{self, TreeKind, BASE_KINDS};
use ti4_mcts_lab::{rule_bot, start, Asked, Decide, Table};
use ti4_mcts_net::{Net, Scratch};

struct AllKinds(Vec<(CoreState, Choice)>);

impl Decide for AllKinds {
    fn decide(&mut self, t: &Table, a: &Asked<'_>) -> Result<usize, String> {
        if kind::choice_tree_kind(a.choice).is_some() && a.choice.opts.len() >= 2 {
            self.0.push((a.at.clone(), a.choice.clone()));
        }
        Ok(rule_bot(t, a).0)
    }
}

fn nets(expanded: &str) -> Option<(Net, Net)> {
    let spec = std::env::var("TI4_NEWKINDS_NETS").unwrap_or_else(|_| format!("/root/deploytmp/reach/nets/reach-w5f/weights.t4w,{expanded}"));
    let (a, b) = spec.split_once(',')?;
    if !std::path::Path::new(a).exists() || !std::path::Path::new(b).exists() {
        eprintln!("skipped: {spec} not found");
        return None;
    }
    Some((Net::load(std::path::Path::new(a)).expect("old net"), Net::load(std::path::Path::new(b)).expect("expanded net")))
}

#[test]
fn the_expanded_net_is_the_old_net_on_the_old_kinds() {
    check("/root/deploytmp/newkinds/w5f-k18.t4w");
}

#[test]
fn the_fused_layout_net_is_the_old_net_on_the_old_kinds() {
    check("/root/deploytmp/newkinds/w5f-k21.t4w");
}

fn check(expanded: &str) {
    let Some((old, new)) = nets(expanded) else { return };
    assert_eq!(old.dims.kinds, BASE_KINDS);
    let kinds = new.dims.kinds;
    let v = old.dims.feature_version;
    assert_eq!(new.dims.feature_version, v);
    for (net, kinds) in [(&old, BASE_KINDS), (&new, kinds)] {
        let l = Layout::with_kinds(v, kinds).unwrap();
        assert!(net.fits(l.fs, l.fp, l.fo, l.fg, l.fa, MAX_SYS, MAX_OBJ, SEATS), "the header widths are the layout's ({kinds} kinds)");
    }
    let (mut s1, mut s2) = (Scratch::default(), Scratch::default());
    let (mut n_old, mut n_new) = (0usize, 0usize);
    for seed in [21u64, 22] {
        let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
        let mut all = AllKinds(Vec::new());
        let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
        let (mut e13, mut e18) = (Encoder::with_version(v), Encoder::with_version(v).with_kinds(kinds));
        for (i, (core, choice)) in all.0.iter().enumerate() {
            let seen = Seen::new(core, t.kernel, choice.actor);
            let (a, b) = (e13.encode(&seen, choice), e18.encode(&seen, choice));
            let (oa, ob) = (old.forward(&a, &mut s1), new.forward(&b, &mut s2));
            if kind::choice_tree_kind(choice).is_some_and(TreeKind::is_new) {
                // A new kind: the expanded net's prior is untrained there; only check it runs.
                assert_eq!(ob.logits.len(), choice.opts.len());
                n_new += 1;
                continue;
            }
            let bits = |x: &[f32]| x.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
            assert_eq!((bits(&oa.win), bits(&oa.vp), bits(&oa.logits)), (bits(&ob.win), bits(&ob.vp), bits(&ob.logits)), "seed {seed} question {i} ({:?})", kind::choice_tree_kind(choice));
            n_old += 1;
        }
    }
    eprintln!("identical on {n_old} old-kind questions; {n_new} new-kind questions run");
    assert!(n_old > 100);
}

/// docs/MCTS_TOKENSPLIT.md: the 22-kind expansion of a 21-kind net (W5f, ck10) is that net, bit for bit, on every question that is not a
/// token split (old kinds and the other new kinds alike; the 21-kind net reads the 21-kind encoding, the expanded one the 22-kind one).
#[test]
fn the_token_split_net_is_the_fused_net_elsewhere() {
    for (a, b) in [("/root/deploytmp/newkinds/w5f-k21.t4w", "/root/deploytmp/tokensplit/w5f-k22.t4w"), ("/root/deploytmp/newkinds/ck10-k21.t4w", "/root/deploytmp/tokensplit/ck10-k22.t4w")] {
        if !std::path::Path::new(a).exists() || !std::path::Path::new(b).exists() {
            eprintln!("skipped: {a} / {b} not found");
            continue;
        }
        let (old, new) = (Net::load(std::path::Path::new(a)).expect("21-kind net"), Net::load(std::path::Path::new(b)).expect("22-kind net"));
        assert_eq!((old.dims.kinds, new.dims.kinds), (21, 22));
        let v = old.dims.feature_version;
        let (mut s1, mut s2) = (Scratch::default(), Scratch::default());
        let (mut same, mut split) = (0usize, 0usize);
        for seed in [21u64, 22] {
            let (t, mut pos) = start(&ti4_mcts_lab::spec(seed)).expect("the table builds");
            let mut all = AllKinds(Vec::new());
            let _ = ti4_mcts_lab::play(&t, &mut pos, &mut all, 6000, 12, |_, _| {});
            let (mut e21, mut e22) = (Encoder::with_version(v).with_kinds(21), Encoder::with_version(v).with_kinds(22));
            for (i, (core, choice)) in all.0.iter().enumerate() {
                let seen = Seen::new(core, t.kernel, choice.actor);
                let (x, y) = (e21.encode(&seen, choice), e22.encode(&seen, choice));
                let (ox, oy) = (old.forward(&x, &mut s1), new.forward(&y, &mut s2));
                if kind::choice_tree_kind(choice) == Some(TreeKind::TokenSplit) {
                    assert_eq!(oy.logits.len(), choice.opts.len());
                    split += 1;
                    continue;
                }
                let bits = |x: &[f32]| x.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
                assert_eq!((bits(&ox.win), bits(&ox.vp), bits(&ox.logits)), (bits(&oy.win), bits(&oy.vp), bits(&oy.logits)), "{b} seed {seed} question {i}");
                same += 1;
            }
        }
        eprintln!("{b}: identical on {same} questions; {split} token splits run");
        assert!(same > 100 && split > 0);
    }
}
