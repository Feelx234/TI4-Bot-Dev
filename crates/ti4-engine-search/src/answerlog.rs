//! The answer log (docs/MCTS_REPLAYLOG.md): every answer of a driven game in order, compact enough to keep for every training game.
//!
//! A game of the table setup is a pure function of its spec (seed, card set, rules version) and the answers given to its questions: the
//! dice and shuffles are drawn from the position's own keyed streams, which a search never touches. So the list of answers is a complete
//! record: [`replay`] drives a fresh start with it, with no agent, no net and no search, to any decision.
//!
//! One answer is a number: the index of the legal answer ([`crate::Position::legal`]). The few answers that are no option of the question
//! (a payment set of a multi-pick, a free-form deal) are kept as text in [`AnswerLog::ext`] and found again by their `Debug` form.
//! [`AnswerLog::pack`] writes the numbers as LEB128 bytes in base64 (one byte per answer below 128).

use std::cell::RefCell;
use std::hash::{Hash, Hasher};

use ti4_engine_core::choice::{Ask, Choice, Opt, Pick};

use crate::Position;
use crate::agent::Answer;
use crate::position::Node;

/// The answers of one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnswerLog {
    /// Per answer: the legal answer index (0 where `ext` has the answer).
    pub ix: Vec<u32>,
    /// `(position in ix, text)`: `dbg:<Debug of the pick>` or `id:<wire id>` (a free-form deal).
    pub ext: Vec<(u32, String)>,
    /// Digest of the final position ([`fingerprint`]); empty until the game ends.
    pub end: String,
}

thread_local! {
    static LOG: RefCell<Option<AnswerLog>> = const { RefCell::new(None) };
}

/// Start collecting the answers of the games this thread drives (`driver::play`).
pub fn begin() {
    LOG.with(|l| *l.borrow_mut() = Some(AnswerLog::default()));
}

/// Whether this thread collects.
#[must_use]
pub fn active() -> bool {
    LOG.with(|l| l.borrow().is_some())
}

/// Take what was collected (and stop collecting).
#[must_use]
pub fn take() -> Option<AnswerLog> {
    LOG.with(|l| l.borrow_mut().take())
}

thread_local! {
    static LAST: std::cell::Cell<Option<Pick>> = const { std::cell::Cell::new(None) };
}

/// The position applies `pick` (called by `Position::decided`; the pick an answer resolved to, whatever its form).
pub(crate) fn pick_given(pick: Pick) {
    if active() {
        LAST.with(|l| l.set(Some(pick)));
    }
}

/// Note the answer just applied to a question `choice`.
pub(crate) fn note(choice: &Choice, answer: &Answer) {
    let pick = LAST.with(std::cell::Cell::take);
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        let Some(log) = l.as_mut() else { return };
        let n = u32::try_from(log.ix.len()).unwrap_or(u32::MAX);
        // A free-form deal writes its terms into the window before the pick names them: only the wire text replays it.
        if let (Answer::Id(id), Ask::Trade(_)) = (answer, &choice.ask) {
            log.ix.push(0);
            log.ext.push((n, format!("id:{id}")));
            return;
        }
        if let Answer::Index(i) = answer {
            log.ix.push(u32::try_from(*i).unwrap_or(u32::MAX));
            return;
        }
        if let Some(p) = pick
            && let Some(i) = (0..choice.opts.len()).find(|i| choice.pick(*i) == Some(p))
        {
            log.ix.push(i as u32);
            return;
        }
        log.ix.push(0);
        log.ext.push((
            n,
            match pick {
                Some(Pick::Opt(Opt::Number(v))) => format!("n:{v}"),
                Some(Pick::Number(v)) => format!("N:{v}"),
                Some(p) => format!("dbg:{p:?}"),
                None => format!("dbg:{answer:?}"),
            },
        ));
    });
}

/// The game ended at `pos`: its digest.
pub(crate) fn finish(pos: &Position) {
    LOG.with(|l| {
        if let Some(log) = l.borrow_mut().as_mut() {
            log.end = fingerprint(pos);
        }
    });
}

/// A digest of a position that does not read the code numbers (rendering mints them: a replay renders nothing): the string game state
/// the product fingerprints, the streams' positions and the points.
#[must_use]
pub fn fingerprint(pos: &Position) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    pos.materialized_json().unwrap_or_default().hash(&mut h);
    let a = h.finish();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", pos.stream_positions()).hash(&mut h);
    pos.vp().hash(&mut h);
    pos.round().hash(&mut h);
    format!("{a:016x}{:016x}", h.finish())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

impl AnswerLog {
    /// The answers as LEB128 varints, base64.
    #[must_use]
    pub fn pack(&self) -> String {
        let mut bytes = Vec::with_capacity(self.ix.len());
        for &v in &self.ix {
            let mut v = v;
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                if v == 0 {
                    bytes.push(b);
                    break;
                }
                bytes.push(b | 0x80);
            }
        }
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for c in bytes.chunks(3) {
            let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
            for k in 0..=c.len() {
                out.push(B64[((n >> (18 - 6 * k)) & 63) as usize] as char);
            }
        }
        out
    }

    /// The numbers [`Self::pack`] wrote.
    ///
    /// # Errors
    /// A character outside the alphabet or a cut varint.
    pub fn unpack(text: &str) -> Result<Vec<u32>, String> {
        let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
        let (mut acc, mut bits) = (0u32, 0u32);
        for ch in text.bytes() {
            let v = B64.iter().position(|b| *b == ch).ok_or_else(|| format!("answer log: bad character {}", ch as char))? as u32;
            acc = (acc << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                bytes.push(((acc >> bits) & 0xff) as u8);
            }
        }
        let (mut out, mut cur, mut shift) = (Vec::new(), 0u32, 0u32);
        for b in bytes {
            cur |= u32::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                out.push(cur);
                cur = 0;
                shift = 0;
            } else {
                shift += 7;
                if shift > 28 {
                    return Err("answer log: varint too long".to_owned());
                }
            }
        }
        if shift != 0 {
            return Err("answer log: cut varint".to_owned());
        }
        Ok(out)
    }
}

/// Drive `pos` (a fresh start of the logged game) with the answers `ix` / `ext`, calling `at(pos, n)` before answer `n` (the position
/// at decision `n`: `pos.decisions() == n`) for every `n < upto`, then once more at `upto` (or the end). Stops at the end of the game.
///
/// # Errors
/// The game waits for something else than a decision, an answer is not legal, or a free-form text is not found.
pub fn replay(pos: &mut Position, ix: &[u32], ext: &[(u32, String)], upto: usize, mut at: impl FnMut(&Position, usize)) -> Result<usize, String> {
    let mut x = ext.iter().peekable();
    let mut n = 0usize;
    loop {
        if n >= upto {
            at(pos, n);
            return Ok(n);
        }
        match pos.node() {
            Node::Decide(_) => {}
            Node::End => {
                at(pos, n);
                return Ok(n);
            }
            other => return Err(format!("answer {n}: the game waits for {other:?}")),
        }
        at(pos, n);
        let Some(&i) = ix.get(n) else { return Ok(n) };
        let res = if x.peek().is_some_and(|(p, _)| *p as usize == n) {
            let (_, text) = x.next().expect("peeked");
            if let Some(id) = text.strip_prefix("id:") {
                pos.answer_id(id)
            } else if let Some(v) = text.strip_prefix("n:").and_then(|v| v.parse::<i32>().ok()) {
                pos.answer(Pick::Opt(Opt::Number(v)))
            } else if let Some(v) = text.strip_prefix("N:").and_then(|v| v.parse::<i32>().ok()) {
                pos.answer(Pick::Number(v))
            } else {
                let want = text.strip_prefix("dbg:").unwrap_or(text);
                let found = pos.answers(1 << 20).into_iter().find(|p| format!("{p:?}") == want);
                match found {
                    Some(p) => pos.answer(p),
                    None => return Err(format!("answer {n}: no legal answer prints as {want}")),
                }
            }
        } else {
            pos.answer_index(i as usize)
        };
        res.map_err(|e| format!("answer {n}: {e:?}"))?;
        n += 1;
    }
}
