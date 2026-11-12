"""Labels of the chooser data: windows with their options' mean playout VP, from the stage 0 oracle, the budget study and new
budgetoracle runs. A window = {kind, seed, at, rule_key, options: {key: {"vp": mean, "z": mean, "salts": [vp per salt]}}}.
Keys: production: tuple(sorted bundle); lead: tokens (int). Aliases (budgets with the same bundle) are folded."""
import glob
import json


def _seat_vp(salt):
    v = salt["vp"]
    return v[0] if isinstance(v, list) else v


def load_stage0(dirs):
    """Stage 0 oracle lines (mean_vp is a vector, seat 0 = the net seat)."""
    out = {}
    for d in dirs:
        for f in sorted(glob.glob(d + "/o*.jsonl")):
            cur = None
            for line in open(f):
                r = json.loads(line)
                if r["kind"] == "window":
                    cur = {"kind": "prod", "seed": r["seed"], "at": r["at"], "round": r["round"], "faction": r["faction"], "rule_key": tuple(sorted(r["rule"])), "options": {}, "src": "stage0"}
                    out[(r["seed"], r["at"])] = cur
                elif r["kind"] == "cand" and cur is not None:
                    key = tuple(sorted(r["seq"]))
                    cur["options"][key] = {"vp": r["mean_vp"][0], "z": r["mean_z"][0], "salts": [s["vp"][0] for s in r["salts"] if s.get("finished")]}
    return out


def load_budget(d, arm):
    """budgetoracle output (mean_vp scalar). arm 'prod' or 'lead'."""
    out = {}
    for f in sorted(glob.glob(d + f"/{arm}-*.jsonl")):
        cur = None
        names = {}
        for line in open(f):
            r = json.loads(line)
            if r["kind"] == "window":
                cur = {"kind": arm, "seed": r["seed"], "at": r["at"], "round": r["round"], "faction": r["faction"], "options": {}, "src": "budget", "rule_key": None}
                if arm == "lead":
                    cur["rule_key"] = r["lead"]["rule_tokens"]
                    cur["lead"] = r["lead"]
                else:
                    cur["rule_key"] = tuple(sorted(r["prod"]["rule"]))
                out[(r["seed"], r["at"])] = cur
            elif r["kind"] == "cand" and cur is not None:
                if arm == "prod":
                    key = tuple(sorted(r["param"]["bundle"])) if r["param"] else cur["rule_key"]
                else:
                    key = r["param"]["tokens"] if r["param"] else cur["rule_key"]
                vp = [s["vp"][0] for s in r["salts"] if s.get("finished")]
                if key not in cur["options"]:
                    cur["options"][key] = {"vp": r["mean_vp"], "z": r["mean_z"], "salts": vp, "name": r["name"]}
    return out


def windows_stats(wins):
    import numpy as np
    n_opt = [len(w["options"]) for w in wins]
    spread = []
    for w in wins:
        v = [o["vp"] for o in w["options"].values()]
        if len(v) > 1:
            spread.append(np.std(v))
    return {"windows": len(wins), "options": int(sum(n_opt)), "mean_options": float(np.mean(n_opt)) if n_opt else 0, "mean_std_of_option_vp": float(np.mean(spread)) if spread else 0}
