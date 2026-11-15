//! Training shards (docs/MCTS_BOT_PLAN.md 3.4): one directory of `.npy` files per shard plus `schema.json`. By default each
//! file is gzip-compressed (`sys.npy.gz`, ...: the features are mostly zeros, about 270 bytes per record instead of 12 KB);
//! [`ShardWriter::compress`] `false` writes plain `.npy` files that `numpy.load(mmap_mode="r")` maps.
//!
//! | file | dtype | shape |
//! |---|---|---|
//! | `sys` | f16 | `[N, MAX_SYS, FS]` |
//! | `sys_id` | i16 | `[N, MAX_SYS]` |
//! | `adj` | u8 | `[N, MAX_SYS, ADJ_BYTES]` (bit `j % 8` of byte `j / 8` of row `i`) |
//! | `seat` | f16 | `[N, SEATS, FP]` (actor first) |
//! | `seat_fac` | i16 | `[N, SEATS]` |
//! | `obj` | f16 | `[N, MAX_OBJ, FO]` |
//! | `obj_id` | i16 | `[N, MAX_OBJ]` |
//! | `glob` | f16 | `[N, FG]` |
//! | `ask_kind` | i16 | `[N]` |
//! | `opt` | f16 | `[ΣK, FA]` |
//! | `opt_kind` | i16 | `[ΣK]` |
//! | `opt_ptr` | i16 | `[ΣK, PTRS]` |
//! | `opt_mask` | u8 | `[ΣK]` |
//! | `opt_off` | u32 | `[N + 1]` (options of record `i`: `opt_off[i]..opt_off[i+1]`) |
//! | `pi` | f16 | `[ΣK]` (the policy target over the options; sums to 1 per record, or all 0 = no policy target) |
//! | `z` | f16 | `[N, SEATS]` (outcome, actor-relative: 1 for the winner, a tie split, 0 else) |
//! | `vp` | f16 | `[N, SEATS]` (final victory points / 10, actor-relative) |
//! | `meta` | i64 | `[N, META.len()]` |
//! | `zo` (optional, self-play) | f16 | `[N, SEATS]` (the outcome itself, actor-relative, when `z` holds a bootstrapped TD(lambda) target) |
//!
//! Outcomes are known at the end of a game only: [`ShardWriter::push`] buffers the game's records, [`ShardWriter::end_game`]
//! fills `z` and `vp` (given by absolute seat) and rotates them to the actor of each record. Self-play (lane L8) gives every record its
//! own value target with [`ShardWriter::push_finished`] (`z` = the TD(lambda) target, `zo` = the outcome).

use std::path::Path;

use crate::encode::{Encoded, Layout, ADJ_BYTES, FEATURE_VERSION, MAX_OBJ, MAX_SYS, PTRS, SEATS};
use crate::npy::{self, Dtype};

/// The meta columns, in order.
pub const META: [&str; 19] = [
    "game", "seed", "round", "actor", "faction", "ask_kind", "tree_kind", "smart", "picked", "decision", "k", "net", "sims", "rel0", "rel1", "rel2", "rel3",
    "played", "noise",
];

/// What a record says about itself (see [`META`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Meta {
    pub game: u64,
    pub seed: u64,
    pub round: u32,
    /// The actor's absolute seat.
    pub actor: u8,
    pub faction: i16,
    pub ask_kind: i16,
    /// `TreeKind::index`, -1 for a delegated ask.
    pub tree_kind: i8,
    pub smart: bool,
    /// The index of the played option (the rule bot's pick in pretraining).
    pub picked: u16,
    pub decision: u32,
    /// The net version that played (0: the rule bot).
    pub net: u32,
    /// Search simulations (0: none).
    pub sims: u32,
    /// The absolute seat of each actor-relative block.
    pub rel: [u8; SEATS],
    /// The index of the option actually played (differs from `picked` when the exploration noise played another one).
    pub played: u16,
    /// The exploration noise chose the played option (uniform among the kept options).
    pub noise: bool,
}

/// One decision with its policy target.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub enc: Encoded,
    /// `[K]`: the target distribution (or all 0: no policy loss).
    pub pi: Vec<f32>,
    pub meta: Meta,
}

/// `v` (absolute seats) in the actor-relative order of `m.rel`, divided by `div`.
fn rotate(m: &Meta, v: &[f32], div: f32) -> [f32; SEATS] {
    let mut out = [0.0; SEATS];
    for (i, seat) in m.rel.iter().enumerate() {
        out[i] = v.get(usize::from(*seat)).copied().unwrap_or(0.0) / div;
    }
    out
}

/// A finished record: the record, its value target, its VP target and (self-play) its outcome.
type Finished = (Record, [f32; SEATS], [f32; SEATS], Option<[f32; SEATS]>);

/// Collects records; writes them as one shard.
#[derive(Default)]
pub struct ShardWriter {
    pending: Vec<Record>,
    done: Vec<Finished>,
    /// Names of the columns (from [`crate::encode::column_names`]), written to `schema.json`.
    pub names: Option<[Vec<String>; 5]>,
    /// Write `.npy` files without gzip.
    pub plain: bool,
    /// The solo line's time labels (`tl.npy`, f32 `[N, TL_WIDTH]`), one row per finished record in push order; written when every record has one.
    tl: Vec<[f32; TL_WIDTH]>,
}

/// Width of a `tl` row: slot, event, offset, phase, vp, t, round, actions, the 10 milestone remainders, then the game-end slot and offset (the first win
/// of ANY seat, `docs/MCTS_SOLO.md`).
pub const TL_WIDTH: usize = 20;

impl ShardWriter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the files are gzip-compressed (the default).
    #[must_use]
    pub const fn compress(&self) -> bool {
        !self.plain
    }

    /// Records finished (with an outcome).
    #[must_use]
    pub fn len(&self) -> usize {
        self.done.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.done.is_empty()
    }

    /// A record of the game in progress.
    pub fn push(&mut self, r: Record) {
        debug_assert_eq!(r.pi.len(), r.enc.k());
        self.pending.push(r);
    }

    /// The game ended: `z` and `vp` by absolute seat. Records are rotated to their actor.
    pub fn end_game(&mut self, z: &[f32], vp: &[f32]) {
        for r in std::mem::take(&mut self.pending) {
            let (zr, vr) = (rotate(&r.meta, z, 1.0), rotate(&r.meta, vp, 10.0));
            self.done.push((r, zr, vr, None));
        }
    }

    /// A finished record with its own value target `z` (absolute seats), the final points `vp` (absolute) and optionally the outcome
    /// `zo` (absolute; written as the `zo` column when any record has one). Rotated to the record's actor.
    pub fn push_finished(&mut self, r: Record, z: &[f32], vp: &[f32], zo: Option<&[f32]>) {
        debug_assert_eq!(r.pi.len(), r.enc.k());
        let (zr, vr) = (rotate(&r.meta, z, 1.0), rotate(&r.meta, vp, 10.0));
        let or = zo.map(|o| rotate(&r.meta, o, 1.0));
        self.done.push((r, zr, vr, or));
    }

    /// The time-label row of the record pushed last (`push_finished`).
    pub fn push_tl(&mut self, row: [f32; TL_WIDTH]) {
        self.tl.push(row);
    }

    /// Drop the records of a game that did not end (an error).
    pub fn drop_game(&mut self) {
        self.pending.clear();
    }

    /// Write the finished records to `dir` (created) and forget them.
    ///
    /// # Errors
    /// I/O.
    pub fn write(&mut self, dir: &Path) -> std::io::Result<usize> {
        std::fs::create_dir_all(dir)?;
        let n = self.done.len();
        // The layout of the records (all of one feature version): by the width of the first system block.
        let layout = self
            .done
            .first()
            .and_then(|d| {
                // Every version, with the old and the full kind count (docs/MCTS_NEWKINDS.md).
                [2u32, 3, 4, 5]
                    .into_iter()
                    .flat_map(|v| [crate::kind::BASE_KINDS, crate::kind::KINDS_18, crate::kind::KINDS_21, crate::kind::TreeKind::ALL.len()].into_iter().filter_map(move |k| Layout::with_kinds(v, k)))
                    .find(|l| l.fs * MAX_SYS == d.0.enc.sys.len() && l.fp * SEATS == d.0.enc.seat.len() && l.fg == d.0.enc.glob.len())
            })
            .or_else(|| Layout::of(FEATURE_VERSION))
            .expect("the latest layout exists");
        let (fs, fp, fo, fg, fa) = (layout.fs, layout.fp, layout.fo, layout.fg, layout.fa);
        let mut sys = Vec::with_capacity(n * MAX_SYS * fs);
        let mut sys_id = Vec::with_capacity(n * MAX_SYS);
        let mut adj = Vec::with_capacity(n * MAX_SYS * ADJ_BYTES);
        let mut seat = Vec::with_capacity(n * SEATS * fp);
        let mut seat_fac = Vec::with_capacity(n * SEATS);
        let mut obj = Vec::with_capacity(n * MAX_OBJ * fo);
        let mut obj_id = Vec::with_capacity(n * MAX_OBJ);
        let mut glob = Vec::with_capacity(n * fg);
        let mut ask_kind = Vec::with_capacity(n);
        let (mut opt, mut opt_kind, mut opt_ptr, mut opt_mask, mut pi) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut opt_off = vec![0u32];
        let mut z = Vec::with_capacity(n * SEATS);
        let mut vp = Vec::with_capacity(n * SEATS);
        let mut meta = Vec::with_capacity(n * META.len());
        let with_zo = self.done.iter().any(|d| d.3.is_some());
        // The pair list of fused records (docs/MCTS_NEWKINDS.md): written only when a record has one; other rows are (option, -1).
        let with_pairs = self.done.iter().any(|d| !d.0.enc.opt_pair.is_empty());
        let mut opt_pair: Vec<i16> = Vec::new();
        let mut zo = Vec::with_capacity(if with_zo { n * SEATS } else { 0 });
        for (r, zr, vr, or) in &self.done {
            if with_zo {
                zo.extend_from_slice(or.as_ref().unwrap_or(zr));
            }
            let e = &r.enc;
            sys.extend_from_slice(&e.sys);
            sys_id.extend_from_slice(&e.sys_id);
            adj.extend_from_slice(&e.adj);
            seat.extend_from_slice(&e.seat);
            seat_fac.extend_from_slice(&e.seat_fac);
            obj.extend_from_slice(&e.obj);
            obj_id.extend_from_slice(&e.obj_id);
            glob.extend_from_slice(&e.glob);
            ask_kind.push(e.ask_kind);
            opt.extend_from_slice(&e.opt);
            opt_kind.extend_from_slice(&e.opt_kind);
            opt_ptr.extend_from_slice(&e.opt_ptr);
            if with_pairs {
                if e.opt_pair.len() == 2 * e.k() {
                    opt_pair.extend_from_slice(&e.opt_pair);
                } else {
                    opt_pair.extend((0..e.k()).flat_map(|j| [i16::try_from(j).unwrap_or(-1), -1]));
                }
            }
            opt_mask.extend(e.mask.iter().map(|m| u8::from(*m)));
            pi.extend_from_slice(&r.pi);
            opt_off.push(u32::try_from(opt_kind.len()).unwrap_or(u32::MAX));
            z.extend_from_slice(zr);
            vp.extend_from_slice(vr);
            let m = &r.meta;
            meta.extend_from_slice(&[
                m.game as i64,
                m.seed as i64,
                i64::from(m.round),
                i64::from(m.actor),
                i64::from(m.faction),
                i64::from(m.ask_kind),
                i64::from(m.tree_kind),
                i64::from(m.smart),
                i64::from(m.picked),
                i64::from(m.decision),
                e.k() as i64,
                i64::from(m.net),
                i64::from(m.sims),
                i64::from(m.rel[0]),
                i64::from(m.rel[1]),
                i64::from(m.rel[2]),
                i64::from(m.rel[3]),
                i64::from(m.played),
                i64::from(m.noise),
            ]);
        }
        let k = opt_kind.len();
        let plain = self.plain;
        let put = |path: &Path, dtype: Dtype, shape: &[usize], data: &[u8]| {
            if plain {
                npy::write(path, dtype, shape, data)
            } else {
                let mut gz = path.as_os_str().to_owned();
                gz.push(".gz");
                npy::write_gz(Path::new(&gz), dtype, shape, data)
            }
        };
        put(&dir.join("sys.npy"), Dtype::F16, &[n, MAX_SYS, fs], &npy::f16_bytes(&sys))?;
        put(&dir.join("sys_id.npy"), Dtype::I16, &[n, MAX_SYS], &npy::i16_bytes(&sys_id))?;
        put(&dir.join("adj.npy"), Dtype::U8, &[n, MAX_SYS, ADJ_BYTES], &adj)?;
        put(&dir.join("seat.npy"), Dtype::F16, &[n, SEATS, fp], &npy::f16_bytes(&seat))?;
        put(&dir.join("seat_fac.npy"), Dtype::I16, &[n, SEATS], &npy::i16_bytes(&seat_fac))?;
        put(&dir.join("obj.npy"), Dtype::F16, &[n, MAX_OBJ, fo], &npy::f16_bytes(&obj))?;
        put(&dir.join("obj_id.npy"), Dtype::I16, &[n, MAX_OBJ], &npy::i16_bytes(&obj_id))?;
        put(&dir.join("glob.npy"), Dtype::F16, &[n, fg], &npy::f16_bytes(&glob))?;
        put(&dir.join("ask_kind.npy"), Dtype::I16, &[n], &npy::i16_bytes(&ask_kind))?;
        put(&dir.join("opt.npy"), Dtype::F16, &[k, fa], &npy::f16_bytes(&opt))?;
        put(&dir.join("opt_kind.npy"), Dtype::I16, &[k], &npy::i16_bytes(&opt_kind))?;
        put(&dir.join("opt_ptr.npy"), Dtype::I16, &[k, PTRS], &npy::i16_bytes(&opt_ptr))?;
        put(&dir.join("opt_mask.npy"), Dtype::U8, &[k], &opt_mask)?;
        put(&dir.join("opt_off.npy"), Dtype::U32, &[n + 1], &npy::u32_bytes(&opt_off))?;
        put(&dir.join("pi.npy"), Dtype::F16, &[k], &npy::f16_bytes(&pi))?;
        put(&dir.join("z.npy"), Dtype::F16, &[n, SEATS], &npy::f16_bytes(&z))?;
        put(&dir.join("vp.npy"), Dtype::F16, &[n, SEATS], &npy::f16_bytes(&vp))?;
        put(&dir.join("meta.npy"), Dtype::I64, &[n, META.len()], &npy::i64_bytes(&meta))?;
        if with_pairs {
            put(&dir.join("opt_pair.npy"), Dtype::I16, &[k, 2], &npy::i16_bytes(&opt_pair))?;
        }
        if with_zo {
            put(&dir.join("zo.npy"), Dtype::F16, &[n, SEATS], &npy::f16_bytes(&zo))?;
        }
        if self.tl.len() == n && n > 0 {
            let flat: Vec<f32> = self.tl.iter().flatten().copied().collect();
            let bytes: Vec<u8> = flat.iter().flat_map(|v| v.to_le_bytes()).collect();
            put(&dir.join("tl.npy"), Dtype::F32, &[n, TL_WIDTH], &bytes)?;
        }
        self.tl.clear();
        std::fs::write(dir.join("schema.json"), crate::schema::json(self.names.as_ref(), layout))?;
        self.done.clear();
        Ok(n)
    }
}
