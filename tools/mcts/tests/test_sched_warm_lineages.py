"""Dry run of the warm-start init chooser (two alternating lineages) against a synthetic runs.jsonl + league status. No training, no net files needed."""
import datetime as dt, json, sys, tempfile
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "schedtrain"))
import sched as S

_TMP = tempfile.mkdtemp(); S.ROOT = Path(_TMP) / "sched"; S.ROOT.mkdir()      # slog/runs go to a temp dir, never the live one
S.D = _TMP + "/diversity"
for _n in ("warm-start-X", "scratch-20261122", "warm-start-20261125-1200"): (Path(S.D) / "nets" / _n).mkdir(parents=True); (Path(S.D) / "nets" / _n / "weights.t4w").write_text("x")
NOW = dt.datetime(2026, 11, 25, 11, 0, tzinfo=S.BERLIN)
def net(name, wp, games=5000, se=0.003, status="top"): return dict(net=name, win_prob=wp, seat_games=games, se=se, status=status)
STATUS = dict(at=NOW.isoformat(), kicked={}, nets=[net("warm-start-X", 0.27), net("scratch-20261122", 0.2576), net("scratch-20261123", 0.2534, games=1697), net("scratch-small", 0.30, games=200)])
OK = lambda p: dict(ok=True)
def run(name, lineage=None, status="ok", init_net="x"):
    r = dict(name=name, lane="warm-start", status=status, smoke=False, init_net=init_net)
    if lineage: r["lineage"] = lineage
    return r
def choose(runs):
    with tempfile.TemporaryDirectory() as d:
        sp = Path(d) / "st.json"; sp.write_text(json.dumps(STATUS))
        return S.choose_warm_init(runs, status_path=str(sp), compat=OK, now=NOW, alternate=True)   # the old alternation (off by default since 2026-11-30)
def choose_default(runs):
    with tempfile.TemporaryDirectory() as d:
        sp = Path(d) / "st.json"; sp.write_text(json.dumps(STATUS))
        return S.choose_warm_init(runs, status_path=str(sp), compat=OK, now=NOW)
def second(runs, exist=lambda p: True):
    with tempfile.TemporaryDirectory() as d:
        sp = Path(d) / "st.json"; sp.write_text(json.dumps(STATUS))
        return S.resolve_second_init(runs, status_path=str(sp), compat=OK, now=NOW, weights_exist=exist)

def test_untagged_history_is_leader_so_next_is_second_first_run():
    lin, wi = choose([run("warm-start-20261125-0600")])
    assert lin == "warm-second" and wi["net"] == "scratch-20261122"     # floors: 1000 seat games, best by win prob; scratch-small excluded
def test_leader_after_second():
    lin, wi = choose([run("warm-start-20261125-0600"), run("warm-start-20261125-1200", "warm-second")])
    assert lin == "warm-leader" and wi["net"] == "warm-start-X"
def test_second_after_second_uses_previous_output():
    runs = [run("a", "warm-leader"), run("warm-start-20261125-1200", "warm-second"), run("c", "warm-leader")]
    lin, wi = choose(runs)
    assert lin == "warm-second" and wi["net"] == "warm-start-20261125-1200" and wi["init"].endswith("nets/warm-start-20261125-1200/weights.t4w")
def test_failed_second_falls_back_to_best_scratch_and_retries_second():
    runs = [run("a", "warm-leader"), run("b", "warm-second", status="failed")]
    lin, wi = choose(runs)                       # last COMPLETED run is the leader one -> second again, from scratch because b failed
    assert lin == "warm-second" and wi["net"] == "scratch-20261122" and "failed" in wi["reason"]
def test_missing_weights_falls_back():
    wi = second([run("b", "warm-second")], exist=lambda p: "scratch" in p)
    assert wi["net"] == "scratch-20261122" and "no weights" in wi["reason"]
def test_skipped_slot_does_not_break_alternation():
    runs = [run("warm-start-20261124-1800", "warm-second"), dict(lane="warm-start", status="skipped", reason="disk")]   # skipped rows have no name/lineage
    assert choose(runs)[0] == "warm-leader"
def test_leader_hysteresis_ignores_second_runs():
    assert S.previous_warm_init([run("a", "warm-leader", init_net="n1"), run("b", "warm-second", init_net="n2")]) == "n1"
def test_no_runs_is_leader():
    assert S.next_warm_lineage([]) == "warm-leader"

def test_default_no_chaining_best_scratch_net():
    # user 2026-11-30: no chaining: the init is the best scratch-* net by league rating (warm-start-X rates higher but is a lane output), whatever the history
    for runs in ([], [run("a", "warm-leader")], [run("a", "warm-leader", init_net="warm-start-X"), run("warm-start-20261125-1200", "warm-second")]):
        lin, wi = choose_default(runs)
        assert lin == "warm-leader" and wi["net"] == "scratch-20261122", (runs, lin, wi)
def test_scratch_prefix_floor_and_fallback():
    # scratch-small (200 seat games) is below the floor even though it rates highest; no scratch net at all -> W5f fallback
    assert choose_default([])[1]["net"] == "scratch-20261122"
    with tempfile.TemporaryDirectory() as d:
        sp = Path(d) / "st.json"; sp.write_text(json.dumps(dict(STATUS, nets=[net("warm-start-X", 0.27)])))
        wi = S.resolve_warm_init(None, status_path=str(sp), compat=OK, now=NOW)
    assert wi["net"] == "W5f" and "scratch-*" in wi["reason"]


# ---------------------------------------------------------------- warm-start data mix: pool window (synthetic games, no files)
def _games(n_old, n_pool, t0=1000.0):
    """seeds 0.. ; first n_old pre-pool (no source), then n_pool pool games, time = seed; odd seeds plain, even adaptive."""
    train, info = [], {}
    for sd in range(n_old + n_pool):
        train.append((sd, f"id{sd}", f"/x/s{sd}"))
        info[sd] = (True, "netpool-4net" if sd >= n_old else None, "base" if sd % 2 else "adaptive")
    return train, info, (lambda p: t0 + int(p.rsplit("s", 1)[1]))
def test_pool_window_only_pool_and_newest():
    train, info, mt = _games(500, 1000)
    sel, st = S.pool_window(train, info, games=100, candidates=300, select_seed=1, mtime=mt)
    assert len(sel) == 100 and all(g[0] >= 1500 - 300 for g in sel)                # only pool games, only the newest 300 candidates
    assert st["by_source"] == {"pool": 1000, "pre-pool-or-other-v5d": 500, "pool-unfinished": 0}
    assert st["selected_plain"] == st["selected_adaptive"] == 50 and sel == sorted(sel)
def test_pool_window_matches_arm_draw():
    # the recency-window arm's draw (prepare.py): plain/adaptive halves sorted by seed, ONE rng, plain permuted first, H each
    import numpy as np
    train, info, mt = _games(0, 400)
    sel, _ = S.pool_window(train, info, games=60, candidates=400, select_seed=7, mtime=mt)
    base = sorted(g for g in train if g[0] % 2); adap = sorted(g for g in train if g[0] % 2 == 0)
    rng = np.random.default_rng(7); pb = [base[i] for i in rng.permutation(len(base))]; pa = [adap[i] for i in rng.permutation(len(adap))]
    assert sel == sorted(pb[:30] + pa[:30])
def test_pool_window_short_half_fills_from_other():
    # after the resume every new table is plain: few adaptive candidates -> all of them + plain fills up to the window size
    train, info, mt = _games(0, 200)
    info = {sd: (True, "netpool-4net", "base" if (sd % 2 or sd < 180) else "adaptive") for sd in info}   # adaptive only among the oldest
    sel, st = S.pool_window(train, info, games=100, candidates=200, select_seed=3, mtime=mt)
    assert len(sel) == 100 and st["selected_adaptive"] == st["candidates_adaptive"] and st["selected_plain"] == 100 - st["candidates_adaptive"]
def test_pool_window_unfinished_and_too_few():
    train, info, mt = _games(0, 50); info[10] = (False, "netpool-4net", "adaptive")
    sel, st = S.pool_window(train, info, games=100, candidates=500, select_seed=3, mtime=mt)
    assert len(sel) == 49 and 10 not in {g[0] for g in sel} and st["by_source"]["pool-unfinished"] == 1
def test_lane_sources_default():
    assert S.LANES["warm-start"]["sources"] == "pool-window" and S.LANES["scratch"]["sources"] == "v5family"


if __name__ == "__main__":
    for k, f in list(globals().items()):
        if k.startswith("test_"): f(); print("ok", k)
