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

if __name__ == "__main__":
    for k, f in list(globals().items()):
        if k.startswith("test_"): f(); print("ok", k)
