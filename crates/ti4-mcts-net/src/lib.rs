//! The forward pass of the MCTS policy + value net (docs/MCTS_BOT_PLAN.md 3.2 and 3.4, lane L4), in plain Rust over the
//! `.t4w` weights that `tools/mcts/ti4mcts/export.py` writes.
//!
//! The specification is `tools/mcts/ti4mcts/reference.py` (the NumPy forward pass, itself checked against PyTorch). The parity
//! test (`tests/parity.rs`) compares this crate with the fixtures the trainer writes, within 1e-4.
//!
//! Exact rewrites of the reference that make one record cheap (none changes a result beyond float rounding):
//!
//! * **Compaction**: the empty system and objective slots are dropped before the attention. They are masked as keys in the
//!   reference (their weight is `exp(-1e9) = 0`), and their own outputs are never read (the readout skips them, the
//!   option pointers name filled slots only). Seat tokens are kept, masked as keys when empty, as the reference does.
//! * **Sparse inputs**: a Linear skips the zero inputs (most features are zero).
//! * **Policy head split**: `p1 · [h, sys, obj, kind, opt]` is computed as `p1_h · h` once per record, `p1_sys · token` once
//!   per pointed system, `p1_obj · token` once per pointed objective, `p1_kind · kind_emb` once per kind bucket at load time,
//!   and only `p1_opt · opt` per option.
//!
//! The readout of the joint tokens (`config.pool`): format 1 files are the masked mean ("mean"); format 2 files are the learned
//! attention pooling ("attn": `pool_queries` learned queries plus one from `pool_cond([actor seat, global])`, multi-head over
//! the valid tokens through `pool_kv`, the query outputs concatenated into `pool_out`).
//!
//! The weights file: `b"T4MW"`, `u32` format (1 or 2), `u32` header length, the JSON header (`config`, `dims`, `tensors` with
//! `name`, `shape`, `offset` in floats), then the f32 data. A Linear weight is `[out, in]`; LayerNorm eps is 1e-5.

use std::path::Path;

use ti4_mcts_features::encode::Encoded;

/// The weights format of a mean-readout net (every net before the attention pooling).
pub const FORMAT: u32 = 1;
/// The weights format of an attention-pooling net.
pub const FORMAT_ATTN: u32 = 2;
const EPS: f32 = 1e-5;
const NEG: f32 = -1e9;

/// The model's hyper-parameters (`model.Config`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub d: usize,
    pub heads: usize,
    pub ff: usize,
    pub sys_blocks: usize,
    pub joint_blocks: usize,
    pub fac_dim: usize,
    pub obj_dim: usize,
    pub kind_dim: usize,
    pub head_hidden: usize,
    /// The readout of the joint tokens.
    pub pool: Pool,
    /// The learned queries of [`Pool::Attn`] (0 for [`Pool::Mean`]).
    pub pool_queries: usize,
}

/// The readout of the joint tokens (`model.Config.pool`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pool {
    /// The masked mean of the valid tokens (weights format 1).
    Mean,
    /// Learned attention pooling (weights format 2).
    Attn,
}

/// The feature dimensions the model was trained for (`Schema.dims`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dims {
    pub feature_version: u32,
    pub max_sys: usize,
    pub seats: usize,
    pub max_obj: usize,
    pub ptrs: usize,
    pub kind_buckets: usize,
    pub fs: usize,
    pub fp: usize,
    pub fo: usize,
    pub fg: usize,
    pub fa: usize,
    /// The tree kinds of the ask one-hot (`dims.kinds`; absent: the 13 of every net before docs/MCTS_NEWKINDS.md). A net searches only
    /// the kinds it knows.
    pub kinds: usize,
}

/// A Linear layer, the weight stored transposed (`[in][out]`) so that one input row adds a contiguous output row.
#[derive(Debug, Clone)]
struct Linear {
    n_in: usize,
    n_out: usize,
    wt: Vec<f32>,
    b: Vec<f32>,
    /// `wt` as f16 bits (the `f16-experiment` mode `ws` only; empty otherwise).
    #[cfg(feature = "f16-experiment")]
    wh: Vec<u16>,
}

// Index loops over equal-length reslices, not `zip`: without LTO, the generic `Zip::new` of the standard library is not
// always inlined across codegen units (it showed as 40 % of the time in a profile).
// Kernels are their own functions (not inlined): the `&mut` arguments are `noalias` there, which lets LLVM vectorise them.
//
// Run-time dispatch (docs/MCTS_SPEED_FMA.md): the kernels `gemm`, `axpy` (and `Linear::add_row`), `exp_shifted` and `Norm::row(s)` are
// generic bodies (`*_body`, `#[inline(always)]`) compiled twice: once for the build's own target (`*_static`) and once inside a
// `#[target_feature(enable = "avx2,fma")]` wrapper (`*_avx2`) that a baseline build (the alpha server) calls when the CPU has AVX2 and
// FMA. The bodies perform the same IEEE operations in the same order in every copy, so the AVX2 copy of a baseline build is bit-identical
// to its scalar copy. The one numerics choice is [`fused`]: whether `gemm` accumulates with fused multiply-adds.
#[inline(always)]
fn axpy_body(y: &mut [f32], a: f32, x: &[f32]) {
    let n = y.len().min(x.len());
    let (y, x) = (&mut y[..n], &x[..n]);
    for i in 0..n {
        y[i] += a * x[i];
    }
}

#[inline(never)]
fn axpy_static(y: &mut [f32], a: f32, x: &[f32]) {
    axpy_body(y, a, x);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline(never)]
fn axpy_avx2(y: &mut [f32], a: f32, x: &[f32]) {
    axpy_body(y, a, x);
}

/// `y += a * x` (the shorter length).
#[inline]
#[allow(unsafe_code)]
fn axpy(y: &mut [f32], a: f32, x: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    if kern() & K_AVX2 != 0 {
        // SAFETY: `K_AVX2` is set only when the CPU reports AVX2 and FMA (`choose`).
        unsafe {
            axpy_avx2(y, a, x);
        }
        return;
    }
    axpy_static(y, a, x);
}

/// `y += x W^T` over the nonzero inputs (`wt` is `[x.len()][n]`).
#[inline(always)]
fn add_row_body(wt: &[f32], n: usize, x: &[f32], y: &mut [f32]) {
    for (i, xi) in x.iter().enumerate() {
        if *xi != 0.0 {
            axpy_body(y, *xi, &wt[i * n..(i + 1) * n]);
        }
    }
}

#[inline(never)]
fn add_row_static(wt: &[f32], n: usize, x: &[f32], y: &mut [f32]) {
    add_row_body(wt, n, x, y);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline(never)]
fn add_row_avx2(wt: &[f32], n: usize, x: &[f32], y: &mut [f32]) {
    add_row_body(wt, n, x, y);
}

/// `x[j] = exp(x[j] - max)` for every `j`; returns the sum. A polynomial `exp` (relative error about 2e-7, well inside the
/// parity tolerance) that vectorises, instead of the libm call per element.
#[inline]
#[allow(unsafe_code)]
fn exp_shifted(x: &mut [f32], max: f32) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if kern() & K_AVX2 != 0 {
        // SAFETY: as in `axpy`.
        return unsafe { exp_shifted_avx2(x, max) };
    }
    exp_shifted_static(x, max)
}

#[inline(never)]
fn exp_shifted_static(x: &mut [f32], max: f32) -> f32 {
    exp_shifted_body(x, max)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline(never)]
fn exp_shifted_avx2(x: &mut [f32], max: f32) -> f32 {
    exp_shifted_body(x, max)
}

#[inline(always)]
fn exp_shifted_body(x: &mut [f32], max: f32) -> f32 {
    const LOG2E: f32 = std::f32::consts::LOG2_E;
    const LN2_HI: f32 = 0.693_145_75;
    const LN2_LO: f32 = 1.428_606_8e-6;
    const ROUND: f32 = 12_582_912.0; // 1.5 * 2^23: adding and subtracting it rounds to an integer.
    // Selects and integer bit operations only (no `f32::max`, no saturating `as` casts): every step vectorises.
    for v in x.iter_mut() {
        let z = *v - max;
        let z = if z < -87.0 { -87.0 } else { z };
        let kr = z * LOG2E + ROUND;
        let k = kr - ROUND;
        // The integer `k` is in the low mantissa bits of `kr` (|k| < 2^22).
        let ki = kr.to_bits().wrapping_sub(ROUND.to_bits());
        let r = (z - k * LN2_HI) - k * LN2_LO;
        // exp(r) on |r| <= ln2/2: Taylor to degree 6.
        let p = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r * (1.0 / 720.0))))));
        let scale = f32::from_bits(ki.wrapping_add(127) << 23);
        *v = p * scale;
    }
    sum(x)
}

/// The sum of `x` in eight lanes (vectorises; a plain `iter().sum()` of floats is a sequential chain).
#[inline(always)]
fn sum(x: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let full = x.len() / 8 * 8;
    for c in x[..full].chunks_exact(8) {
        for l in 0..8 {
            acc[l] += c[l];
        }
    }
    acc.iter().sum::<f32>() + x[full..].iter().sum::<f32>()
}

/// The maximum of `x` (finite inputs) in eight lanes; `f32::MIN` when empty.
#[inline(always)]
fn max_of(x: &[f32]) -> f32 {
    let mut acc = [f32::MIN; 8];
    let full = x.len() / 8 * 8;
    for c in x[..full].chunks_exact(8) {
        for l in 0..8 {
            acc[l] = if c[l] > acc[l] { c[l] } else { acc[l] };
        }
    }
    let mut m = f32::MIN;
    for v in acc.iter().chain(x[full..].iter()) {
        m = if *v > m { *v } else { m };
    }
    m
}

#[inline(always)]
fn add(y: &mut [f32], x: &[f32]) {
    let n = y.len().min(x.len());
    let (y, x) = (&mut y[..n], &x[..n]);
    for i in 0..n {
        y[i] += x[i];
    }
}

impl Linear {
    /// From the PyTorch layout `w [out, in]`.
    fn new(w: &[f32], b: &[f32], n_out: usize, n_in: usize) -> Self {
        let mut wt = vec![0.0; n_in * n_out];
        for o in 0..n_out {
            for i in 0..n_in {
                wt[i * n_out + o] = w[o * n_in + i];
            }
        }
        Self::of(n_in, n_out, wt, b.to_vec())
    }

    fn of(n_in: usize, n_out: usize, wt: Vec<f32>, b: Vec<f32>) -> Self {
        #[cfg(feature = "f16-experiment")]
        let wh = f16x::halves(&wt);
        Self {
            n_in,
            n_out,
            wt,
            b,
            #[cfg(feature = "f16-experiment")]
            wh,
        }
    }

    /// The columns `lo..hi` of the input side as their own layer (no bias).
    fn columns(&self, lo: usize, hi: usize) -> Self {
        Self::of(hi - lo, self.n_out, self.wt[lo * self.n_out..hi * self.n_out].to_vec(), vec![0.0; self.n_out])
    }

    /// `y = b + x W^T` for one row; zero inputs are skipped.
    #[inline]
    fn row(&self, x: &[f32], y: &mut [f32]) {
        debug_assert_eq!(x.len(), self.n_in);
        y.copy_from_slice(&self.b);
        self.add_row(x, y);
    }

    /// `y += x W^T` (no bias).
    #[inline]
    #[allow(unsafe_code)]
    fn add_row(&self, x: &[f32], y: &mut [f32]) {
        #[cfg(feature = "f16-experiment")]
        if let Some(()) = f16x::add_row(self, x, y) {
            return;
        }
        #[cfg(target_arch = "x86_64")]
        if kern() & K_AVX2 != 0 {
            // SAFETY: as in `axpy`.
            unsafe {
                add_row_avx2(&self.wt, self.n_out, x, y);
            }
            return;
        }
        add_row_static(&self.wt, self.n_out, x, y);
    }

    /// Every row of `x` (`rows x n_in`) into `y` (`rows x n_out`, resized): `y = b + x W^T` through [`gemm`].
    fn rows(&self, x: &[f32], rows: usize, y: &mut Vec<f32>, buf: &mut GemmBuf) {
        y.resize(rows * self.n_out, 0.0);
        #[cfg(feature = "f16-experiment")]
        if let Some(()) = f16x::rows(self, x, rows, y) {
            return;
        }
        gemm(Mat { a: x, stride: self.n_in }, rows, self.n_in, Mat { a: &self.wt, stride: self.n_out }, self.n_out, y, self.n_out, Some(&self.b), buf);
    }
}

/// Output columns per register tile of the build's own [`gemm`]: two vectors of the widest unit this build targets (AVX: 8 lanes,
/// else SSE2: 4).
#[cfg(target_feature = "avx")]
pub const TILE: usize = 16;
#[cfg(not(target_feature = "avx"))]
pub const TILE: usize = 8;
/// Output columns per register tile of the run-time AVX2 copy of [`gemm`].
#[cfg(target_arch = "x86_64")]
const TILE_AVX2: usize = 16;
/// Rows per register tile of [`gemm`]: `2 * ROWS` vector accumulators (12 of the 16 vector registers).
const ROWS: usize = 6;
/// [`gemm`] packs the input rows of a tile when the product has at least this many column blocks.
const PACK_MIN_BLOCKS: usize = 3;

/// The vector extensions this build of the forward pass was compiled for: `tools/mcts/build_bins.sh` builds the search and
/// evaluation binaries with `-C target-cpu=x86-64-v3` ("avx2+fma"); every other build (production, wasm, plain `cargo`) is
/// "baseline". What actually runs (run-time dispatch, fused or not) is [`kernel`].
#[must_use]
pub const fn simd() -> &'static str {
    if cfg!(all(target_feature = "fma", target_feature = "avx2")) {
        "avx2+fma"
    } else if cfg!(target_feature = "avx") {
        "avx"
    } else {
        "baseline"
    }
}

/// [`kern`] bits: chosen (never 0 once chosen), the run-time AVX2 copies, fused multiply-adds in `gemm`.
const K_SET: u8 = 1;
const K_AVX2: u8 = 2;
const K_FMA: u8 = 4;
static KERNEL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether this CPU has AVX2 and FMA (run-time check).
fn avx2_fma_detected() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// The kernel bits for a numerics choice (`fma`: `None` = the default) and whether run-time dispatch is allowed.
///
/// * Dispatch: a build compiled without AVX2 uses the AVX2 copies when the CPU has AVX2 + FMA (a build compiled with them already
///   is that code).
/// * Fused: the default is the cargo feature `fma` or a build compiled with FMA (`x86-64-v3`, the generator binaries: their numbers
///   stay what they were); every other build defaults to separate multiply and add, bit-identical to the scalar baseline and the
///   wasm. Fused needs FMA hardware in the code that runs; without it the choice falls back to separate operations.
fn choose(fma: Option<bool>, dispatch: bool) -> u8 {
    let static_avx2 = cfg!(all(target_feature = "avx2", target_feature = "fma"));
    let avx2 = dispatch && !static_avx2 && avx2_fma_detected();
    let fma_hw = cfg!(target_feature = "fma") || avx2;
    let want = fma.unwrap_or(cfg!(feature = "fma") || cfg!(target_feature = "fma"));
    K_SET | if avx2 { K_AVX2 } else { 0 } | if want && fma_hw { K_FMA } else { 0 }
}

/// The kernel bits, chosen on first use from the environment: `TI4_NET_FMA=1|0` (fused multiply-adds in `gemm`; unset: the
/// build's default, see [`choose`]) and `TI4_NET_SIMD=0` (no run-time AVX2 dispatch).
#[inline]
fn kern() -> u8 {
    let k = KERNEL.load(std::sync::atomic::Ordering::Relaxed);
    if k != 0 {
        return k;
    }
    let env = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let fma = env("TI4_NET_FMA").map(|v| !matches!(v.as_str(), "0" | "off" | "false" | "no"));
    let dispatch = env("TI4_NET_SIMD").is_none_or(|v| !matches!(v.as_str(), "0" | "off" | "false" | "no"));
    let k = choose(fma, dispatch);
    KERNEL.store(k, std::sync::atomic::Ordering::Relaxed);
    k
}

/// Set the kernel choice for the whole process (tests and benches; the environment is not read afterwards): `fma` as
/// `TI4_NET_FMA`, `dispatch` as `TI4_NET_SIMD`.
pub fn set_kernel(fma: Option<bool>, dispatch: bool) {
    KERNEL.store(choose(fma, dispatch), std::sync::atomic::Ordering::Relaxed);
}

/// Whether `gemm` runs with fused multiply-adds (the numerics of the generator binaries).
#[must_use]
pub fn fused() -> bool {
    kern() & K_FMA != 0
}

/// What runs: "avx2+fma (compiled)", "avx2 (run-time)", "baseline", each with "fused" or "separate" multiply-adds.
#[must_use]
pub fn kernel() -> String {
    let k = kern();
    let path = if k & K_AVX2 != 0 { "avx2 (run-time)".to_owned() } else { format!("{} (compiled)", simd()) };
    format!("{path}, {}", if k & K_FMA != 0 { "fused" } else { "separate mul+add" })
}

/// `a * b + c`, fused when `F` (one rounding); `F` is chosen only where the code has FMA hardware (a library call otherwise).
#[inline(always)]
fn fmadd<const F: bool>(a: f32, b: f32, c: f32) -> f32 {
    if F { a.mul_add(b, c) } else { a * b + c }
}

/// A row-major matrix view: row `r` starts at `a[r * stride]`.
#[derive(Clone, Copy)]
struct Mat<'a> {
    a: &'a [f32],
    stride: usize,
}

/// `y[r * ys + o] = bias[o] + sum_i x[r][i] * w[i][o]` for `r < rows`, `o < no`, `i < ni` (no `bias`: 0).
///
/// Register tiles of [`ROWS`] rows by `T` columns accumulate over the whole `ni` in registers, then the bias is added and
/// the tile stored. The `ROWS` input rows of a tile are first packed column-major (`[ni][ROWS]`, one contiguous load per step);
/// a last partial column block is copied once into a zero-padded `[ni][T]` block so that every tile is full width; the last
/// rows run through a one-row tile. The slices are cut once per tile so that the inner loops carry no bounds checks. Every
/// output is the same chain of (fused when `F`) multiply-adds over `i` whatever the tile width and path, so the result depends
/// only on `F`.
#[allow(clippy::too_many_arguments)]
#[inline]
#[allow(unsafe_code)]
fn gemm(x: Mat<'_>, rows: usize, ni: usize, w: Mat<'_>, no: usize, y: &mut [f32], ys: usize, bias: Option<&[f32]>, buf: &mut GemmBuf) {
    #[cfg(feature = "f16-experiment")]
    let (xh, wh);
    #[cfg(feature = "f16-experiment")]
    let (x, w) = match f16x::round_inputs(x, rows, ni, w, no) {
        Some((a, b)) => {
            (xh, wh) = (a, b);
            (Mat { a: &xh, stride: ni }, Mat { a: &wh, stride: no })
        }
        None => (x, w),
    };
    let k = kern();
    #[cfg(target_arch = "x86_64")]
    if k & K_AVX2 != 0 {
        // SAFETY: as in `axpy`.
        unsafe {
            if k & K_FMA != 0 {
                gemm_avx2::<true>(x, rows, ni, w, no, y, ys, bias, buf);
            } else {
                gemm_avx2::<false>(x, rows, ni, w, no, y, ys, bias, buf);
            }
        }
        return;
    }
    if k & K_FMA != 0 {
        gemm_static::<true>(x, rows, ni, w, no, y, ys, bias, buf);
    } else {
        gemm_static::<false>(x, rows, ni, w, no, y, ys, bias, buf);
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn gemm_static<const F: bool>(x: Mat<'_>, rows: usize, ni: usize, w: Mat<'_>, no: usize, y: &mut [f32], ys: usize, bias: Option<&[f32]>, buf: &mut GemmBuf) {
    gemm_body::<TILE, F>(x, rows, ni, w, no, y, ys, bias, buf);
}

#[cfg(target_arch = "x86_64")]
#[allow(clippy::too_many_arguments)]
#[target_feature(enable = "avx2,fma")]
#[inline(never)]
fn gemm_avx2<const F: bool>(x: Mat<'_>, rows: usize, ni: usize, w: Mat<'_>, no: usize, y: &mut [f32], ys: usize, bias: Option<&[f32]>, buf: &mut GemmBuf) {
    gemm_body::<TILE_AVX2, F>(x, rows, ni, w, no, y, ys, bias, buf);
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn gemm_body<const T: usize, const F: bool>(x: Mat<'_>, rows: usize, ni: usize, w: Mat<'_>, no: usize, y: &mut [f32], ys: usize, bias: Option<&[f32]>, buf: &mut GemmBuf) {
    let full_o = no / T * T;
    let part = no - full_o;
    if part > 0 {
        buf.pad.clear();
        buf.pad.resize(ni * T, 0.0);
        for i in 0..ni {
            buf.pad[i * T..i * T + part].copy_from_slice(&w.a[i * w.stride + full_o..i * w.stride + no]);
        }
    }
    let mut r = 0;
    // Few column blocks (the attention products): packing would cost as much as the product, so the rows are read in place.
    let packed = full_o / T + usize::from(part > 0) >= PACK_MIN_BLOCKS;
    while !packed && r + ROWS <= rows {
        let xr: [&[f32]; ROWS] = std::array::from_fn(|k| &x.a[(r + k) * x.stride..(r + k) * x.stride + ni]);
        let mut o = 0;
        while o < full_o {
            let acc = tile_direct::<ROWS, T, F>(&xr, &w.a[o..], w.stride);
            store(&acc, y, r, ys, o, T, bias);
            o += T;
        }
        if part > 0 {
            let acc = tile_direct::<ROWS, T, F>(&xr, &buf.pad, T);
            store(&acc, y, r, ys, full_o, part, bias);
        }
        r += ROWS;
    }
    while r + ROWS <= rows {
        buf.pack.resize(ni * ROWS, 0.0);
        let xr: [&[f32]; ROWS] = std::array::from_fn(|k| &x.a[(r + k) * x.stride..(r + k) * x.stride + ni]);
        for (i, p) in buf.pack.chunks_exact_mut(ROWS).enumerate() {
            for k in 0..ROWS {
                p[k] = xr[k][i];
            }
        }
        let mut o = 0;
        while o < full_o {
            let acc = tile_packed::<T, F>(&buf.pack, ni, &w.a[o..], w.stride);
            store(&acc, y, r, ys, o, T, bias);
            o += T;
        }
        if part > 0 {
            let acc = tile_packed::<T, F>(&buf.pack, ni, &buf.pad, T);
            store(&acc, y, r, ys, full_o, part, bias);
        }
        r += ROWS;
    }
    // The last `rows % ROWS` rows (and every row of a product with fewer rows than `ROWS`) go through one tile of exactly that
    // many rows: a one-row tile is bound by the latency of its two accumulators (a quarter of the FMA throughput). Every output
    // is the same chain of multiply-adds over `i` as in any other tile, so the result is bit-identical.
    match rows - r {
        0 => {}
        1 => tail_rows::<1, T, F>(x, r, ni, w, no, y, ys, bias, buf),
        2 => tail_rows::<2, T, F>(x, r, ni, w, no, y, ys, bias, buf),
        3 => tail_rows::<3, T, F>(x, r, ni, w, no, y, ys, bias, buf),
        4 => tail_rows::<4, T, F>(x, r, ni, w, no, y, ys, bias, buf),
        _ => tail_rows::<5, T, F>(x, r, ni, w, no, y, ys, bias, buf),
    }
}

/// The rows `r..r + R` of [`gemm`] as one tile per column block, the input rows read in place.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn tail_rows<const R: usize, const T: usize, const F: bool>(x: Mat<'_>, r: usize, ni: usize, w: Mat<'_>, no: usize, y: &mut [f32], ys: usize, bias: Option<&[f32]>, buf: &GemmBuf) {
    let full_o = no / T * T;
    let part = no - full_o;
    let xr: [&[f32]; R] = std::array::from_fn(|k| &x.a[(r + k) * x.stride..(r + k) * x.stride + ni]);
    let mut o = 0;
    while o < full_o {
        let acc = tile_direct::<R, T, F>(&xr, &w.a[o..], w.stride);
        store(&acc, y, r, ys, o, T, bias);
        o += T;
    }
    if part > 0 {
        let acc = tile_direct::<R, T, F>(&xr, &buf.pad, T);
        store(&acc, y, r, ys, full_o, part, bias);
    }
}

/// Buffers of [`gemm`].
#[derive(Debug, Default, Clone)]
struct GemmBuf {
    pad: Vec<f32>,
    pack: Vec<f32>,
}

#[inline(always)]
fn store<const R: usize, const T: usize>(acc: &[[f32; T]; R], y: &mut [f32], r: usize, ys: usize, o: usize, width: usize, bias: Option<&[f32]>) {
    for (k, row) in acc.iter().enumerate() {
        let out = &mut y[(r + k) * ys + o..(r + k) * ys + o + width];
        match bias {
            Some(b) => {
                let b = &b[o..o + width];
                for l in 0..width {
                    out[l] = row[l] + b[l];
                }
            }
            None => out.copy_from_slice(&row[..width]),
        }
    }
}

/// `acc[k][l] = sum_i pack[i * ROWS + k] * w[i * ws + l]` for [`ROWS`] rows `k` and `T` columns `l` (`ni` steps).
#[inline(always)]
fn tile_packed<const T: usize, const F: bool>(pack: &[f32], ni: usize, w: &[f32], ws: usize) -> [[f32; T]; ROWS] {
    let mut acc = [[0.0f32; T]; ROWS];
    debug_assert!(ni == 0 || w.len() >= (ni - 1) * ws + T);
    for i in 0..ni {
        let (Some(Ok(a)), Some(Ok(wr))) =
            (pack.get(i * ROWS..i * ROWS + ROWS).map(<&[f32; ROWS]>::try_from), w.get(i * ws..i * ws + T).map(<&[f32; T]>::try_from))
        else {
            break;
        };
        for k in 0..ROWS {
            let c = &mut acc[k];
            for l in 0..T {
                c[l] = fmadd::<F>(a[k], wr[l], c[l]);
            }
        }
    }
    acc
}

/// [`tile_packed`] reading the `R` input rows in place (`xr[k][i]`).
#[inline(always)]
fn tile_direct<const R: usize, const T: usize, const F: bool>(xr: &[&[f32]; R], w: &[f32], ws: usize) -> [[f32; T]; R] {
    let mut acc = [[0.0f32; T]; R];
    let ni = xr[0].len();
    for i in 0..ni {
        let Some(Ok(wr)) = w.get(i * ws..i * ws + T).map(<&[f32; T]>::try_from) else { break };
        for k in 0..R {
            let a = xr[k][i];
            let c = &mut acc[k];
            for l in 0..T {
                c[l] = fmadd::<F>(a, wr[l], c[l]);
            }
        }
    }
    acc
}

#[derive(Debug, Clone)]
struct Norm {
    g: Vec<f32>,
    b: Vec<f32>,
}

impl Norm {
    #[inline]
    #[allow(unsafe_code)]
    fn row(&self, x: &[f32], y: &mut [f32]) {
        #[cfg(target_arch = "x86_64")]
        if kern() & K_AVX2 != 0 {
            // SAFETY: as in `axpy`.
            unsafe {
                norm_rows_avx2(&self.g, &self.b, x, 1, x.len(), y);
            }
            return;
        }
        norm_rows_static(&self.g, &self.b, x, 1, x.len(), y);
    }

    #[allow(unsafe_code)]
    fn rows(&self, x: &[f32], rows: usize, d: usize, y: &mut Vec<f32>) {
        y.resize(rows * d, 0.0);
        #[cfg(target_arch = "x86_64")]
        if kern() & K_AVX2 != 0 {
            // SAFETY: as in `axpy`.
            unsafe {
                norm_rows_avx2(&self.g, &self.b, x, rows, d, y);
            }
            return;
        }
        norm_rows_static(&self.g, &self.b, x, rows, d, y);
    }
}

#[inline(never)]
fn norm_rows_static(g: &[f32], b: &[f32], x: &[f32], rows: usize, d: usize, y: &mut [f32]) {
    for r in 0..rows {
        norm_row_body(g, b, &x[r * d..(r + 1) * d], &mut y[r * d..(r + 1) * d]);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline(never)]
fn norm_rows_avx2(g: &[f32], b: &[f32], x: &[f32], rows: usize, d: usize, y: &mut [f32]) {
    for r in 0..rows {
        norm_row_body(g, b, &x[r * d..(r + 1) * d], &mut y[r * d..(r + 1) * d]);
    }
}

/// LayerNorm of one row (`model.Block` `ln1`/`ln2`, `ln_out`).
#[inline(always)]
fn norm_row_body(g: &[f32], b: &[f32], x: &[f32], y: &mut [f32]) {
    let n = x.len();
    let (y, g, b) = (&mut y[..n], &g[..n], &b[..n]);
    let mu = sum(x) / n as f32;
    for i in 0..n {
        y[i] = x[i] - mu;
    }
    let mut acc = [0.0f32; 8];
    let full = n / 8 * 8;
    for c in y[..full].chunks_exact(8) {
        for l in 0..8 {
            acc[l] += c[l] * c[l];
        }
    }
    let var = (acc.iter().sum::<f32>() + y[full..].iter().map(|v| v * v).sum::<f32>()) / n as f32;
    let inv = 1.0 / (var + EPS).sqrt();
    for i in 0..n {
        y[i] = y[i] * inv * g[i] + b[i];
    }
}

/// `y` (`nq x d`, at stride `d`) `= softmax(Q_h K_h^T / sqrt(dh), masked) V_h` per head: `q` holds `nq` query rows (stride `q_stride`),
/// `kv` the keys and values of `t` rows (`[k | v]` at stride `kv_stride`, the values at column `v_off`). The attention of the
/// blocks and of the pooling.
#[allow(clippy::too_many_arguments)]
fn attend(q: &[f32], q_stride: usize, nq: usize, kv: &[f32], kv_stride: usize, k_off: usize, v_off: usize, t: usize, d: usize, heads: usize, bias: &[f32], key_valid: &[bool], y: &mut [f32], s: &mut AttnBuf) {
    let dh = d / heads;
    let scale = 1.0 / (dh as f32).sqrt();
    s.att.resize(nq * t, 0.0);
    s.kt.resize(dh * t, 0.0);
    for h in 0..heads {
        let (qo, ko, vo) = (h * dh, k_off + h * dh, v_off + h * dh);
        // The keys of this head transposed (`[dh][t]`), the scale folded in.
        for j in 0..t {
            let k = &kv[j * kv_stride + ko..j * kv_stride + ko + dh];
            for c in 0..dh {
                s.kt[c * t + j] = k[c] * scale;
            }
        }
        // The scores of every query at once: `att = Q_h K_h^T / sqrt(dh)` (`[nq][t]`).
        gemm(Mat { a: &q[qo..], stride: q_stride }, nq, dh, Mat { a: &s.kt, stride: t }, t, &mut s.att, t, None, &mut s.gb);
        for i in 0..nq {
            let att = &mut s.att[i * t..(i + 1) * t];
            if !bias.is_empty() {
                add(att, &bias[(h * nq + i) * t..(h * nq + i + 1) * t]);
            }
            if !key_valid.is_empty() {
                for j in 0..t {
                    if !key_valid[j] {
                        att[j] = NEG;
                    }
                }
            }
            let max = max_of(att);
            let inv = 1.0 / exp_shifted(att, max);
            for v in att.iter_mut() {
                *v *= inv;
            }
        }
        // `y_h = P V_h`, the values read in place (rows of stride `kv_stride`), written into the head's columns of `y`.
        gemm(Mat { a: &s.att, stride: t }, nq, t, Mat { a: &kv[vo..], stride: kv_stride }, dh, &mut y[qo..], d, None, &mut s.gb);
    }
}

/// Buffers of [`attend`].
#[derive(Debug, Default, Clone)]
struct AttnBuf {
    att: Vec<f32>,
    kt: Vec<f32>,
    gb: GemmBuf,
}

/// The learned attention pooling (`model.Net.readout`, `pool = "attn"`).
#[derive(Debug, Clone)]
struct AttnPool {
    /// The learned queries (`[nq][d]`) followed by a slot for the conditioned query.
    q: Vec<f32>,
    cond: Linear,
    kv: Linear,
    out: Linear,
}

impl AttnPool {
    /// The pooled `[d]` of `tokens` (`t x d`, after `ln_out`); `actor` is the actor's seat token, the last token the global one.
    #[allow(clippy::too_many_arguments)]
    fn forward(&self, tokens: &[f32], t: usize, d: usize, heads: usize, actor: usize, key_valid: &[bool], pooled: &mut [f32], s: &mut Scratch) {
        let nq = self.q.len() / d;
        let mut q = std::mem::take(&mut s.pq);
        q.clear();
        q.extend_from_slice(&self.q);
        let mut cat = std::mem::take(&mut s.cat);
        cat.clear();
        cat.extend_from_slice(&tokens[actor * d..(actor + 1) * d]);
        cat.extend_from_slice(&tokens[(t - 1) * d..t * d]);
        self.cond.row(&cat, &mut q[(nq - 1) * d..nq * d]);
        s.cat = cat;
        self.kv.rows(tokens, t, &mut s.qkv, &mut s.ab.gb);
        s.y.clear();
        s.y.resize(nq * d, 0.0);
        attend(&q, d, nq, &s.qkv, 2 * d, 0, d, t, d, heads, &[], key_valid, &mut s.y, &mut s.ab);
        self.out.row(&s.y, pooled);
        s.pq = q;
    }
}

/// A pre-LayerNorm transformer block (`model.Block`).
#[derive(Debug, Clone)]
struct Block {
    ln1: Norm,
    qkv: Linear,
    out: Linear,
    ln2: Norm,
    ff1: Linear,
    ff2: Linear,
}

/// Buffers reused between records (one per thread).
#[derive(Debug, Default, Clone)]
pub struct Scratch {
    x: Vec<f32>,
    n: Vec<f32>,
    qkv: Vec<f32>,
    y: Vec<f32>,
    o: Vec<f32>,
    f: Vec<f32>,
    ab: AttnBuf,
    sys_cache: SysCache,
    pq: Vec<f32>,
    tokens: Vec<f32>,
    valid: Vec<bool>,
    sys_slot: Vec<usize>,
    sys_of_slot: Vec<i32>,
    obj_of_slot: Vec<i32>,
    bias: Vec<f32>,
    cat: Vec<f32>,
    row: Vec<f32>,
    proj_sys: Vec<Option<usize>>,
    proj_obj: Vec<Option<usize>>,
    proj: Vec<f32>,
    hid: Vec<f32>,
}

/// Ids of the loaded nets.
static NET_IDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

/// Default capacity of the system-block cache (entries; about 35 KB each at 37 systems, feature v5, d 48: at most 9 MB per scratch,
/// that is per MCTS seat). 256 and 1,024 entries gave the same instruction count over 20 games at 64/16 (docs/MCTS_SPEED_FMA.md).
pub const SYS_CACHE_CAP: usize = 256;

/// The cache of the system block (`Net::run` step 1: `sys_in` and the system blocks), docs/MCTS_SPEED_FMA.md.
///
/// The block's output depends only on the filled system rows (in slot order) and the adjacency among them, so the key is exactly
/// that: the count, the adjacency bits and the rows' float bits. A hit compares the whole key (no hash-only match), so the cache is
/// exact. First in, first out at the capacity
/// `TI4_NET_SYS_CACHE` (entries; 0 = off; unset: [`SYS_CACHE_CAP`]).
#[derive(Debug, Default, Clone)]
struct SysCache {
    /// Capacity, read on first use (`None`: not read yet).
    cap: Option<usize>,
    /// The net whose entries these are.
    net: usize,
    map: std::collections::HashMap<u64, usize>,
    /// `(hash, key, value)` per slot.
    slots: Vec<(u64, Vec<u32>, Vec<f32>)>,
    next: usize,
    key: Vec<u32>,
    hash: u64,
    hits: u64,
    misses: u64,
}

impl SysCache {
    fn capacity(&mut self) -> usize {
        *self.cap.get_or_insert_with(|| std::env::var("TI4_NET_SYS_CACHE").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(SYS_CACHE_CAP))
    }

    /// Fill `x` (`ns x d`) from the cache when this block was seen; otherwise remember the key for [`Self::insert`].
    fn lookup(&mut self, net: usize, e: &Encoded, slots: &[usize], fs: usize, ab: usize, x: &mut [f32]) -> bool {
        if self.capacity() == 0 {
            return false;
        }
        if self.net != net {
            self.net = net;
            self.map.clear();
            self.slots.clear();
            self.next = 0;
        }
        // The key, dense (copies and a lane-parallel hash vectorise; a sparse key's branches cost more than they save): the count,
        // the adjacency bits among the filled slots, the filled rows' float bits.
        let k = &mut self.key;
        k.clear();
        k.push(slots.len() as u32);
        let (mut word, mut nb) = (0u32, 0u32);
        for &si in slots {
            let row = &e.adj[si * ab..(si + 1) * ab];
            for &sj in slots {
                word |= u32::from((row[sj / 8] >> (sj % 8)) & 1) << nb;
                nb += 1;
                if nb == 32 {
                    k.push(word);
                    (word, nb) = (0, 0);
                }
            }
        }
        k.push(word);
        for &slot in slots {
            k.extend(e.sys[slot * fs..(slot + 1) * fs].iter().map(|v| v.to_bits()));
        }
        let mut lanes = [0u64; 8];
        let full = k.len() / 8 * 8;
        for c in k[..full].chunks_exact(8) {
            for l in 0..8 {
                lanes[l] = (lanes[l] ^ u64::from(c[l])).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95).rotate_left(29);
            }
        }
        let mut h = k.len() as u64;
        for w in lanes.iter().copied().chain(k[full..].iter().map(|w| u64::from(*w))) {
            h = (h.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
        self.hash = h;
        if let Some(&at) = self.map.get(&h) {
            let (_, key, val) = &self.slots[at];
            if *key == self.key && val.len() == x.len() {
                x.copy_from_slice(val);
                self.hits += 1;
                return true;
            }
        }
        self.misses += 1;
        false
    }

    /// Store `x` under the key of the last [`Self::lookup`] (a miss).
    fn insert(&mut self, x: &[f32]) {
        let cap = self.capacity();
        if cap == 0 {
            return;
        }
        let at = if self.slots.len() < cap {
            self.slots.push((0, Vec::new(), Vec::new()));
            self.slots.len() - 1
        } else {
            let at = self.next;
            self.next = (self.next + 1) % cap;
            let old = self.slots[at].0;
            if self.map.get(&old) == Some(&at) {
                self.map.remove(&old);
            }
            at
        };
        let slot = &mut self.slots[at];
        slot.0 = self.hash;
        slot.1.clone_from(&self.key);
        slot.2.clear();
        slot.2.extend_from_slice(x);
        self.map.insert(self.hash, at);
    }
}

impl Scratch {
    /// Hits and misses of the system-block cache.
    #[must_use]
    pub fn sys_cache_stats(&self) -> (u64, u64) {
        (self.sys_cache.hits, self.sys_cache.misses)
    }
}

/// `x` rounded to f16 and back in place, bit for bit [`ti4_mcts_features::npy::f16_round`] of every element (the rounding of the
/// net input before each pass): F16C (`vcvtps2ph` / `vcvtph2ps`, round to nearest even) where the CPU has it, 8 at a time; a chunk
/// with a NaN takes the scalar path (the scalar round trip gives the canonical NaN). Checked over all 2^32 inputs
/// (`f16_round_slice_is_f16_round_everywhere`).
#[allow(unsafe_code)]
pub fn f16_round_slice(x: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if cfg!(target_feature = "f16c") || std::arch::is_x86_feature_detected!("f16c") {
        // SAFETY: the CPU has F16C (and so AVX).
        unsafe { f16_round_f16c(x) };
        return;
    }
    for v in x.iter_mut() {
        if *v != 0.0 {
            *v = ti4_mcts_features::npy::f16_round(*v);
        }
    }
}

/// Every float input of `e` rounded to f16 and back ([`f16_round_slice`] of each block): the precision the shards store and the
/// trainer sees, applied before each forward pass of a search.
pub fn round_inputs(e: &mut Encoded) {
    for x in [&mut e.sys, &mut e.seat, &mut e.obj, &mut e.glob, &mut e.opt] {
        f16_round_slice(x);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx,f16c")]
#[allow(unsafe_code)]
fn f16_round_f16c(x: &mut [f32]) {
    use std::arch::x86_64::{_CMP_UNORD_Q, _MM_FROUND_TO_NEAREST_INT, _mm256_cmp_ps, _mm256_cvtph_ps, _mm256_cvtps_ph, _mm256_loadu_ps, _mm256_movemask_ps, _mm256_storeu_ps};
    let mut chunks = x.chunks_exact_mut(8);
    for c in &mut chunks {
        // SAFETY: `c` holds exactly 8 floats; unaligned loads and stores.
        unsafe {
            let v = _mm256_loadu_ps(c.as_ptr());
            if _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_UNORD_Q>(v, v)) != 0 {
                for v in c.iter_mut() {
                    *v = ti4_mcts_features::npy::f16_round(*v);
                }
                continue;
            }
            _mm256_storeu_ps(c.as_mut_ptr(), _mm256_cvtph_ps(_mm256_cvtps_ph::<_MM_FROUND_TO_NEAREST_INT>(v)));
        }
    }
    for v in chunks.into_remainder() {
        *v = ti4_mcts_features::npy::f16_round(*v);
    }
}

/// The f16 measurement of docs/MCTS_SPEED_FMA.md (cargo feature `f16-experiment`, never in a shipped build). `TI4_NET_F16`, read when
/// a net is loaded:
///
/// * `w`: every weight rounded to f16 at load, kept and computed as f32 (the quality cost of f16-stored weights);
/// * `ws`: as `w`, the Linear layers reading their weights as f16 bits converted by F16C in the kernel (the speed of f16 storage;
///   bit-identical to `w`);
/// * `a16`: as `w`, every product input also rounded to f16 (f16 multiplies with f32 accumulation: the quality of f16 compute);
/// * `bf16`: weights and every product input rounded to bf16 (the quality of `vdpbf16ps`-style compute).
#[cfg(feature = "f16-experiment")]
#[allow(unsafe_code)]
mod f16x {
    use super::{K_AVX2, K_FMA, Linear, Mat, add_row_static, kern};
    use std::sync::atomic::{AtomicU8, Ordering};
    use ti4_mcts_features::npy::{f16_bits, f16_round, f16_value};

    pub(crate) const W: u8 = 1;
    pub(crate) const WS: u8 = 2;
    pub(crate) const A16: u8 = 3;
    pub(crate) const BF16: u8 = 4;
    static MODE: AtomicU8 = AtomicU8::new(0);

    pub(crate) fn mode() -> u8 {
        MODE.load(Ordering::Relaxed)
    }

    pub(crate) fn set_from_env() {
        let m = match std::env::var("TI4_NET_F16").unwrap_or_default().trim() {
            "w" => W,
            "ws" => WS,
            "a16" => A16,
            "bf16" => BF16,
            _ => 0,
        };
        MODE.store(m, Ordering::Relaxed);
    }

    fn bf16_round(v: f32) -> f32 {
        let b = v.to_bits();
        if v.is_nan() {
            return v;
        }
        f32::from_bits((b.wrapping_add(0x7fff + ((b >> 16) & 1))) & 0xffff_0000)
    }

    pub(crate) fn round_weight(v: f32) -> f32 {
        match mode() {
            0 => v,
            BF16 => bf16_round(v),
            _ => f16_round(v),
        }
    }

    fn round_act(v: f32) -> f32 {
        match mode() {
            A16 => f16_round(v),
            BF16 => bf16_round(v),
            _ => v,
        }
    }

    fn acts() -> bool {
        matches!(mode(), A16 | BF16)
    }

    pub(crate) fn halves(w: &[f32]) -> Vec<u16> {
        if mode() == WS { w.iter().map(|v| f16_bits(*v)).collect() } else { Vec::new() }
    }

    /// The product inputs rounded (modes `a16`, `bf16`), compact (`rows x ni`, `ni x no`).
    pub(crate) fn round_inputs(x: Mat<'_>, rows: usize, ni: usize, w: Mat<'_>, no: usize) -> Option<(Vec<f32>, Vec<f32>)> {
        if !acts() {
            return None;
        }
        let xs = (0..rows).flat_map(|r| x.a[r * x.stride..r * x.stride + ni].iter().map(|v| round_act(*v))).collect();
        let ws = (0..ni).flat_map(|i| w.a[i * w.stride..i * w.stride + no].iter().map(|v| round_act(*v))).collect();
        Some((xs, ws))
    }

    pub(crate) fn add_row(l: &Linear, x: &[f32], y: &mut [f32]) -> Option<()> {
        if acts() {
            let xr: Vec<f32> = x.iter().map(|v| round_act(*v)).collect();
            add_row_static(&l.wt, l.n_out, &xr, y);
            return Some(());
        }
        if mode() != WS || kern() & K_AVX2 == 0 && !cfg!(target_feature = "avx2") {
            return None;
        }
        // SAFETY: AVX2 + FMA (checked above or compiled) and F16C (every AVX2 + FMA CPU of this box; checked by the bench).
        unsafe { add_row_h(&l.wh, l.n_out, x, y) };
        Some(())
    }

    #[target_feature(enable = "avx2,fma,f16c")]
    fn add_row_h(wh: &[u16], n: usize, x: &[f32], y: &mut [f32]) {
        use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm256_add_ps, _mm256_cvtph_ps, _mm256_loadu_ps, _mm256_mul_ps, _mm256_set1_ps, _mm256_storeu_ps};
        let full = n / 8 * 8;
        for (i, xi) in x.iter().enumerate() {
            if *xi == 0.0 {
                continue;
            }
            let row = &wh[i * n..(i + 1) * n];
            let a = _mm256_set1_ps(*xi);
            let mut o = 0;
            while o < full {
                // SAFETY: `o + 8 <= n` for the row and for `y` (`y.len() >= n`).
                unsafe {
                    let w = _mm256_cvtph_ps(_mm_loadu_si128(row.as_ptr().add(o).cast::<__m128i>()));
                    let p = y.as_mut_ptr().add(o);
                    _mm256_storeu_ps(p, _mm256_add_ps(_mm256_loadu_ps(p), _mm256_mul_ps(a, w)));
                }
                o += 8;
            }
            for o in full..n {
                y[o] += *xi * f16_value(row[o]);
            }
        }
    }

    /// `y = b + x W^T` from the f16 weights (mode `ws`): tiles of up to 6 rows by 16 columns, rows read in place.
    pub(crate) fn rows(l: &Linear, x: &[f32], rows: usize, y: &mut [f32]) -> Option<()> {
        if mode() != WS || l.n_out % 16 != 0 || kern() & K_AVX2 == 0 && !cfg!(target_feature = "avx2") {
            return None;
        }
        let fused = kern() & K_FMA != 0;
        let mut r = 0;
        while r < rows {
            let rr = (rows - r).min(6);
            // SAFETY: as in `add_row`.
            unsafe {
                match (rr, fused) {
                    (6, true) => tile_h::<6, true>(l, x, r, y),
                    (6, false) => tile_h::<6, false>(l, x, r, y),
                    (5, true) => tile_h::<5, true>(l, x, r, y),
                    (5, false) => tile_h::<5, false>(l, x, r, y),
                    (4, true) => tile_h::<4, true>(l, x, r, y),
                    (4, false) => tile_h::<4, false>(l, x, r, y),
                    (3, true) => tile_h::<3, true>(l, x, r, y),
                    (3, false) => tile_h::<3, false>(l, x, r, y),
                    (2, true) => tile_h::<2, true>(l, x, r, y),
                    (2, false) => tile_h::<2, false>(l, x, r, y),
                    (_, true) => tile_h::<1, true>(l, x, r, y),
                    (_, false) => tile_h::<1, false>(l, x, r, y),
                }
            }
            r += rr;
        }
        Some(())
    }

    #[target_feature(enable = "avx2,fma,f16c")]
    fn tile_h<const R: usize, const F: bool>(l: &Linear, x: &[f32], r: usize, y: &mut [f32]) {
        use std::arch::x86_64::{__m128i, __m256, _mm_loadu_si128, _mm256_add_ps, _mm256_cvtph_ps, _mm256_fmadd_ps, _mm256_loadu_ps, _mm256_mul_ps, _mm256_set1_ps, _mm256_setzero_ps, _mm256_storeu_ps};
        let (ni, no) = (l.n_in, l.n_out);
        let xr: [&[f32]; R] = std::array::from_fn(|k| &x[(r + k) * ni..(r + k + 1) * ni]);
        let mut o = 0;
        while o < no {
            let mut acc: [[__m256; 2]; R] = [[_mm256_setzero_ps(); 2]; R];
            for i in 0..ni {
                let row = &l.wh[i * no + o..i * no + o + 16];
                // SAFETY: `row` holds 16 halves.
                let (w0, w1) = unsafe {
                    (_mm256_cvtph_ps(_mm_loadu_si128(row.as_ptr().cast::<__m128i>())), _mm256_cvtph_ps(_mm_loadu_si128(row.as_ptr().add(8).cast::<__m128i>())))
                };
                for k in 0..R {
                    let a = _mm256_set1_ps(xr[k][i]);
                    if F {
                        acc[k][0] = _mm256_fmadd_ps(a, w0, acc[k][0]);
                        acc[k][1] = _mm256_fmadd_ps(a, w1, acc[k][1]);
                    } else {
                        acc[k][0] = _mm256_add_ps(_mm256_mul_ps(a, w0), acc[k][0]);
                        acc[k][1] = _mm256_add_ps(_mm256_mul_ps(a, w1), acc[k][1]);
                    }
                }
            }
            for k in 0..R {
                let out = &mut y[(r + k) * no + o..(r + k) * no + o + 16];
                let b = &l.b[o..o + 16];
                // SAFETY: 16 floats in `out` and `b`.
                unsafe {
                    _mm256_storeu_ps(out.as_mut_ptr(), _mm256_add_ps(acc[k][0], _mm256_loadu_ps(b.as_ptr())));
                    _mm256_storeu_ps(out.as_mut_ptr().add(8), _mm256_add_ps(acc[k][1], _mm256_loadu_ps(b.as_ptr().add(8))));
                }
            }
            o += 16;
        }
    }
}

impl Block {
    /// `x` (`t x d`) in place. `bias(h)` is the additive attention bias of head `h` (`t x t`, or empty), `key_valid` masks
    /// keys (empty: all valid).
    fn forward(&self, x: &mut [f32], t: usize, d: usize, heads: usize, bias: &[f32], key_valid: &[bool], s: &mut Scratch) {
        self.ln1.rows(x, t, d, &mut s.n);
        self.qkv.rows(&s.n, t, &mut s.qkv, &mut s.ab.gb);
        s.y.resize(t * d, 0.0);
        attend(&s.qkv, 3 * d, t, &s.qkv, 3 * d, d, 2 * d, t, d, heads, bias, key_valid, &mut s.y, &mut s.ab);
        self.out.rows(&s.y, t, &mut s.o, &mut s.ab.gb);
        add(x, &s.o);
        self.ln2.rows(x, t, d, &mut s.n);
        self.ff1.rows(&s.n, t, &mut s.f, &mut s.ab.gb);
        for v in &mut s.f {
            *v = v.max(0.0);
        }
        self.ff2.rows(&s.f, t, &mut s.o, &mut s.ab.gb);
        add(x, &s.o);
    }
}

/// The outputs of one record.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Out {
    /// Win logits, actor-relative (softmax gives the win probabilities).
    pub win: Vec<f32>,
    /// Final victory points / 10, actor-relative.
    pub vp: Vec<f32>,
    /// Raw option logits (before the filter mask).
    pub logits: Vec<f32>,
    /// The greedy head (nets that have one, `docs/MCTS_GREEDY_VALUE.md`): `[seats][GAIN_CLASSES]` logits of the victory points each seat
    /// gains until the end of the round (classes 0, 1, 2, 3, 4, 5 or more), actor-relative like `win`. Empty without the head.
    pub gain: Vec<f32>,
    /// The next-round head (nets with `n1`/`n2`): `[seats][GAIN_CLASSES]` logits of the points gained over the round AFTER the current one. Empty without the head.
    pub gain2: Vec<f32>,
    /// The solo line's time head (nets with `t1`/`t2`, `docs/MCTS_SOLO.md`): `TIME_OUT` numbers for the actor's seat: [`TIME_SLOTS`] hazard logits over the
    /// phase-aligned slots, [`TIME_SLOTS`] expected clock offsets of a win in each slot, 10 VP-milestone remaining times. Empty without the head.
    pub time: Vec<f32>,
    /// The first-win head of the two-seat setup (nets with `u1`/`u2`): the same layout as [`Out::time`] for the time until ANY seat wins (`docs/MCTS_SOLO.md`).
    pub time2: Vec<f32>,
    /// The VP-milestone hazard head (nets with `m1`/`m2`): `MILE_OUT` logits, levels 1..=9 times [`TIME_SLOTS`] slots (level 10 is [`Out::time`]'s hazard).
    pub mile: Vec<f32>,
    /// The seat-general head (nets with the marker tensor `rivals_flag`): the time head on the tokens of the relative seats 1..3 (the actor's rivals), `3 * TIME_OUT`
    /// numbers, and the milestone head the same way (`3 * MILE_OUT`). Empty without the marker.
    pub time_r: Vec<f32>,
    pub mile_r: Vec<f32>,
}

/// Slots of the time head: A1, A2, the current status phase, then action and status of the next seven rounds.
pub const TIME_SLOTS: usize = 17;
/// Numbers the time head outputs.
pub const TIME_OUT: usize = 2 * TIME_SLOTS + 10;
/// Levels with their own hazards in the milestone head, and its outputs.
pub const MILE_LEVELS: usize = 9;
pub const MILE_OUT: usize = MILE_LEVELS * TIME_SLOTS;

/// Classes of the greedy head: the gain 0, 1, 2, 3, 4 and 5 or more.
pub const GAIN_CLASSES: usize = 6;

/// The greedy head: per seat `g2(relu(g1([h, seat token])))`, the same weights for every seat.
#[derive(Debug, Clone)]
struct GainHead {
    /// `g1` on the pooled `h` (with the bias) and on the seat token.
    h: Linear,
    seat: Linear,
    out: Linear,
}

impl Out {
    /// The win probabilities.
    #[must_use]
    pub fn win_probs(&self) -> Vec<f32> {
        softmax(&self.win)
    }
}

/// The softmax of `x`.
#[must_use]
pub fn softmax(x: &[f32]) -> Vec<f32> {
    let max = x.iter().copied().fold(f32::MIN, f32::max);
    let e: Vec<f32> = x.iter().map(|v| (v - max).exp()).collect();
    let s: f32 = e.iter().sum();
    e.into_iter().map(|v| v / s).collect()
}

/// The network.
#[derive(Debug, Clone)]
pub struct Net {
    pub cfg: Config,
    pub dims: Dims,
    /// This load's identity (the system-block cache of a [`Scratch`] keeps the entries of one net only; a clone shares it).
    id: usize,
    sys_in: Linear,
    adj_bias: Vec<f32>,
    self_bias: Vec<f32>,
    sys_blocks: Vec<Block>,
    fac_emb: Vec<f32>,
    seat_in: Linear,
    seat_pos: Vec<f32>,
    obj_emb: Vec<f32>,
    obj_in: Linear,
    ask_emb: Vec<f32>,
    glob_in: Linear,
    type_emb: Vec<f32>,
    joint_blocks: Vec<Block>,
    ln_out: Norm,
    /// The attention pooling ([`Pool::Attn`] only).
    pool: Option<AttnPool>,
    v1: Linear,
    v_win: Linear,
    v_vp: Linear,
    /// `p1` split by input block: the pooled `h`, the system token, the objective token, the option features.
    p1_h: Linear,
    p1_sys: Linear,
    p1_obj: Linear,
    p1_opt: Linear,
    /// `p1_kind · kind_emb[k]` per kind bucket (`[kind_buckets][head_hidden]`).
    p1_kind: Vec<f32>,
    p2: Vec<f32>,
    p2_b: f32,
    gain: Option<GainHead>,
    gain2: Option<GainHead>,
    time: Option<TimeHead>,
    time2: Option<TimeHead>,
    mile: Option<TimeHead>,
    /// The marker of a seat-general head.
    rivals: bool,
}

/// The time head: `t2(relu(t1([h, actor seat token])))`.
#[derive(Debug, Clone)]
struct TimeHead {
    h: Linear,
    seat: Linear,
    out: Linear,
}

fn usize_of(v: &serde_json::Value, key: &str) -> Result<usize, String> {
    v.get(key).and_then(serde_json::Value::as_u64).map(|x| x as usize).ok_or_else(|| format!("header: no {key}"))
}

struct Tensors {
    names: Vec<(String, Vec<usize>, usize)>,
    data: Vec<f32>,
}

impl Tensors {
    fn get(&self, name: &str, shape: &[usize]) -> Result<&[f32], String> {
        let (_, sh, off) = self.names.iter().find(|(n, _, _)| n == name).ok_or_else(|| format!("weights: no tensor {name}"))?;
        if sh.as_slice() != shape {
            return Err(format!("weights: {name} has shape {sh:?}, expected {shape:?}"));
        }
        let size: usize = sh.iter().product();
        self.data.get(*off..off + size).ok_or_else(|| format!("weights: {name} runs past the data"))
    }

    fn linear(&self, name: &str, n_out: usize, n_in: usize) -> Result<Linear, String> {
        Ok(Linear::new(self.get(&format!("{name}.weight"), &[n_out, n_in])?, self.get(&format!("{name}.bias"), &[n_out])?, n_out, n_in))
    }

    fn norm(&self, name: &str, d: usize) -> Result<Norm, String> {
        Ok(Norm { g: self.get(&format!("{name}.weight"), &[d])?.to_vec(), b: self.get(&format!("{name}.bias"), &[d])?.to_vec() })
    }

    fn block(&self, name: &str, c: &Config) -> Result<Block, String> {
        Ok(Block {
            ln1: self.norm(&format!("{name}.ln1"), c.d)?,
            qkv: self.linear(&format!("{name}.qkv"), 3 * c.d, c.d)?,
            out: self.linear(&format!("{name}.out"), c.d, c.d)?,
            ln2: self.norm(&format!("{name}.ln2"), c.d)?,
            ff1: self.linear(&format!("{name}.ff1"), c.ff, c.d)?,
            ff2: self.linear(&format!("{name}.ff2"), c.d, c.ff)?,
        })
    }
}

/// Embedding rows of the faction ids (`model.FACTION_ROWS`) and the objective ids (`model.OBJECTIVE_ROWS`).
const FACTION_ROWS: usize = 35;
const OBJECTIVE_ROWS: usize = 106;

impl Net {
    /// Read a `.t4w` file.
    ///
    /// # Errors
    /// I/O, a wrong format, or a tensor missing or of the wrong shape.
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_bytes(&raw)
    }

    /// [`Self::load`] from the bytes of a weights file.
    ///
    /// # Errors
    /// As [`Self::load`].
    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 12 || &raw[..4] != b"T4MW" {
            return Err("not a T4MW weights file".to_owned());
        }
        let fmt = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
        if fmt != FORMAT && fmt != FORMAT_ATTN {
            return Err(format!("weights format {fmt}, this reader knows {FORMAT} and {FORMAT_ATTN}"));
        }
        let n = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
        let text = raw.get(12..12 + n).ok_or("short header")?;
        let header: serde_json::Value = serde_json::from_slice(text).map_err(|e| format!("header: {e}"))?;
        let c = header.get("config").ok_or("header: no config")?;
        let cfg = Config {
            d: usize_of(c, "d")?,
            heads: usize_of(c, "heads")?,
            ff: usize_of(c, "ff")?,
            sys_blocks: usize_of(c, "sys_blocks")?,
            joint_blocks: usize_of(c, "joint_blocks")?,
            fac_dim: usize_of(c, "fac_dim")?,
            obj_dim: usize_of(c, "obj_dim")?,
            kind_dim: usize_of(c, "kind_dim")?,
            head_hidden: usize_of(c, "head_hidden")?,
            pool: match c.get("pool").and_then(serde_json::Value::as_str).unwrap_or("mean") {
                "mean" => Pool::Mean,
                "attn" => Pool::Attn,
                other => return Err(format!("header: unknown pool {other:?}")),
            },
            pool_queries: 0,
        };
        let mut cfg = cfg;
        if (cfg.pool == Pool::Attn) != (fmt == FORMAT_ATTN) {
            return Err(format!("weights format {fmt} with pool {:?}", cfg.pool));
        }
        if cfg.pool == Pool::Attn {
            cfg.pool_queries = usize_of(c, "pool_queries")?;
        }
        let dm = header.get("dims").ok_or("header: no dims")?;
        let dims = Dims {
            feature_version: usize_of(dm, "feature_version")? as u32,
            max_sys: usize_of(dm, "max_sys")?,
            seats: usize_of(dm, "seats")?,
            max_obj: usize_of(dm, "max_obj")?,
            ptrs: usize_of(dm, "ptrs")?,
            kind_buckets: usize_of(dm, "kind_buckets")?,
            fs: usize_of(dm, "fs")?,
            fp: usize_of(dm, "fp")?,
            fo: usize_of(dm, "fo")?,
            fg: usize_of(dm, "fg")?,
            fa: usize_of(dm, "fa")?,
            kinds: dm.get("kinds").and_then(serde_json::Value::as_u64).map_or(13, |k| k as usize),
        };
        if cfg.heads == 0 || cfg.d % cfg.heads != 0 {
            return Err(format!("d {} is not a multiple of heads {}", cfg.d, cfg.heads));
        }
        let mut names = Vec::new();
        for t in header.get("tensors").and_then(serde_json::Value::as_array).ok_or("header: no tensors")? {
            let name = t.get("name").and_then(serde_json::Value::as_str).ok_or("tensor without name")?.to_owned();
            let shape: Vec<usize> = t.get("shape").and_then(serde_json::Value::as_array).ok_or("tensor without shape")?.iter().filter_map(serde_json::Value::as_u64).map(|x| x as usize).collect();
            names.push((name, shape, usize_of(t, "offset")?));
        }
        #[allow(unused_mut)]
        let mut data: Vec<f32> = raw[12 + n..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        #[cfg(feature = "f16-experiment")]
        {
            f16x::set_from_env();
            for v in &mut data {
                *v = f16x::round_weight(*v);
            }
        }
        let t = Tensors { names, data };
        let (d, hh) = (cfg.d, cfg.head_hidden);
        let p1 = t.linear("p1", hh, 4 * d + cfg.kind_dim + dims.fa)?;
        let kind_emb = t.get("kind_emb.weight", &[dims.kind_buckets, cfg.kind_dim])?;
        let p1_k = p1.columns(4 * d, 4 * d + cfg.kind_dim);
        let mut p1_kind = vec![0.0; dims.kind_buckets * hh];
        for k in 0..dims.kind_buckets {
            p1_k.add_row(&kind_emb[k * cfg.kind_dim..(k + 1) * cfg.kind_dim], &mut p1_kind[k * hh..(k + 1) * hh]);
        }
        let mut p1_h = p1.columns(0, 2 * d);
        p1_h.b.clone_from(&p1.b);
        let pool = match cfg.pool {
            Pool::Mean => None,
            Pool::Attn => {
                let nq = cfg.pool_queries;
                let mut q = t.get("pool_q", &[nq, d])?.to_vec();
                q.resize((nq + 1) * d, 0.0);
                Some(AttnPool { q, cond: t.linear("pool_cond", d, 2 * d)?, kv: t.linear("pool_kv", 2 * d, d)?, out: t.linear("pool_out", d, (nq + 1) * d)? })
            }
        };
        let gain = if t.names.iter().any(|(n, _, _)| n == "g1.weight") {
            let g1 = t.linear("g1", hh, 3 * d)?;
            let mut h = g1.columns(0, 2 * d);
            h.b.clone_from(&g1.b);
            Some(GainHead { h, seat: g1.columns(2 * d, 3 * d), out: t.linear("g2", GAIN_CLASSES, hh)? })
        } else {
            None
        };
        let gain2 = if t.names.iter().any(|(n, _, _)| n == "n1.weight") {
            let n1 = t.linear("n1", hh, 3 * d)?;
            let mut h = n1.columns(0, 2 * d);
            h.b.clone_from(&n1.b);
            Some(GainHead { h, seat: n1.columns(2 * d, 3 * d), out: t.linear("n2", GAIN_CLASSES, hh)? })
        } else {
            None
        };
        let time = if t.names.iter().any(|(n, _, _)| n == "t1.weight") {
            let t1 = t.linear("t1", hh, 3 * d)?;
            let mut h = t1.columns(0, 2 * d);
            h.b.clone_from(&t1.b);
            Some(TimeHead { h, seat: t1.columns(2 * d, 3 * d), out: t.linear("t2", TIME_OUT, hh)? })
        } else {
            None
        };
        let time2 = if t.names.iter().any(|(n, _, _)| n == "u1.weight") {
            let u1 = t.linear("u1", hh, 3 * d)?;
            let mut h = u1.columns(0, 2 * d);
            h.b.clone_from(&u1.b);
            Some(TimeHead { h, seat: u1.columns(2 * d, 3 * d), out: t.linear("u2", TIME_OUT, hh)? })
        } else {
            None
        };
        let mile = if t.names.iter().any(|(n, _, _)| n == "m1.weight") {
            let m1 = t.linear("m1", hh, 3 * d)?;
            let mut h = m1.columns(0, 2 * d);
            h.b.clone_from(&m1.b);
            Some(TimeHead { h, seat: m1.columns(2 * d, 3 * d), out: t.linear("m2", MILE_OUT, hh)? })
        } else {
            None
        };
        Ok(Self {
            id: NET_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            rivals: t.names.iter().any(|(n, _, _)| n == "rivals_flag"),
            gain,
            gain2,
            time,
            time2,
            mile,
            sys_in: t.linear("sys_in", d, dims.fs)?,
            adj_bias: t.get("adj_bias", &[cfg.heads])?.to_vec(),
            self_bias: t.get("self_bias", &[cfg.heads])?.to_vec(),
            sys_blocks: (0..cfg.sys_blocks).map(|i| t.block(&format!("sys_blocks.{i}"), &cfg)).collect::<Result<_, _>>()?,
            fac_emb: t.get("fac_emb.weight", &[FACTION_ROWS, cfg.fac_dim])?.to_vec(),
            seat_in: t.linear("seat_in", d, dims.fp + cfg.fac_dim)?,
            seat_pos: t.get("seat_pos", &[dims.seats, d])?.to_vec(),
            obj_emb: t.get("obj_emb.weight", &[OBJECTIVE_ROWS, cfg.obj_dim])?.to_vec(),
            obj_in: t.linear("obj_in", d, dims.fo + cfg.obj_dim)?,
            ask_emb: t.get("ask_emb.weight", &[dims.kind_buckets, cfg.kind_dim])?.to_vec(),
            glob_in: t.linear("glob_in", d, dims.fg + cfg.kind_dim)?,
            type_emb: t.get("type_emb", &[4, d])?.to_vec(),
            joint_blocks: (0..cfg.joint_blocks).map(|i| t.block(&format!("joint_blocks.{i}"), &cfg)).collect::<Result<_, _>>()?,
            ln_out: t.norm("ln_out", d)?,
            pool,
            v1: t.linear("v1", hh, 2 * d)?,
            v_win: t.linear("v_win", dims.seats, hh)?,
            v_vp: t.linear("v_vp", dims.seats, hh)?,
            p1_h,
            p1_sys: p1.columns(2 * d, 3 * d),
            p1_obj: p1.columns(3 * d, 4 * d),
            p1_opt: p1.columns(4 * d + cfg.kind_dim, 4 * d + cfg.kind_dim + dims.fa),
            p1_kind,
            p2: t.get("p2.weight", &[1, hh])?.to_vec(),
            p2_b: t.get("p2.bias", &[1])?[0],
            cfg,
            dims,
        })
    }

    /// Whether the net reads records of these feature widths (the features crate's constants).
    #[must_use]
    pub fn fits(&self, fs: usize, fp: usize, fo: usize, fg: usize, fa: usize, max_sys: usize, max_obj: usize, seats: usize) -> bool {
        let d = &self.dims;
        (d.fs, d.fp, d.fo, d.fg, d.fa, d.max_sys, d.max_obj, d.seats) == (fs, fp, fo, fg, fa, max_sys, max_obj, seats)
    }

    /// The forward pass of one record.
    #[must_use]
    pub fn forward(&self, e: &Encoded, s: &mut Scratch) -> Out {
        self.run(e, s, true)
    }

    /// The value heads only (`logits` empty): for a leaf whose policy is not needed. It saves only the policy head (a few per
    /// cent): the value reads the readout of every token after the last block, so the whole trunk still runs.
    #[must_use]
    pub fn forward_value(&self, e: &Encoded, s: &mut Scratch) -> Out {
        self.run(e, s, false)
    }

    fn run(&self, e: &Encoded, s: &mut Scratch, policy: bool) -> Out {
        let (c, dm) = (&self.cfg, &self.dims);
        let d = c.d;
        // 1. System tokens (filled slots only).
        s.sys_slot.clear();
        s.sys_of_slot.clear();
        s.sys_of_slot.resize(dm.max_sys, -1);
        for (slot, id) in e.sys_id.iter().enumerate().take(dm.max_sys) {
            if *id >= 0 {
                s.sys_of_slot[slot] = s.sys_slot.len() as i32;
                s.sys_slot.push(slot);
            }
        }
        let ns = s.sys_slot.len();
        let mut x = std::mem::take(&mut s.x);
        x.clear();
        x.resize(ns * d, 0.0);
        // The system block depends only on the filled system rows and their adjacency: a repeat is read from the cache (exact).
        let ab = dm.max_sys.div_ceil(8);
        if !s.sys_cache.lookup(self.id, e, &s.sys_slot, dm.fs, ab, &mut x) {
            for (i, slot) in s.sys_slot.iter().enumerate() {
                self.sys_in.row(&e.sys[slot * dm.fs..(slot + 1) * dm.fs], &mut x[i * d..(i + 1) * d]);
            }
            // The adjacency and self biases per head.
            let mut bias = std::mem::take(&mut s.bias);
            bias.clear();
            bias.resize(c.heads * ns * ns, 0.0);
            // Head 0's slice first holds the 0/1 adjacency; every head is then `adj_bias[h] * adj + self_bias[h] * eye`.
            let (adj, rest) = bias.split_at_mut(ns * ns);
            for (i, si) in s.sys_slot.iter().enumerate() {
                let row = &e.adj[si * ab..(si + 1) * ab];
                for (j, sj) in s.sys_slot.iter().enumerate() {
                    adj[i * ns + j] = f32::from((row[sj / 8] >> (sj % 8)) & 1);
                }
            }
            for (h, dst) in rest.chunks_exact_mut((ns * ns).max(1)).enumerate() {
                let (ab_h, sb_h) = (self.adj_bias[h + 1], self.self_bias[h + 1]);
                for k in 0..ns * ns {
                    dst[k] = adj[k] * ab_h;
                }
                for i in 0..ns {
                    dst[i * ns + i] += sb_h;
                }
            }
            // Head 0 last: it scales its own 0/1 values in place.
            for v in adj.iter_mut() {
                *v *= self.adj_bias[0];
            }
            for i in 0..ns {
                adj[i * ns + i] += self.self_bias[0];
            }
            for blk in &self.sys_blocks {
                blk.forward(&mut x, ns, d, c.heads, &bias, &[], s);
            }
            s.bias = bias;
            s.sys_cache.insert(&x);
        }
        // 2. The joint tokens: systems, seats, objectives (filled), global.
        let mut tokens = std::mem::take(&mut s.tokens);
        tokens.clear();
        let te = &self.type_emb;
        for i in 0..ns {
            for k in 0..d {
                tokens.push(x[i * d + k] + te[k]);
            }
        }
        s.x = x;
        let mut valid = std::mem::take(&mut s.valid);
        valid.clear();
        valid.resize(ns, true);
        let mut cat = std::mem::take(&mut s.cat);
        let mut row = std::mem::take(&mut s.row);
        row.resize(d, 0.0);
        for r in 0..dm.seats {
            let fac = e.seat_fac.get(r).copied().unwrap_or(-1);
            let fr = usize::try_from(i32::from(fac) + 1).unwrap_or(0).min(FACTION_ROWS - 1);
            cat.clear();
            cat.extend_from_slice(&e.seat[r * dm.fp..(r + 1) * dm.fp]);
            cat.extend_from_slice(&self.fac_emb[fr * c.fac_dim..(fr + 1) * c.fac_dim]);
            self.seat_in.row(&cat, &mut row);
            for k in 0..d {
                tokens.push(row[k] + self.seat_pos[r * d + k] + te[d + k]);
            }
            valid.push(fac >= 0);
        }
        s.obj_of_slot.clear();
        s.obj_of_slot.resize(dm.max_obj, -1);
        let mut no = 0;
        for slot in 0..dm.max_obj {
            let id = e.obj_id.get(slot).copied().unwrap_or(-1);
            if id < 0 {
                continue;
            }
            let orow = usize::try_from(i32::from(id) + 1).unwrap_or(0).min(OBJECTIVE_ROWS - 1);
            cat.clear();
            cat.extend_from_slice(&e.obj[slot * dm.fo..(slot + 1) * dm.fo]);
            cat.extend_from_slice(&self.obj_emb[orow * c.obj_dim..(orow + 1) * c.obj_dim]);
            self.obj_in.row(&cat, &mut row);
            for k in 0..d {
                tokens.push(row[k] + te[2 * d + k]);
            }
            valid.push(true);
            s.obj_of_slot[slot] = no;
            no += 1;
        }
        let ak = usize::try_from(e.ask_kind).unwrap_or(0).min(dm.kind_buckets - 1);
        cat.clear();
        cat.extend_from_slice(&e.glob);
        cat.extend_from_slice(&self.ask_emb[ak * c.kind_dim..(ak + 1) * c.kind_dim]);
        self.glob_in.row(&cat, &mut row);
        for k in 0..d {
            tokens.push(row[k] + te[3 * d + k]);
        }
        valid.push(true);
        s.cat = cat;
        let t = valid.len();
        let all_valid = valid.iter().all(|v| *v);
        for blk in &self.joint_blocks {
            blk.forward(&mut tokens, t, d, c.heads, &[], if all_valid { &[] } else { &valid }, s);
        }
        // ln_out in place (row by row through `row`).
        for i in 0..t {
            self.ln_out.row(&tokens[i * d..(i + 1) * d], &mut row);
            tokens[i * d..(i + 1) * d].copy_from_slice(&row);
        }
        // 3. Pooled h = [readout of the valid tokens, the actor's seat token].
        let mut h = vec![0.0f32; 2 * d];
        if let Some(pool) = &self.pool {
            pool.forward(&tokens, t, d, c.heads, ns, if all_valid { &[] } else { &valid }, &mut h[..d], s);
        } else {
            let nv = valid.iter().filter(|v| **v).count().max(1) as f32;
            for i in 0..t {
                if valid[i] {
                    axpy(&mut h[..d], 1.0, &tokens[i * d..(i + 1) * d]);
                }
            }
            for v in &mut h[..d] {
                *v /= nv;
            }
        }
        h[d..].copy_from_slice(&tokens[ns * d..(ns + 1) * d]);
        let hh = c.head_hidden;
        let mut hv = vec![0.0; hh];
        self.v1.row(&h, &mut hv);
        for v in &mut hv {
            *v = v.max(0.0);
        }
        let mut win = vec![0.0; dm.seats];
        self.v_win.row(&hv, &mut win);
        let mut vp = vec![0.0; dm.seats];
        self.v_vp.row(&hv, &mut vp);
        let head = |g: &GainHead| -> Vec<f32> {
            let mut out = Vec::with_capacity(dm.seats * GAIN_CLASSES);
            let mut base = vec![0.0; hh];
            g.h.row(&h, &mut base);
            let mut hid = vec![0.0; hh];
            let mut l = vec![0.0; GAIN_CLASSES];
            for r in 0..dm.seats {
                hid.copy_from_slice(&base);
                let at = ns + r;
                g.seat.add_row(&tokens[at * d..(at + 1) * d], &mut hid);
                for v in &mut hid {
                    *v = v.max(0.0);
                }
                g.out.row(&hid, &mut l);
                out.extend_from_slice(&l);
            }
            out
        };
        let gain = self.gain.as_ref().map(head).unwrap_or_default();
        let gain2 = self.gain2.as_ref().map(head).unwrap_or_default();
        let time_head = |head: &Option<TimeHead>| head.as_ref().map_or_else(Vec::new, |th| {
            let mut hid = vec![0.0; hh];
            th.h.row(&h, &mut hid);
            th.seat.add_row(&tokens[ns * d..(ns + 1) * d], &mut hid);
            for v in &mut hid {
                *v = v.max(0.0);
            }
            let mut o = vec![0.0; th.out.n_out];
            th.out.row(&hid, &mut o);
            o
        });
        let time = time_head(&self.time);
        let time2 = time_head(&self.time2);
        let mile = time_head(&self.mile);
        // The rivals' readings: the same heads on the tokens of the relative seats 1..seats-1.
        let (mut time_r, mut mile_r) = (Vec::new(), Vec::new());
        if self.rivals {
            let seat_head = |head: &Option<TimeHead>, r: usize, outv: &mut Vec<f32>| {
                if let Some(th) = head {
                    let mut hid = vec![0.0; hh];
                    th.h.row(&h, &mut hid);
                    let at = ns + r;
                    th.seat.add_row(&tokens[at * d..(at + 1) * d], &mut hid);
                    for v in &mut hid {
                        *v = v.max(0.0);
                    }
                    let mut o = vec![0.0; th.out.n_out];
                    th.out.row(&hid, &mut o);
                    outv.extend_from_slice(&o);
                }
            };
            for r in 1..dm.seats {
                seat_head(&self.time, r, &mut time_r);
                seat_head(&self.mile, r, &mut mile_r);
            }
        }
        // 4. The policy head.
        let k = if policy { e.mask.len() } else { 0 };
        let mut base = vec![0.0; hh];
        self.p1_h.row(&h, &mut base);
        s.proj_sys.clear();
        s.proj_sys.resize(ns, None);
        s.proj_obj.clear();
        s.proj_obj.resize(no as usize, None);
        s.proj.clear();
        let obj0 = ns + dm.seats;
        let mut logits = Vec::with_capacity(k);
        let mut hid = std::mem::take(&mut s.hid);
        hid.resize(hh, 0.0);
        for j in 0..k {
            hid.copy_from_slice(&base);
            let p0 = e.opt_ptr.get(j * dm.ptrs).copied().unwrap_or(-1);
            let p1 = e.opt_ptr.get(j * dm.ptrs + 1).copied().unwrap_or(-1);
            if let Some(ci) = usize::try_from(p0).ok().and_then(|p| s.sys_of_slot.get(p).copied()).and_then(|c| usize::try_from(c).ok()) {
                let at = match s.proj_sys[ci] {
                    Some(at) => at,
                    None => {
                        let at = s.proj.len();
                        s.proj.resize(at + hh, 0.0);
                        self.p1_sys.add_row(&tokens[ci * d..(ci + 1) * d], &mut s.proj[at..at + hh]);
                        s.proj_sys[ci] = Some(at);
                        at
                    }
                };
                axpy(&mut hid, 1.0, &s.proj[at..at + hh]);
            }
            if let Some(ci) = usize::try_from(p1).ok().and_then(|p| s.obj_of_slot.get(p).copied()).and_then(|c| usize::try_from(c).ok()) {
                let at = match s.proj_obj[ci] {
                    Some(at) => at,
                    None => {
                        let at = s.proj.len();
                        s.proj.resize(at + hh, 0.0);
                        let tok = obj0 + ci;
                        self.p1_obj.add_row(&tokens[tok * d..(tok + 1) * d], &mut s.proj[at..at + hh]);
                        s.proj_obj[ci] = Some(at);
                        at
                    }
                };
                axpy(&mut hid, 1.0, &s.proj[at..at + hh]);
            }
            let kb = usize::try_from(e.opt_kind.get(j).copied().unwrap_or(0)).unwrap_or(0).min(dm.kind_buckets - 1);
            axpy(&mut hid, 1.0, &self.p1_kind[kb * hh..(kb + 1) * hh]);
            self.p1_opt.add_row(&e.opt[j * dm.fa..(j + 1) * dm.fa], &mut hid);
            let mut l = self.p2_b;
            for (i, a) in hid.iter().enumerate() {
                l += a.max(0.0) * self.p2[i];
            }
            logits.push(l);
        }
        s.hid = hid;
        s.tokens = tokens;
        s.valid = valid;
        s.row = row;
        Out { win, vp, logits, gain, gain2, time, time2, mile, time_r, mile_r }
    }

    /// The index of the best kept option (`mask`), the net's greedy answer; `None` for a record without a kept option.
    #[must_use]
    pub fn greedy(&self, e: &Encoded, s: &mut Scratch) -> Option<usize> {
        let out = self.forward(e, s);
        out.logits.iter().enumerate().filter(|(i, _)| e.mask.get(*i).copied().unwrap_or(false)).max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i)
    }
}

/// Records of a plain (not gzip) shard directory as [`Encoded`] values: the parity fixtures' `inputs/` and the benchmark.
pub mod plain_shard {
    use std::path::Path;

    use ti4_mcts_features::encode::Encoded;
    use ti4_mcts_features::npy;

    fn arr(dir: &Path, name: &str) -> Result<npy::Array, String> {
        let plain = dir.join(format!("{name}.npy"));
        // The recorded shards of the generators are gzip (`.npy.gz`); the parity fixtures are plain.
        npy::read_any(&if plain.exists() { plain } else { dir.join(format!("{name}.npy.gz")) }).map_err(|e| e.to_string())
    }

    fn i16s(v: &[i64]) -> Vec<i16> {
        v.iter().map(|x| *x as i16).collect()
    }

    /// Every record of the shard at `dir`.
    ///
    /// # Errors
    /// A missing or unreadable array.
    pub fn read(dir: &Path) -> Result<Vec<Encoded>, String> {
        let sys = arr(dir, "sys")?;
        let n = sys.shape[0];
        let (s_sys, s_id, s_adj) = (sys.f.len() / n.max(1), arr(dir, "sys_id")?, arr(dir, "adj")?);
        let (seat, seat_fac, obj, obj_id, glob, ask) = (arr(dir, "seat")?, arr(dir, "seat_fac")?, arr(dir, "obj")?, arr(dir, "obj_id")?, arr(dir, "glob")?, arr(dir, "ask_kind")?);
        let (opt, opt_kind, opt_ptr, opt_mask, off) = (arr(dir, "opt")?, arr(dir, "opt_kind")?, arr(dir, "opt_ptr")?, arr(dir, "opt_mask")?, arr(dir, "opt_off")?);
        let per = |a: &npy::Array| a.f.len().max(a.i.len()) / n.max(1);
        let fa = opt.shape.get(1).copied().unwrap_or(0);
        let ptrs = opt_ptr.shape.get(1).copied().unwrap_or(0);
        let mut out = Vec::with_capacity(n);
        for r in 0..n {
            let (lo, hi) = (off.i[r] as usize, off.i[r + 1] as usize);
            let sl = |a: &npy::Array| -> std::ops::Range<usize> { r * per(a)..(r + 1) * per(a) };
            out.push(Encoded {
                sys: sys.f[r * s_sys..(r + 1) * s_sys].to_vec(),
                sys_id: i16s(&s_id.i[sl(&s_id)]),
                adj: s_adj.i[sl(&s_adj)].iter().map(|b| *b as u8).collect(),
                seat: seat.f[sl(&seat)].to_vec(),
                seat_fac: i16s(&seat_fac.i[sl(&seat_fac)]),
                obj: obj.f[sl(&obj)].to_vec(),
                obj_id: i16s(&obj_id.i[sl(&obj_id)]),
                glob: glob.f[sl(&glob)].to_vec(),
                ask_kind: ask.i[r] as i16,
                opt: opt.f[lo * fa..hi * fa].to_vec(),
                opt_kind: i16s(&opt_kind.i[lo..hi]),
                opt_ptr: i16s(&opt_ptr.i[lo * ptrs..hi * ptrs]),
                mask: opt_mask.i[lo..hi].iter().map(|m| *m != 0).collect(),
                opt_pair: Vec::new(),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic pseudo-random float in [-1, 1) (a few exact zeros, as the sparse inputs have).
    fn vals(n: usize, seed: u64) -> Vec<f32> {
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                if s % 11 == 0 { 0.0 } else { (s >> 40) as f32 / (1u64 << 23) as f32 - 1.0 }
            })
            .collect()
    }

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    /// The run-time AVX2 copies give the bits of the build's own copies, fused and not (every shape class of `gemm`: packed and
    /// direct, full and partial column blocks, every tail row count).
    #[test]
    #[allow(unsafe_code)]
    fn the_avx2_kernels_are_bit_identical_to_the_static_ones() {
        if !avx2_fma_detected() {
            return;
        }
        for (rows, ni, no) in [(1, 5, 4), (6, 48, 48), (7, 48, 144), (13, 96, 48), (37, 48, 37), (40, 189, 48), (5, 37, 16), (12, 16, 96)] {
            let x = vals(rows * ni, rows as u64 * 7 + ni as u64);
            let w = vals(ni * no, no as u64 * 3 + 1);
            let b = vals(no, 99);
            for fused in [false, true] {
                let (mut ys, mut ya) = (vec![0.0; rows * no], vec![0.0; rows * no]);
                let (mut bs, mut ba) = (GemmBuf::default(), GemmBuf::default());
                let (xm, wm) = (Mat { a: &x, stride: ni }, Mat { a: &w, stride: no });
                // SAFETY: AVX2 and FMA detected above.
                unsafe {
                    if fused {
                        gemm_static::<true>(xm, rows, ni, wm, no, &mut ys, no, Some(&b), &mut bs);
                        gemm_avx2::<true>(xm, rows, ni, wm, no, &mut ya, no, Some(&b), &mut ba);
                    } else {
                        gemm_static::<false>(xm, rows, ni, wm, no, &mut ys, no, Some(&b), &mut bs);
                        gemm_avx2::<false>(xm, rows, ni, wm, no, &mut ya, no, Some(&b), &mut ba);
                    }
                }
                assert_eq!(bits(&ys), bits(&ya), "gemm {rows}x{ni}x{no} fused {fused}");
            }
            let (mut ys, mut ya) = (vec![0.5; no], vec![0.5; no]);
            add_row_static(&w, no, &x[..ni], &mut ys);
            // SAFETY: as above.
            unsafe { add_row_avx2(&w, no, &x[..ni], &mut ya) };
            assert_eq!(bits(&ys), bits(&ya), "add_row {ni}x{no}");
            let (mut es, mut ea) = (x.clone(), x.clone());
            let max = es.iter().copied().fold(f32::MIN, f32::max);
            let (ss, sa) = (exp_shifted_static(&mut es, max), unsafe { exp_shifted_avx2(&mut ea, max) });
            assert_eq!((bits(&es), ss.to_bits()), (bits(&ea), sa.to_bits()), "exp_shifted {}", x.len());
            let d = ni;
            let (g, nb) = (vals(d, 5), vals(d, 6));
            let (mut ns, mut na) = (vec![0.0; rows * d], vec![0.0; rows * d]);
            norm_rows_static(&g, &nb, &x, rows, d, &mut ns);
            // SAFETY: as above.
            unsafe { norm_rows_avx2(&g, &nb, &x, rows, d, &mut na) };
            assert_eq!(bits(&ns), bits(&na), "norm {rows}x{d}");
        }
    }

    fn check_slice(xs: &mut [f32]) {
        let want: Vec<u32> = xs.iter().map(|v| ti4_mcts_features::npy::f16_round(*v).to_bits()).collect();
        f16_round_slice(xs);
        assert_eq!(bits(xs), want);
    }

    /// [`f16_round_slice`] is [`ti4_mcts_features::npy::f16_round`] of each element: every exponent with the mantissas around each
    /// rounding boundary and a stride through the rest, NaNs among them (the fast test).
    #[test]
    fn f16_round_slice_is_f16_round() {
        let mut xs = Vec::new();
        for sign in [0u32, 0x8000_0000] {
            for exp in 0u32..=255 {
                for m in (0u32..0x80_0000).step_by(997).chain([0, 1, 0xfff, 0x1000, 0x1001, 0x1fff, 0x2000, 0x3000, 0x7f_e000, 0x7f_efff, 0x7f_f000, 0x7f_f001, 0x7f_ffff]) {
                    xs.push(f32::from_bits(sign | (exp << 23) | m));
                }
            }
        }
        check_slice(&mut xs);
    }

    /// All 2^32 inputs (a few seconds in a release build): `cargo test --release -p ti4-mcts-net f16_round_slice_is_f16_round_everywhere -- --ignored`.
    #[test]
    #[ignore = "exhaustive: run in release"]
    fn f16_round_slice_is_f16_round_everywhere() {
        let mut xs = vec![0.0f32; 1 << 16];
        for hi in 0..=u32::from(u16::MAX) {
            for (lo, v) in xs.iter_mut().enumerate() {
                *v = f32::from_bits(hi << 16 | lo as u32);
            }
            check_slice(&mut xs);
        }
    }
}
